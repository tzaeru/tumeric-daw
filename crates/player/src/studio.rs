//! The application state shared by every view: the open song with its undo history, the
//! engine handle, the selection, live notes, meters and the view states.

use crate::analyser::{Level, SILENCE_DB};
use crate::bench::Bench;
use crate::catalog::Catalog;
use crate::edit;
use crate::export::{ExportJob, ExportSettings};
use crate::import::{ImportJob, ImportRequest, ImportSummary, ReportView, report_file};
use crate::knobs::{KnobChange, KnobStep, KnobTurns};
use crate::playback::{Chain, PlayMode, Playback, playback_song, position_in_pattern};
use crate::propose;
use crate::recent::RecentSongs;
use crate::record::Take;
use crate::recovery::{LeftBehind, Recovery};
use crate::session::{Session, Stepped};
use crate::states;
use crate::views::ViewStates;
use anyhow::{Context, Result, anyhow};
use engine::song_files::{self, resolve_paths};
use engine::{EngineEvent, EngineHandle};
use export_file::{GodotImport, godot_note};
use host::{HostEvent, LogSeverity};
use song::{Note, NoteTarget, ParamTarget, PatternId, SlotId, Song, Source, Tick, Track, TrackId};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// What the current selection points at. Indices refer to the selected pattern's notes and
/// the arrangement's clips.
#[derive(Clone, Debug, Default)]
pub struct Selection {
    pub track: Option<TrackId>,
    /// The master bus is shown in the track panel (the pattern editor keeps `track`).
    pub master: bool,
    /// The plugin shown in the plugin panel.
    pub slot: Option<SlotId>,
    /// The pattern being edited on each track.
    patterns: HashMap<TrackId, PatternId>,
    pub notes: Vec<usize>,
    pub clip: Option<usize>,
}

/// Where a live note came from, so its release goes to the same track even if the selection
/// changed meanwhile.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NoteSource {
    /// The piano keys beside the piano roll.
    Mouse,
    /// The computer keyboard.
    Keyboard,
    Midi,
    /// Notes played while drawing or moving notes in the roll.
    Audition,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LogLevel {
    Info,
    Warning,
    Error,
}

/// Where a message shows besides the message log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    /// In the status bar until a newer message replaces it.
    Normal,
    /// The outcome of something the user started (saving, an export, an import): it stays in
    /// the status bar for [`Log::HOLD`] over later background messages.
    Summary,
    /// What plugins report on their own: information goes to the log only, warnings to the
    /// status bar unless a summary is being held.
    Background,
}

#[derive(Clone, Debug)]
pub struct LogEntry {
    pub time: Instant,
    pub level: LogLevel,
    pub notice: Notice,
    pub text: String,
}

#[derive(Default)]
pub struct Log {
    entries: VecDeque<LogEntry>,
}

impl Log {
    const KEEP: usize = 200;
    /// How long a summary holds the status bar against background messages.
    pub const HOLD: Duration = Duration::from_secs(8);

    pub fn add(&mut self, level: LogLevel, notice: Notice, text: impl Into<String>) {
        let text = text.into();
        if level >= LogLevel::Warning {
            eprintln!("{text}");
        }
        if self.entries.len() == Self::KEEP {
            self.entries.pop_front();
        }
        self.entries.push_back(LogEntry {
            time: Instant::now(),
            level,
            notice,
            text,
        });
    }

    pub fn push(&mut self, level: LogLevel, text: impl Into<String>) {
        self.add(level, Notice::Normal, text);
    }

    pub fn info(&mut self, text: impl Into<String>) {
        self.push(LogLevel::Info, text);
    }

    pub fn warn(&mut self, text: impl Into<String>) {
        self.push(LogLevel::Warning, text);
    }

    pub fn error(&mut self, text: impl Into<String>) {
        self.push(LogLevel::Error, text);
    }

    /// Logs the error if `result` is one.
    pub fn failed(&mut self, result: Result<()>) {
        if let Err(e) = result {
            self.error(format!("{e:#}"));
        }
    }

    pub fn summary(&mut self, level: LogLevel, text: impl Into<String>) {
        self.add(level, Notice::Summary, text);
    }

    pub fn background(&mut self, level: LogLevel, text: impl Into<String>) {
        self.add(level, Notice::Background, text);
    }

    pub fn latest(&self) -> Option<&LogEntry> {
        self.entries.back()
    }

    /// The message the status bar shows: the newest, leaving out background information,
    /// and keeping a recent summary over the background warnings after it.
    pub fn status(&self) -> Option<&LogEntry> {
        self.status_at(Instant::now())
    }

    fn status_at(&self, now: Instant) -> Option<&LogEntry> {
        let mut background = None;
        for entry in self.entries.iter().rev() {
            match entry.notice {
                Notice::Background if entry.level == LogLevel::Info => {}
                Notice::Background => {
                    background.get_or_insert(entry);
                }
                Notice::Normal => return Some(background.unwrap_or(entry)),
                Notice::Summary => {
                    let held = now.saturating_duration_since(entry.time) < Self::HOLD;
                    return Some(if held {
                        entry
                    } else {
                        background.unwrap_or(entry)
                    });
                }
            }
        }
        background
    }

    pub fn entries(&self) -> impl DoubleEndedIterator<Item = &LogEntry> {
        self.entries.iter()
    }
}

#[derive(Default)]
pub struct Meters {
    pub master: [Level; 2],
    pub tracks: HashMap<TrackId, Level>,
}

/// Names for the keys of a Tumeric Sampler from its kit's zones, as last read.
struct KeyNames {
    slot: SlotId,
    names: Arc<BTreeMap<u8, String>>,
    read: Instant,
}

/// The last parameter change made in a plugin's own editor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EditorChange {
    pub slot: SlotId,
    pub param_id: u32,
    pub value: f64,
    pub count: u64,
}

pub struct Studio {
    pub session: Session,
    pub engine: EngineHandle,
    pub catalog: Catalog,
    /// Searched for plugins before the standard CLAP paths (also by WAV export).
    pub plugin_dirs: Vec<PathBuf>,
    pub sel: Selection,
    pub playback: Playback,
    pub loop_enabled: bool,
    pub views: ViewStates,
    pub log: Log,
    pub meters: Meters,
    pub bench: Bench,
    /// Octave of the computer keyboard's lower row (4: Z plays middle C).
    pub octave: i32,
    pub velocity: f32,
    pub export_settings: ExportSettings,
    pub export: Option<ExportJob>,
    /// Record is armed: what is played live while the transport runs goes into the pattern
    /// open in the piano roll.
    pub recording: bool,
    /// Recorded starts snap to the piano roll's grid.
    pub record_quantize: bool,
    /// The take being recorded (see [`crate::record`]).
    pub take: Option<Take>,
    pub import: Option<ImportJob>,
    /// The last import that finished in this session, for its report.
    pub last_import: Option<ImportSummary>,
    /// The import report the report window shows.
    pub report: Option<ReportView>,
    /// The pattern proposal being asked for (see [`propose`]).
    pub propose: Option<propose::Job>,
    /// Who proposals are asked of: the `claude` command, or a stand-in in tests.
    pub assistant: Arc<dyn propose::assistant::Assistant>,
    /// File > Recent: the songs opened or saved lately.
    pub recent: RecentSongs,
    /// Keeps unsaved work safe from a crash; not in tests and scripted runs.
    pub recovery: Option<Recovery>,
    recovery_failed: bool,
    pub editor_change: Option<EditorChange>,
    /// Plugin parameter changes on their way to becoming an undo step.
    pub knobs: KnobTurns,
    /// The clip pattern Ctrl+C copied in the arrangement.
    pub clipboard: Option<edit::arrangement::Clipboard>,
    /// The notes Ctrl+C copied in the piano roll, as they were.
    pub note_clipboard: Vec<Note>,
    /// Counts the songs opened or created, so an import can tell the song was replaced.
    song_number: u64,
    /// The song (number and [changes](Session::changes)) whose unsaved changes the user
    /// agreed to discard when the running import started; changes made after that are asked
    /// about again.
    import_may_discard: Option<(u64, u64)>,
    /// The state of each plugin whose editor was opened since the song was opened or saved,
    /// as it was then; see [`unsaved_changes`](Self::unsaved_changes).
    editor_states: HashMap<SlotId, Vec<u8>>,
    last_state_check: Instant,
    key_names: Option<KeyNames>,
    held: HashMap<(NoteSource, u8), TrackId>,
    late_note_offs: Vec<(NoteSource, TrackId, u8)>,
    synced: Option<(u64, Playback)>,
    sync_failed: bool,
    /// The track the engine probes for the bench, once set.
    probe: Option<Option<TrackId>>,
    /// Song position to return to when leaving pattern mode.
    song_position: Tick,
    last_refresh: Instant,
}

impl Studio {
    pub fn new(
        song: Song,
        path: Option<PathBuf>,
        engine: EngineHandle,
        catalog: Catalog,
        plugin_dirs: Vec<PathBuf>,
    ) -> Self {
        let sample_rate = engine.config().sample_rate as f32;
        let mut studio = Self {
            session: Session::new(song, path),
            engine,
            catalog,
            plugin_dirs,
            sel: Selection::default(),
            playback: Playback::default(),
            loop_enabled: true,
            views: ViewStates::default(),
            log: Log::default(),
            meters: Meters::default(),
            bench: Bench::new(sample_rate),
            octave: 4,
            velocity: 0.8,
            export_settings: ExportSettings::default(),
            export: None,
            recording: false,
            record_quantize: false,
            take: None,
            import: None,
            last_import: None,
            report: None,
            propose: None,
            assistant: Arc::new(propose::assistant::ClaudeCli::default()),
            recent: RecentSongs::default(),
            recovery: None,
            recovery_failed: false,
            editor_change: None,
            knobs: KnobTurns::default(),
            clipboard: None,
            note_clipboard: Vec::new(),
            song_number: 0,
            import_may_discard: None,
            editor_states: HashMap::new(),
            last_state_check: Instant::now(),
            key_names: None,
            held: HashMap::new(),
            late_note_offs: Vec::new(),
            synced: None,
            sync_failed: false,
            probe: None,
            song_position: 0,
            last_refresh: Instant::now(),
        };
        studio.fix_selection();
        studio
    }

    pub fn song(&self) -> &Song {
        self.session.song()
    }

    // ---- Editing ----------------------------------------------------------------------------

    /// The current song with every live plugin's state stored in it: what undo returns to.
    fn snapshot(&mut self) -> Song {
        let mut song = self.session.song().clone();
        // A slot whose state cannot be stored keeps the one it had; save reports it.
        let _ = self.engine.store_plugin_states(&mut song);
        song
    }

    /// Stores the live plugin states into the current song, before undo or redo moves it
    /// onto the other stack: going back to it later recreates its plugins as they sound now.
    fn keep_live_states(&mut self) {
        let snapshot = self.snapshot();
        self.session.replace_quietly(snapshot);
    }

    /// Changes the song as part of the current gesture. A gesture lasts until the mouse
    /// button is released ([`end_gesture`](Self::end_gesture)), so a whole drag undoes in one
    /// step; a gesture that changed nothing leaves no undo step.
    pub fn change<R>(&mut self, change: impl FnOnce(&mut Song) -> R) -> R {
        if !self.session.in_gesture() {
            // Knob turns before this change undo after it.
            self.finish_knobs(true);
            let snapshot = self.snapshot();
            self.session.begin(snapshot);
        }
        change(self.session.song_mut())
    }

    /// One complete change, its own undo step.
    pub fn edit<R>(&mut self, change: impl FnOnce(&mut Song) -> R) -> R {
        self.end_gesture();
        let result = self.change(change);
        self.end_gesture();
        result
    }

    /// Ends the gesture: the mouse button is up.
    pub fn end_gesture(&mut self) {
        self.session.end();
        self.knobs.release_panel();
    }

    pub fn can_undo(&self) -> bool {
        self.session.can_undo() || self.knobs.pending()
    }

    /// Knob turns not yet a step would end the redo history.
    pub fn can_redo(&self) -> bool {
        self.session.can_redo() && !self.knobs.pending()
    }

    pub fn undo(&mut self) {
        self.step_history(true);
    }

    pub fn redo(&mut self) {
        self.step_history(false);
    }

    fn step_history(&mut self, undo: bool) {
        self.end_gesture();
        self.finish_knobs(true);
        let possible = match undo {
            true => self.session.can_undo(),
            false => self.session.can_redo(),
        };
        if !possible {
            return;
        }
        self.keep_live_states();
        let stepped = match undo {
            true => self.session.undo(),
            false => self.session.redo(),
        };
        match stepped {
            Some(Stepped::Song) => {
                self.forget_picks();
                self.fix_selection();
            }
            Some(Stepped::Knobs(step)) => {
                for change in &step.changes {
                    let value = if undo { change.before } else { change.after };
                    // A plugin that failed to load has nothing to set.
                    let _ = self.engine.set_param(change.slot, change.param_id, value);
                }
                let verb = if undo { "undo" } else { "redo" };
                self.log.info(format!("{verb}: {}", step.label));
            }
            None => {}
        }
    }

    /// Makes the knob turns so far one undo step once the controls rest, or at once when
    /// `now`.
    fn finish_knobs(&mut self, now: bool) {
        if let Some(changes) = self.knobs.finish(now) {
            let label = self.knob_label(&changes);
            self.session.push_knobs(KnobStep { label, changes });
        }
    }

    /// "Cutoff 0.42 → 0.61 (Tumeric FM, track Bass)", or "3 parameters (…)".
    fn knob_label(&mut self, changes: &[KnobChange]) -> String {
        let first = changes[0];
        let one_plugin = changes.iter().all(|c| c.slot == first.slot);
        let place = match (one_plugin, self.song().slot(first.slot)) {
            (false, _) => String::new(),
            (true, Some((track, slot))) => {
                format!(" ({}, track {})", self.slot_name(slot), track.name)
            }
            (true, None) => match self.song().master_slot(first.slot) {
                Some(slot) => format!(" ({}, master)", self.slot_name(slot)),
                None => String::new(),
            },
        };
        if changes.len() > 1 {
            return format!("{} parameters{place}", changes.len());
        }
        let name = (self.engine.plugin_mut(first.slot))
            .and_then(|p| p.param(first.param_id).map(|p| p.name.clone()))
            .unwrap_or_else(|| format!("Parameter {}", first.param_id));
        let before = self.param_text(first.slot, first.param_id, first.before);
        let after = self.param_text(first.slot, first.param_id, first.after);
        format!("{name} {before} → {after}{place}")
    }

    // ---- Selection --------------------------------------------------------------------------

    /// The selected clip and notes are positions in lists that another song state orders
    /// differently: after a step through history, or once a track or pattern has gone with
    /// its clips, they would name other clips and notes. A drag of one ends for the same
    /// reason.
    pub fn forget_picks(&mut self) {
        self.sel.clip = None;
        self.sel.notes.clear();
        self.views.roll.cancel_drag();
        self.views.arrangement.cancel_drag();
        self.views.automation.cancel_drag();
    }

    pub fn selected_track(&self) -> Option<&Track> {
        self.song().track(self.sel.track?)
    }

    /// The pattern edited on `track`: the one chosen last, else its first.
    pub fn pattern_of(&self, track: TrackId) -> Option<PatternId> {
        let track = self.song().track(track)?;
        self.sel
            .patterns
            .get(&track.id)
            .filter(|id| track.pattern(**id).is_some())
            .copied()
            .or_else(|| track.patterns.first().map(|p| p.id))
    }

    /// The selected track and the pattern being edited on it.
    pub fn selected_pattern(&self) -> Option<(TrackId, PatternId)> {
        let track = self.sel.track?;
        Some((track, self.pattern_of(track)?))
    }

    pub fn pattern(&self) -> Option<&song::Pattern> {
        let (track, pattern) = self.selected_pattern()?;
        self.song().track(track)?.pattern(pattern)
    }

    /// The selected pattern for changing, inside the current gesture.
    pub fn change_pattern<R>(&mut self, change: impl FnOnce(&mut song::Pattern) -> R) -> Option<R> {
        let (track, pattern) = self.selected_pattern()?;
        self.change(|song| Some(change(song.track_mut(track)?.pattern_mut(pattern)?)))
    }

    /// Applies `change` to a copy of the selected pattern and commits it (in the current
    /// gesture) only if `change` reports a difference, so drags that do not move anything
    /// cause no engine resync.
    pub fn update_pattern(&mut self, change: impl FnOnce(&mut song::Pattern) -> bool) -> bool {
        let Some(mut copy) = self.pattern().cloned() else {
            return false;
        };
        if !change(&mut copy) || Some(&copy) == self.pattern() {
            return false;
        }
        self.change_pattern(|pattern| *pattern = copy);
        true
    }

    /// One complete change to the selected pattern, its own undo step.
    pub fn edit_pattern<R>(&mut self, change: impl FnOnce(&mut song::Pattern) -> R) -> Option<R> {
        self.end_gesture();
        let result = self.change_pattern(change);
        self.end_gesture();
        result
    }

    /// Shows `track` in the track panel, leaving the master bus, and edits its pattern.
    pub fn select_track(&mut self, track: TrackId) {
        if self.sel.track == Some(track) {
            if self.sel.master {
                self.sel.master = false;
                self.sel.slot = self.first_slot(Some(track));
            }
            return;
        }
        self.release(NoteSource::Mouse);
        self.release(NoteSource::Audition);
        self.sel.track = Some(track);
        self.sel.master = false;
        self.sel.notes.clear();
        let keep_slot = self
            .sel
            .slot
            .and_then(|slot| edit::tracks::track_of_slot(self.song(), slot))
            == Some(track);
        if !keep_slot {
            self.sel.slot = self.first_slot(Some(track));
        }
    }

    /// Shows the master bus in the track panel, and its first effect (or the one shown, if it
    /// is the master's) in the plugin panel. The pattern editor keeps its track.
    pub fn select_master(&mut self) {
        self.sel.master = true;
        let song = self.session.song();
        if !self.sel.slot.is_some_and(|s| song.master_slot(s).is_some()) {
            self.sel.slot = song.master.effects.first().map(|s| s.id);
        }
    }

    /// The instrument, or else the first effect, of `track`.
    fn first_slot(&self, track: Option<TrackId>) -> Option<SlotId> {
        let track = self.song().track(track?)?;
        track.slots().next().map(|s| s.id)
    }

    /// Edits `pattern` of `track`. The track panel keeps showing the master bus when the
    /// track was selected already (the piano roll calls this every frame).
    pub fn select_pattern(&mut self, track: TrackId, pattern: PatternId) {
        if self.sel.track != Some(track) {
            self.select_track(track);
        }
        if self.sel.patterns.insert(track, pattern) != Some(pattern) {
            self.sel.notes.clear();
        }
    }

    pub fn select_slot(&mut self, slot: SlotId) {
        if let Some(track) = edit::tracks::track_of_slot(self.song(), slot) {
            self.select_track(track);
            self.sel.slot = Some(slot);
        } else if edit::tracks::is_master_slot(self.song(), slot) {
            self.sel.slot = Some(slot);
            self.select_master();
        }
    }

    /// Drops selections that no longer exist after undo, redo or loading.
    pub fn fix_selection(&mut self) {
        // A slot brought back by undo may hold another kit.
        self.key_names = None;
        let song = self.session.song();
        if self.sel.track.and_then(|t| song.track(t)).is_none() {
            self.sel.track = song.tracks.first().map(|t| t.id);
        }
        let shown = match self.sel.slot {
            Some(slot) if self.sel.master => song.master_slot(slot).is_some(),
            Some(slot) => song.slot(slot).is_some(),
            None => false,
        };
        if !shown {
            self.sel.slot = if self.sel.master {
                song.master.effects.first().map(|s| s.id)
            } else {
                self.first_slot(self.sel.track)
            };
        }
        if self.sel.clip.is_some_and(|c| c >= song.arrangement.len()) {
            self.sel.clip = None;
        }
        let cursor = &mut self.views.arrangement.cursor;
        if cursor.is_some_and(|(track, _)| song.track(track).is_none()) {
            *cursor = None;
        }
        let tempo = &mut self.views.arrangement.tempo;
        tempo.forget_missing(song.tempo_changes.len());
        let notes = self.pattern().map_or(0, |p| p.notes.len());
        self.sel.notes.retain(|&i| i < notes);
    }

    // ---- Removing ---------------------------------------------------------------------------

    /// Removes `track` as one undo step and selects the one that takes its place.
    pub fn remove_track(&mut self, track: TrackId) {
        let song = self.song();
        let Some(index) = song.track_index(track) else {
            return;
        };
        let name = song.tracks[index].name.clone();
        self.edit(|song| edit::tracks::remove_track(song, track));
        self.forget_picks();
        let tracks = &self.song().tracks;
        let next = tracks.get(index).or(tracks.last()).map(|t| t.id);
        if let Some(next) = next.filter(|_| self.sel.track == Some(track)) {
            self.select_track(next);
        }
        self.fix_selection();
        self.log_removed(&format!("the track {name}"));
    }

    /// Removes `pattern` of `track` and its clips as one undo step.
    pub fn remove_pattern(&mut self, track: TrackId, pattern: PatternId) {
        let song = self.song();
        let Some(name) = (song.track(track))
            .and_then(|t| t.pattern(pattern))
            .map(|p| p.name.clone())
        else {
            return;
        };
        let clips = (song.arrangement.iter())
            .filter(|c| c.track == track && c.pattern == pattern)
            .count();
        self.edit(|song| edit::patterns::remove_pattern(song, track, pattern));
        self.forget_picks();
        self.fix_selection();
        self.log_removed(&match clips {
            0 => format!("the pattern {name}"),
            1 => format!("the pattern {name} and its clip"),
            n => format!("the pattern {name} and its {n} clips"),
        });
    }

    /// Removes the clip at `index` as one undo step; its pattern stays.
    pub fn remove_clip(&mut self, index: usize) {
        let song = self.song();
        let pattern = (song.arrangement.get(index)).and_then(|clip| song.clip_pattern(clip));
        let name = pattern.map_or(String::new(), |p| format!(" of {}", p.name));
        if self.edit(|song| edit::arrangement::remove_clip(song, index)) {
            self.sel.clip = None;
            self.log_removed(&format!("a clip{name}"));
        }
    }

    fn log_removed(&mut self, what: &str) {
        self.log
            .info(format!("Removed {what}. Ctrl+Z brings it back"));
    }

    // ---- Engine -----------------------------------------------------------------------------

    /// Brings the engine up to date with the song and playback mode; cheap when nothing
    /// changed. Call once per frame.
    pub fn sync_engine(&mut self) {
        let mut playback = self.playback;
        playback.pattern = match playback.mode {
            PlayMode::Pattern => self.selected_pattern(),
            PlayMode::Song => None,
        };
        let key = (self.session.revision(), playback);
        if self.synced != Some(key) {
            let mut song = playback_song(self.session.song(), &playback);
            if let Some(dir) = self.song_dir() {
                resolve_paths(&mut song, &dir);
            }
            match self.engine.sync(&song) {
                Ok(report) => {
                    for error in report.errors {
                        let name = match error.track {
                            Some(id) => self
                                .song()
                                .track(id)
                                .map_or(String::new(), |t| t.name.clone()),
                            None => "Master".to_owned(),
                        };
                        self.log.error(format!("{name}: {}", error.message));
                    }
                    self.synced = Some(key);
                    self.sync_failed = false;
                }
                Err(e) => {
                    if !self.sync_failed {
                        self.log.error(format!("{e:#}"));
                    }
                    self.sync_failed = true;
                }
            }
        }
        if self.probe != Some(self.sel.track) {
            if self.engine.set_probe(self.sel.track).is_ok() {
                self.probe = Some(self.sel.track);
            }
            self.bench.reset();
        }
    }

    fn song_dir(&self) -> Option<PathBuf> {
        self.session.path.as_deref().map(song_files::song_dir)
    }

    /// Services the engine and plugins and updates meters and the bench; once per frame,
    /// `seconds` after the previous call.
    pub fn poll(&mut self, seconds: f32) {
        for event in self.engine.poll() {
            self.handle_event(event);
        }
        self.send_late_note_offs();
        self.knobs.advance(seconds as f64);
        self.finish_knobs(false);
        let master = self.engine.master_meter();
        for (channel, level) in self.meters.master.iter_mut().enumerate() {
            level.update(master.peak[channel], master.rms[channel], seconds);
        }
        for track in &self.session.song().tracks {
            if let Some(reading) = self.engine.track_meter(track.id) {
                let rms = reading.rms[0].max(reading.rms[1]);
                let level = self.meters.tracks.entry(track.id).or_default();
                level.update(reading.max_peak(), rms, seconds);
            }
        }
        // Automation changes parameters without the plugin reporting back, so the panel
        // re-reads the shown plugin's values while playing.
        if self.is_playing() && self.last_refresh.elapsed().as_millis() >= 100 {
            self.last_refresh = Instant::now();
            if let Some(plugin) = self.sel.slot.and_then(|slot| self.engine.plugin_mut(slot)) {
                plugin.refresh_param_values();
            }
        }
        self.bench.frames.clear();
        self.engine.read_probe(&mut self.bench.frames);
        self.bench.ingest(seconds);

        self.poll_recording();
        self.poll_export();
        self.poll_import();
        self.poll_propose();
        self.check_watched_plugins();
        self.keep_safe();
    }

    /// Reacts to what the engine reports; [`poll`](Self::poll) passes everything on here.
    pub fn handle_event(&mut self, event: EngineEvent) {
        match event {
            EngineEvent::Plugin { slot, event } => match event {
                HostEvent::GestureBegin { param_id } => self.knobs.grab(slot, param_id),
                HostEvent::GestureEnd { param_id } => self.knobs.release(slot, param_id),
                HostEvent::ParamChanged {
                    param_id,
                    value,
                    previous,
                } => {
                    self.session.mark_plugins_dirty();
                    self.knobs.changed(slot, param_id, previous, value, false);
                    let count = self.editor_change.map_or(0, |c| c.count) + 1;
                    self.editor_change = Some(EditorChange {
                        slot,
                        param_id,
                        value,
                        count,
                    });
                }
                HostEvent::StateDirty => self.session.mark_plugins_dirty(),
                // The kit may have changed in the editor, and its controls are let go.
                HostEvent::GuiClosed => {
                    self.forget_key_names(slot);
                    self.knobs.release_slot(slot);
                }
                HostEvent::RestartRequested => {
                    let name = self.slot_label(slot, "/");
                    match self.engine.restart_plugin(slot) {
                        Ok(()) => self
                            .log
                            .background(LogLevel::Info, format!("{name}: restarting on request")),
                        Err(e) => self.log.error(format!("{name}: restart failed: {e:#}")),
                    }
                }
                HostEvent::LatencyChanged { samples } => {
                    let name = self.slot_label(slot, "/");
                    self.log.background(
                        LogLevel::Info,
                        format!("{name}: latency now {samples} samples"),
                    );
                }
                HostEvent::Log { severity, message } if severity >= LogSeverity::Warning => {
                    let name = self.slot_label(slot, "/");
                    self.log
                        .background(LogLevel::Warning, format!("{name}: {message}"));
                }
                _ => {}
            },
            EngineEvent::ProcessErrors(count) => {
                self.log
                    .error(format!("{count} plugin blocks failed and were silenced"));
            }
            EngineEvent::DroppedEvents(count) => {
                self.log
                    .warn(format!("{count} note or automation events were dropped"));
            }
            EngineEvent::PluginRestarted { slot } => {
                let name = self.slot_label(slot, "/");
                self.log
                    .background(LogLevel::Info, format!("{name}: restarted"));
            }
            EngineEvent::RestartFailed { slot, message } => {
                let name = self.slot_label(slot, "/");
                self.log
                    .error(format!("{name}: could not restart: {message}"));
            }
            EngineEvent::InvalidOutput { slot, count } => {
                let source = match slot {
                    Some(slot) => self.slot_label(slot, "/"),
                    None => "a test signal".into(),
                };
                self.log.error(format!(
                    "{source} produced NaN or infinite samples; {count} blocks were silenced"
                ));
            }
            EngineEvent::DroppedCommands(count) => {
                self.log.error(format!(
                    "{count} engine commands were lost; edit again to resync"
                ));
            }
        }
    }

    /// Whether nothing in the window moves until something happens: no sound on the meters,
    /// no job with progress to show and no plugin editor to serve.
    pub fn is_still(&self) -> bool {
        let mut levels = self.meters.master.iter().chain(self.meters.tracks.values());
        let busy = self.export.is_some() || self.import.is_some() || self.propose.is_some();
        !self.is_playing()
            && !busy
            && self.held.is_empty()
            && levels.all(|level| level.peak_db <= SILENCE_DB)
            && !self.engine.any_editor_open()
    }

    // ---- Transport --------------------------------------------------------------------------

    pub fn is_playing(&self) -> bool {
        self.engine.playhead().playing
    }

    pub fn toggle_play(&mut self) {
        let result = if self.is_playing() {
            self.engine.stop()
        } else {
            self.engine.play()
        };
        self.log.failed(result);
    }

    pub fn stop(&mut self) {
        let _ = self.engine.stop();
    }

    pub fn seek(&mut self, tick: Tick) {
        self.log.failed(self.engine.seek(tick));
    }

    pub fn set_mode(&mut self, mode: PlayMode) {
        if self.playback.mode == mode {
            return;
        }
        let here = self.engine.playhead().tick.max(0.0) as Tick;
        self.playback.mode = mode;
        self.send_loop_enabled();
        match mode {
            PlayMode::Pattern => {
                self.song_position = here;
                self.sync_engine();
                self.seek(0);
            }
            PlayMode::Song => {
                self.sync_engine();
                self.seek(self.song_position);
            }
        }
    }

    /// Where song position `tick` falls in `pattern` of `track` as it plays now: anywhere in
    /// pattern mode, only inside a clip of it in song mode.
    pub fn pattern_position(&self, track: TrackId, pattern: PatternId, tick: f64) -> Option<f64> {
        match self.playback.mode {
            PlayMode::Pattern => Some(tick),
            PlayMode::Song => position_in_pattern(self.song(), track, pattern, tick),
        }
    }

    pub fn set_loop_enabled(&mut self, enabled: bool) {
        self.loop_enabled = enabled;
        self.send_loop_enabled();
    }

    /// The loop switch is about the song's loop region: a pattern played alone always loops,
    /// where it would otherwise end in silence with the transport still running.
    fn send_loop_enabled(&mut self) {
        let looping = self.loop_enabled || self.playback.mode == PlayMode::Pattern;
        self.log.failed(self.engine.set_loop_enabled(looping));
    }

    /// The chain the track panel shows: the master bus's, or the selected track's.
    fn shown_chain(&self) -> Option<Chain> {
        match self.sel.master {
            true => Some(Chain::Master),
            false => self.sel.track.map(Chain::Track),
        }
    }

    /// A/B (Ctrl+B): whether the effect chain the track panel shows is bypassed, the master
    /// bus's or the selected track's (only in playback, never in the saved song).
    pub fn chain_bypassed(&self) -> bool {
        self.bypassed(self.shown_chain())
    }

    pub fn set_chain_bypassed(&mut self, bypassed: bool) {
        self.playback.bypass_chain = self.shown_chain().filter(|_| bypassed);
    }

    /// A/B on the selected track's chain, which the effect bench measures.
    pub fn track_chain_bypassed(&self) -> bool {
        self.bypassed(self.sel.track.map(Chain::Track))
    }

    pub fn set_track_chain_bypassed(&mut self, bypassed: bool) {
        self.playback.bypass_chain = self.sel.track.map(Chain::Track).filter(|_| bypassed);
    }

    fn bypassed(&self, chain: Option<Chain>) -> bool {
        chain.is_some() && self.playback.bypass_chain == chain
    }

    // ---- Live notes -------------------------------------------------------------------------

    /// Plays `key` on the selected track until [`note_off`](Self::note_off). Notes from
    /// anything but auditioning are reported back for recording.
    pub fn note_on(&mut self, source: NoteSource, key: u8, velocity: f32) {
        let Some(track) = self.sel.track else { return };
        self.send_late_note_offs();
        if let Some(previous) = self.held.insert((source, key), track) {
            self.send_note_off(source, previous, key);
        }
        let result = match source {
            NoteSource::Audition => self.engine.note_on(track, key, velocity),
            _ => self.engine.note_on_reported(track, key, velocity),
        };
        self.log.failed(result);
    }

    pub fn note_off(&mut self, source: NoteSource, key: u8) {
        if let Some(track) = self.held.remove(&(source, key)) {
            self.send_note_off(source, track, key);
        }
    }

    fn send_note_off(&mut self, source: NoteSource, track: TrackId, key: u8) {
        let sent = match source {
            NoteSource::Audition => self.engine.note_off(track, key),
            _ => self.engine.note_off_reported(track, key),
        };
        if sent.is_err() {
            // The queue to the engine is full: without this the note would never end.
            self.late_note_offs.push((source, track, key));
        }
    }

    /// Tries those note-offs again that found the queue to the engine full.
    fn send_late_note_offs(&mut self) {
        for (source, track, key) in std::mem::take(&mut self.late_note_offs) {
            self.send_note_off(source, track, key);
        }
    }

    // ---- Recording --------------------------------------------------------------------------

    /// Arms or disarms Record; disarming ends the take.
    pub fn set_recording(&mut self, armed: bool) {
        self.recording = armed;
        if !armed {
            self.finish_take();
        }
    }

    /// Why nothing would be recorded at the playhead now, if so: no pattern is open, or in
    /// song mode the playhead is outside every clip of it.
    pub fn why_not_recording(&self) -> Option<String> {
        let Some((track, pattern)) = self.selected_pattern() else {
            return Some("Open a pattern in the piano roll to record into it".into());
        };
        let tick = self.engine.playhead().tick;
        if self.pattern_position(track, pattern, tick).is_some() {
            return None;
        }
        let name = self.pattern().map_or("", |p| p.name.as_str());
        Some(format!(
            "The playhead is not in a clip of \"{name}\": notes played there are not recorded"
        ))
    }

    /// Starts a take when Record is armed and the transport plays, adds the notes the engine
    /// played since the last frame, and ends the take once either stops.
    fn poll_recording(&mut self) {
        let mut played = Vec::new();
        self.engine.read_played(&mut played);
        let playhead = self.engine.playhead();
        let recording = self.recording && playhead.playing;
        if recording
            && self.take.is_none()
            && let Some((track, pattern)) = self.selected_pattern()
            && let Some(length) = self.pattern().map(|p| p.length)
        {
            let step = self.views.roll.snap.step(&self.song().timing());
            let quantize = self.record_quantize.then_some(step);
            self.take = Some(Take::new(track, pattern, length, quantize));
        }
        if let Some(mut take) = self.take.take() {
            let track = take.track;
            for note in played.into_iter().filter(|n| n.track == track) {
                match note.velocity {
                    Some(velocity) => {
                        let at = self.pattern_position(take.track, take.pattern, note.tick);
                        take.note_on(note.key, velocity, at, note.elapsed);
                    }
                    None => take.note_off(note.key, note.elapsed),
                }
            }
            self.take = Some(take);
        }
        if !recording {
            self.finish_take();
        }
    }

    /// Ends the take, notes still held ending at the playhead, and adds its notes to the
    /// pattern as one undo step.
    fn finish_take(&mut self) {
        let Some(take) = self.take.take() else {
            return;
        };
        let (track, pattern) = (take.track, take.pattern);
        let notes = take.finish(self.engine.playhead().elapsed);
        if notes.is_empty() {
            return;
        }
        let count = notes.len();
        let added = self.edit(|song| {
            let pattern = song.track_mut(track)?.pattern_mut(pattern)?;
            for note in notes {
                edit::notes::add_note(pattern, note);
            }
            Some(pattern.name.clone())
        });
        if let Some(name) = added {
            let notes = notes_text(count);
            self.log.info(format!("recorded {notes} into \"{name}\""));
        }
    }

    /// Releases every note `source` holds.
    pub fn release(&mut self, source: NoteSource) {
        let keys: Vec<u8> = self
            .held
            .keys()
            .filter(|(s, _)| *s == source)
            .map(|(_, k)| *k)
            .collect();
        for key in keys {
            self.note_off(source, key);
        }
    }

    pub fn release_all(&mut self) {
        self.held.clear();
        let _ = self.engine.all_notes_off();
    }

    /// Keys held live on `track`, for lighting up the piano.
    pub fn held_keys(&self, track: TrackId) -> impl Iterator<Item = u8> + '_ {
        self.held
            .iter()
            .filter(move |(_, t)| **t == track)
            .map(|((_, key), _)| *key)
    }

    pub fn holds(&self, source: NoteSource, key: u8) -> bool {
        self.held.contains_key(&(source, key))
    }

    // ---- Plugins ----------------------------------------------------------------------------

    /// Sets a parameter from the plugin panel: an undo step once the controls rest.
    pub fn set_param(&mut self, slot: SlotId, param_id: u32, value: f64) {
        let value_now = |studio: &mut Self| {
            let plugin = studio.engine.plugin_mut(slot);
            plugin.and_then(|p| p.param_value(param_id))
        };
        let before = value_now(self);
        match self.engine.set_param(slot, param_id, value) {
            Ok(()) => {
                self.session.mark_plugins_dirty();
                if let (Some(before), Some(after)) = (before, value_now(self)) {
                    self.knobs.changed(slot, param_id, before, after, true);
                }
            }
            Err(e) => self.log.error(format!("{e:#}")),
        }
    }

    /// The plugin's display text for a parameter value, or the number.
    pub fn param_text(&mut self, slot: SlotId, param_id: u32, value: f64) -> String {
        self.engine
            .plugin_mut(slot)
            .and_then(|p| p.value_to_text(param_id, value))
            .unwrap_or_else(|| format!("{value:.3}"))
    }

    pub fn slot_title(&self, slot: SlotId) -> String {
        self.slot_label(slot, "-")
    }

    /// What a slot is called: its label, or its plugin's name.
    pub fn slot_name(&self, slot: &song::PluginSlot) -> String {
        match &slot.label {
            Some(label) => label.clone(),
            None => self.catalog.name_of(&slot.plugin_id).to_owned(),
        }
    }

    /// "Track `separator` Slot name" ("Master" for the master bus), or "slot N" for a slot
    /// not in the song.
    fn slot_label(&self, slot: SlotId, separator: &str) -> String {
        let song = self.song();
        match (song.slot(slot), song.master_slot(slot)) {
            (Some((track, s)), _) => format!("{} {separator} {}", track.name, self.slot_name(s)),
            (None, Some(s)) => format!("Master {separator} {}", self.slot_name(s)),
            (None, None) => format!("slot {slot}"),
        }
    }

    pub fn toggle_editor(&mut self, slot: SlotId) {
        let title = self.slot_title(slot);
        let Some(plugin) = self.engine.plugin_mut(slot) else {
            self.log.error(format!("{title}: the plugin is not loaded"));
            return;
        };
        if plugin.is_gui_open() {
            plugin.close_gui();
            self.forget_key_names(slot);
            return;
        }
        match plugin.open_gui(&title) {
            Ok(()) => self.watch_plugin(slot),
            Err(e) => self.log.error(format!("{title}: {e:#}")),
        }
    }

    // ---- Sources ----------------------------------------------------------------------------

    /// Gives `track` another source, as one undo step. The one it had stays in the song with
    /// its settings as they are now, and one of `source`'s kind the track had before comes back
    /// as it was. An open editor is followed by the new instrument's.
    pub fn change_source(&mut self, track: TrackId, source: Source) {
        let Some(old) = self
            .song()
            .track(track)
            .map(|t| t.instrument().map(|s| s.id))
        else {
            return;
        };
        let live = old.and_then(|slot| self.live_slot(slot));
        let editor_open = old
            .and_then(|slot| self.engine.plugin(slot))
            .is_some_and(|plugin| plugin.is_gui_open());
        let new = self.edit(|song| {
            if let Some(live) = live
                && let Some(stored) = song.plugin_slot_mut(live.id)
            {
                *stored = live;
            }
            song.change_source(track, source).flatten()
        });
        match new {
            Some(slot) => self.select_slot(slot),
            None => self.fix_selection(),
        }
        if let Some(slot) = new.filter(|_| editor_open) {
            self.sync_engine();
            if self.engine.plugin(slot).is_some() {
                self.toggle_editor(slot);
            }
        }
    }

    // ---- Moving effects ---------------------------------------------------------------------

    /// Moves effect `slot` into `chain` before the effect at `index` as the chain is now (the
    /// end for `None`), as one undo step; see [`edit::chains::move_effect`]. The engine moves
    /// its running plugin along, editor and all. Moving into the master bus removes the effect's
    /// automation: ask first. Returns whether it moved.
    pub fn move_effect(&mut self, slot: SlotId, chain: Chain, index: Option<usize>) -> bool {
        let Some(effect) = self.song().plugin_slot(slot).map(|s| self.slot_name(s)) else {
            return false;
        };
        let from = edit::chains::chain_of(self.song(), slot).map(|(chain, _)| chain);
        // Should the engine have to build it afresh (into a full chain), it sounds as it does.
        let live = self.live_slot(slot);
        let moved = self.edit(|song| {
            if let (Some(live), Some(stored)) = (live, song.plugin_slot_mut(slot)) {
                *stored = live;
            }
            edit::chains::move_effect(song, slot, chain, index, &effect)
        });
        let Some(moved) = moved else {
            return false;
        };
        // The track panel keeps its chain; the effect left it.
        if self.sel.slot == Some(slot) && self.shown_chain() != Some(chain) {
            self.sel.slot = None;
        }
        self.fix_selection();
        if from == Some(chain) {
            return true;
        }
        let to = self.chain_name(chain);
        let lanes = match moved.lanes {
            1 => "1 automation lane".to_owned(),
            n => format!("{n} automation lanes"),
        };
        let mut message = match (moved.lanes, chain) {
            (0, _) => format!("Moved {effect} to {to}"),
            (_, Chain::Master) => format!("Moved {effect} to {to} and removed its {lanes}"),
            (_, Chain::Track(_)) => format!("Moved {effect} to {to} with its {lanes}"),
        };
        if let Some(key) = moved.dropped_sidechain {
            let key = self.chain_name(Chain::Track(key));
            message += &format!("; its sidechain no longer listens to {key}, which would loop");
        }
        self.log.info(message);
        true
    }

    /// Copies effect `slot` into `chain` before the effect at `index` (the end for `None`) as a
    /// new slot, as one undo step: the same plugin, label and bypass, with its settings as they
    /// are now. Its automation stays with the original. Returns the copy's slot.
    pub fn copy_effect(
        &mut self,
        slot: SlotId,
        chain: Chain,
        index: Option<usize>,
    ) -> Option<SlotId> {
        let copy = self.live_slot(slot)?;
        let effect = self.slot_name(&copy);
        let key = copy.sidechain.map(|s| s.track);
        let id = self.edit(|song| edit::chains::insert_copy(song, copy, chain, index))?;
        let to = self.chain_name(chain);
        let kept = self.song().plugin_slot(id).and_then(|s| s.sidechain);
        match key.filter(|_| kept.is_none()) {
            Some(key) => {
                let key = self.chain_name(Chain::Track(key));
                self.log.info(format!(
                    "Copied {effect} to {to}, without its sidechain: listening to {key} there \
                     would loop"
                ));
            }
            None => self.log.info(format!("Copied {effect} to {to}")),
        }
        Some(id)
    }

    /// `slot` as it is in the song, with its plugin's state and bundle as they are now (unless
    /// its saved state did not load, which is kept).
    fn live_slot(&mut self, slot: SlotId) -> Option<song::PluginSlot> {
        let mut live = self.song().plugin_slot(slot)?.clone();
        if self.engine.state_problem(slot).is_some() {
            return Some(live);
        }
        if let Some(plugin) = self.engine.plugin_mut(slot) {
            live.bundle = Some(plugin.bundle_path().to_path_buf());
            if plugin.can_save_state()
                && let Ok(state) = plugin.save_state()
            {
                live.state = Some(state);
                live.state_damage = None;
            }
        }
        Some(live)
    }

    /// "the master bus", or the track's name.
    pub fn chain_name(&self, chain: Chain) -> String {
        match chain {
            Chain::Master => "the master bus".to_owned(),
            Chain::Track(id) => self
                .song()
                .track(id)
                .map_or_else(|| format!("track {id}"), |t| t.name.clone()),
        }
    }

    // ---- Settings changed inside plugins ----------------------------------------------------

    /// Starts comparing `slot`'s plugin with its state now, as opening its editor does: an
    /// editor can change settings without telling the host.
    pub fn watch_plugin(&mut self, slot: SlotId) {
        if self.editor_states.contains_key(&slot) {
            return;
        }
        let plugin = self.engine.plugin_mut(slot).filter(|p| p.can_save_state());
        if let Some(state) = plugin.and_then(|p| p.save_state().ok()) {
            self.editor_states.insert(slot, state);
        }
    }

    /// Whether the song has unsaved changes, counting settings that a plugin whose editor
    /// was opened changed without telling the host. Marks the song unsaved if one did; no
    /// undo step is made.
    pub fn unsaved_changes(&mut self) -> bool {
        if !self.session.is_dirty() && self.watched_plugin_changed() {
            self.session.mark_plugins_dirty();
        }
        self.session.is_dirty()
    }

    fn watched_plugin_changed(&mut self) -> bool {
        let slots: Vec<SlotId> = self.editor_states.keys().copied().collect();
        slots.into_iter().any(|slot| self.plugin_changed(slot))
    }

    fn plugin_changed(&mut self, slot: SlotId) -> bool {
        // A state that did not load is not saved over, whatever the plugin holds now.
        if self.engine.state_problem(slot).is_some() {
            return false;
        }
        let automated = self.automated_params(slot);
        let Some(before) = self.editor_states.get(&slot) else {
            return false;
        };
        let Some(now) = self
            .engine
            .plugin_mut(slot)
            .and_then(|p| p.save_state().ok())
        else {
            return false;
        };
        let changed = !states::same_settings(before, &now, &automated);
        if changed {
            self.forget_key_names(slot);
        }
        changed
    }

    /// Names for the keys of `track`'s instrument when it is Tumeric Sampler: the names of the
    /// zones on each key (see [`sampler_core::state::key_names`]). Read from the plugin, whose
    /// kit its editor changes: again when the editor closes or the settings are seen to
    /// change, and every second while the editor is open.
    pub fn key_names(&mut self, track: TrackId) -> Option<Arc<BTreeMap<u8, String>>> {
        const REREAD: Duration = Duration::from_secs(1);
        let slot = self.song().track(track)?.instrument()?;
        if slot.plugin_id != sampler_core::state::PLUGIN_ID {
            return None;
        }
        let (id, saved) = (slot.id, slot.state.clone());
        let editing = self.engine.plugin(id).is_some_and(|p| p.is_gui_open());
        let current = self
            .key_names
            .as_ref()
            .filter(|k| k.slot == id && !(editing && k.read.elapsed() >= REREAD));
        if current.is_none() {
            let live = self
                .engine
                .plugin_mut(id)
                .filter(|p| p.can_save_state())
                .and_then(|p| p.save_state().ok());
            let kit = live
                .or(saved)
                .and_then(|s| sampler_core::state::kit_from_state(&s));
            let names = kit.map(|kit| sampler_core::state::key_names(&kit));
            self.key_names = Some(KeyNames {
                slot: id,
                names: Arc::new(names.unwrap_or_default()),
                read: Instant::now(),
            });
        }
        self.key_names.as_ref().map(|k| k.names.clone())
    }

    fn forget_key_names(&mut self, slot: SlotId) {
        if self.key_names.as_ref().is_some_and(|k| k.slot == slot) {
            self.key_names = None;
        }
    }

    /// The parameters of `slot` the song automates.
    fn automated_params(&self, slot: SlotId) -> Vec<u32> {
        let lanes = self.song().tracks.iter().flat_map(|t| &t.patterns);
        lanes
            .flat_map(|p| &p.automation)
            .filter(|lane| lane.target.slot == slot)
            .map(|lane| lane.target.param_id)
            .collect()
    }

    /// Now and then, while the song looks saved, compares the watched plugins, so the title
    /// shows unsaved settings soon after they change.
    fn check_watched_plugins(&mut self) {
        const INTERVAL: Duration = Duration::from_millis(1500);
        if self.editor_states.is_empty()
            || self.session.is_dirty()
            || self.session.in_gesture()
            || self.last_state_check.elapsed() < INTERVAL
        {
            return;
        }
        self.last_state_check = Instant::now();
        self.unsaved_changes();
    }

    /// Keeps a copy of a song with unsaved changes, every few seconds while it changes.
    fn keep_safe(&mut self) {
        let dirty = self.session.is_dirty();
        let state = (self.song_number, self.session.changes());
        let Some(recovery) = &mut self.recovery else {
            return;
        };
        if !dirty {
            recovery.forget();
        } else if recovery.is_due(state) && !self.session.in_gesture() {
            self.start_copy();
        }
    }

    fn start_copy(&mut self) {
        let song = self.snapshot();
        let path = self.session.path.clone();
        let state = (self.song_number, self.session.changes());
        let Some(recovery) = &mut self.recovery else {
            return;
        };
        let last = recovery.keep(song, path, state);
        self.note_copy(last);
    }

    /// Writes a copy now and waits for it; false if there is none then.
    pub fn keep_copy(&mut self) -> bool {
        self.start_copy();
        let Some(recovery) = &mut self.recovery else {
            return false;
        };
        let written = recovery.settle();
        let kept = written.is_ok();
        self.note_copy(written);
        kept
    }

    /// Says once that copies cannot be written.
    fn note_copy(&mut self, written: Result<()>) {
        if let Err(e) = &written
            && !self.recovery_failed
        {
            self.log
                .warn(format!("unsaved work is not kept safe from a crash: {e:#}"));
        }
        self.recovery_failed = written.is_err();
    }

    /// After saving: open editors are compared with what was saved; closed ones no longer.
    fn rewatch_saved_plugins(&mut self) {
        let open: Vec<SlotId> = self
            .editor_states
            .keys()
            .copied()
            .filter(|slot| self.engine.plugin(*slot).is_some_and(|p| p.is_gui_open()))
            .collect();
        self.editor_states = open
            .into_iter()
            .filter_map(|slot| Some((slot, self.song().plugin_slot(slot)?.state.clone()?)))
            .collect();
    }

    /// Adds an automation lane for a parameter to the pattern being edited on its track,
    /// starting from the parameter's current value.
    pub fn automate(&mut self, slot: SlotId, param_id: u32) {
        let Some(track) = edit::tracks::track_of_slot(self.song(), slot) else {
            if edit::tracks::is_master_slot(self.song(), slot) {
                self.log.warn(
                    "master effects cannot be automated yet: automation lives in a track's patterns",
                );
            }
            return;
        };
        self.select_track(track);
        let Some(pattern) = self.pattern_of(track) else {
            self.log.warn("the track has no pattern to automate in");
            return;
        };
        let value = self
            .engine
            .plugin(slot)
            .and_then(|p| p.param_value(param_id))
            .unwrap_or(0.0);
        let target = ParamTarget { slot, param_id };
        self.edit(|song| {
            if let Some(p) = song.track_mut(track).and_then(|t| t.pattern_mut(pattern)) {
                edit::automation::add_lane(p, target, value);
            }
        });
        self.views.bottom = crate::views::BottomTab::Pattern;
    }

    /// Copies the selected clip's pattern for [`paste_clip`](Self::paste_clip); returns its
    /// name.
    pub fn copy_clip(&mut self) -> Option<String> {
        let clip = *self.song().arrangement.get(self.sel.clip?)?;
        let clipboard = edit::arrangement::Clipboard::new(self.song(), clip.track, clip.pattern)?;
        let name = clipboard.pattern.name.clone();
        self.clipboard = Some(clipboard);
        self.log.info(format!("Copied {name}"));
        Some(name)
    }

    /// Pastes the copied pattern as a clip at the arrangement's cursor, or else right after the
    /// selected clip, as one undo step; selects the clip, opens its pattern and moves the
    /// cursor to its end, so pasting again lays the next one after it. Returns whether it
    /// pasted.
    pub fn paste_clip(&mut self) -> bool {
        let Some(mut clipboard) = self.clipboard.take() else {
            return false;
        };
        let after = self
            .sel
            .clip
            .and_then(|clip| edit::arrangement::after_clip(self.song(), clip));
        let target = self.views.arrangement.cursor.or(after);
        let pasted = target.and_then(|(track, tick)| {
            self.edit(|song| edit::arrangement::paste(song, &mut clipboard, track, tick))
        });
        self.clipboard = Some(clipboard);
        let Some(pasted) = pasted else {
            return false;
        };
        self.show_placed(pasted.track, pasted.pattern, pasted.clip);
        self.views.arrangement.cursor = Some((pasted.track, pasted.end));
        true
    }

    /// Places a copy of the selected clip right after it, as one undo step, and selects it.
    pub fn duplicate_clip(&mut self) {
        let Some(index) = self.sel.clip else { return };
        let copy = self.edit(|song| edit::arrangement::duplicate_clip(song, index));
        if copy.is_some() {
            self.sel.clip = copy;
            self.views.arrangement.cursor = None;
        }
    }

    /// Copies the selected notes for [`paste_notes`](Self::paste_notes); returns how many.
    pub fn copy_notes(&mut self) -> usize {
        let Some(pattern) = self.pattern() else {
            return 0;
        };
        let copied: Vec<Note> = self
            .sel
            .notes
            .iter()
            .filter_map(|&i| pattern.notes.get(i).copied())
            .collect();
        let count = copied.len();
        if count > 0 {
            self.note_clipboard = copied;
            self.log.info(format!("Copied {}", notes_text(count)));
        }
        count
    }

    /// Pastes the copied notes into the open pattern as one undo step and selects them: the
    /// first copied note at `at` (a tick and a key), or else all of them after the pattern's
    /// last note, in whole grid steps of `step`. The pattern grows to whole bars to hold them.
    /// Returns whether it pasted.
    pub fn paste_notes(&mut self, at: Option<(Tick, u8)>, step: Tick) -> bool {
        let copied = std::mem::take(&mut self.note_clipboard);
        let first = edit::notes::first_note(&copied);
        let shift = first.zip(self.pattern()).map(|(first, pattern)| match at {
            Some((tick, key)) => (
                tick as i64 - first.start as i64,
                key as i32 - first.key as i32,
            ),
            None => (edit::notes::shift_past_notes(pattern, first.start, step), 0),
        });
        let bar = self.song().timing().ticks_per_bar();
        let pasted = shift
            .and_then(|(ticks, keys)| {
                self.edit_pattern(|p| edit::notes::paste_notes(p, &copied, ticks, keys, bar))
            })
            .unwrap_or_default();
        self.note_clipboard = copied;
        if pasted.is_empty() {
            return false;
        }
        self.log
            .info(format!("Pasted {}", notes_text(pasted.len())));
        self.sel.notes = pasted;
        true
    }

    /// Makes a new empty one-bar pattern on `track` with a clip of it at `start`, as one undo
    /// step, and opens it (a double-click on empty lane space).
    pub fn new_pattern_clip(&mut self, track: TrackId, start: Tick) -> bool {
        let made = self.edit(|song| edit::arrangement::new_pattern_clip(song, track, start));
        let Some((pattern, clip)) = made else {
            return false;
        };
        self.show_placed(track, pattern, clip);
        self.views.arrangement.cursor = None;
        true
    }

    /// Places a clip of `pattern` of `track` at `start`, as one undo step, opens it and moves
    /// the cursor to its end.
    pub fn place_pattern(&mut self, track: TrackId, pattern: PatternId, start: Tick) -> bool {
        let song = self.song();
        let Some(length) = song
            .track(track)
            .and_then(|t| t.pattern(pattern))
            .map(|p| p.length)
        else {
            return false;
        };
        let end = start + length;
        let clip = self.edit(|song| edit::arrangement::place_clip(song, track, pattern, start));
        self.show_placed(track, pattern, clip);
        self.views.arrangement.cursor = Some((track, end));
        true
    }

    /// Gives the selected clip a copy of its pattern of its own, as one undo step, and opens
    /// the copy; for a clip whose pattern other clips play too.
    pub fn make_clip_unique(&mut self) -> bool {
        let Some(index) = self.sel.clip else {
            return false;
        };
        let Some(copy) = self.edit(|song| edit::arrangement::make_unique(song, index)) else {
            return false;
        };
        let track = self.song().arrangement[index].track;
        self.select_pattern(track, copy);
        if let Some(pattern) = self.pattern() {
            let name = pattern.name.clone();
            self.log.info(format!("the clip now plays {name}"));
        }
        true
    }

    /// Selects a clip just placed and opens its pattern in the editor.
    pub(crate) fn show_placed(&mut self, track: TrackId, pattern: PatternId, clip: usize) {
        self.select_track(track);
        self.select_pattern(track, pattern);
        self.sel.clip = Some(clip);
        self.views.bottom = crate::views::BottomTab::Pattern;
    }

    /// Adds a note lane for `target` to the selected pattern, leaving its notes as drawn.
    pub fn automate_notes(&mut self, target: NoteTarget) {
        if self.pattern().is_none() {
            self.log.warn("the track has no pattern to automate in");
            return;
        }
        self.edit_pattern(|p| edit::automation::add_note_lane(p, target));
        self.views.bottom = crate::views::BottomTab::Pattern;
    }

    /// A one-line summary of the song, playback, meters and selection, for scripted runs.
    pub fn describe(&self) -> String {
        let song = self.song();
        let playhead = self.engine.playhead();
        let master = self.meters.master[0]
            .peak_db
            .max(self.meters.master[1].peak_db);
        let tracks: Vec<String> = song
            .tracks
            .iter()
            .map(|t| {
                let source = match &t.source {
                    song::Source::Instrument(s) => self.catalog.name_of(&s.plugin_id).to_owned(),
                    song::Source::TestSignal(s) => format!("signal {:?}", s.kind),
                    song::Source::None => "none".into(),
                };
                let effects: Vec<&str> = t
                    .effects
                    .iter()
                    .map(|s| self.catalog.name_of(&s.plugin_id))
                    .collect();
                let level = self
                    .meters
                    .tracks
                    .get(&t.id)
                    .map_or(analysis::to_db(0.0), |l| l.peak_db);
                let notes: usize = t.patterns.iter().map(|p| p.notes.len()).sum();
                let lanes: usize = t
                    .patterns
                    .iter()
                    .map(|p| p.automation.len() + p.note_lanes.len())
                    .sum();
                format!(
                    "{}[{source} -> {effects:?}, patterns {}, notes {notes}, lanes {lanes}, \
                     peak {level:.1} dB]",
                    t.name,
                    t.patterns.len()
                )
            })
            .collect();
        let editor = self
            .editor_change
            .map(|c| {
                format!(
                    "slot {} param {} = {:.4} (#{})",
                    c.slot, c.param_id, c.value, c.count
                )
            })
            .unwrap_or_else(|| "none".into());
        let master_effects: Vec<&str> = song
            .master
            .effects
            .iter()
            .map(|s| self.catalog.name_of(&s.plugin_id))
            .collect();
        format!(
            "playing={} tick={:.0} master_peak={master:.1}dB master=[{master_effects:?}, {:.1} dB, \
             selected={}] tracks={tracks:?} clips={} loop={:?} \
             selected_notes={} editor_change={editor} bench_in_rms={:.1} bench_out_rms={:.1} \
             bench_out_peak_hz={:.0} bench_in_residual={:.1} bench_out_residual={:.1} dirty={} \
             importing={} last_log={:?}",
            playhead.playing,
            playhead.tick,
            song.master.volume_db,
            self.sel.master,
            song.arrangement.len(),
            song.loop_region.map(|r| (r.start, r.end)),
            self.sel.notes.len(),
            self.bench.pre_level.rms_db,
            self.bench.post_level.rms_db,
            self.bench.post_spectrum.peak_hz(20.0),
            self.bench.pre_spectrum.residual_db(20.0, 8),
            self.bench.post_spectrum.residual_db(20.0, 8),
            self.session.is_dirty(),
            self.import.is_some(),
            self.log.latest().map(|e| e.text.as_str()).unwrap_or(""),
        )
    }

    // ---- Files ------------------------------------------------------------------------------

    /// Replaces the song, e.g. after New or Open. Every plugin is created afresh so saved
    /// states apply.
    pub fn replace_song(&mut self, song: Song, path: Option<PathBuf>) {
        self.end_gesture();
        self.release_all();
        // A proposal is for a track of the song that goes, and so is a take.
        self.cancel_propose();
        self.take = None;
        self.views.dialogs.propose = None;
        let _ = self.engine.stop();
        let _ = self.engine.seek(0);
        self.log.failed(self.engine.unload());
        self.session = Session::new(song, path);
        self.knobs.clear();
        self.song_number += 1;
        self.editor_states.clear();
        self.views.tracks.label = None;
        self.views.effect_moves = Default::default();
        self.views.arrangement.cursor = None;
        self.clipboard = None;
        self.sel = Selection::default();
        self.views.arrangement.tempo.editing = None;
        self.views.arrangement.fit_pending = true;
        // The report belongs to the song it was for.
        self.views.show_import_report = false;
        // A song opens ready to play: left in pattern mode, only one of its patterns would sound.
        self.playback = Playback::default();
        self.song_position = 0;
        self.send_loop_enabled();
        self.synced = None;
        self.meters = Meters::default();
        self.fix_selection();
        self.sync_engine();
    }

    pub fn open(&mut self, path: &Path) -> Result<()> {
        let song = song_files::load(path).with_context(|| format!("opening {}", path.display()))?;
        self.replace_song(song, Some(path.to_path_buf()));
        self.log.info(format!("opened {}", path.display()));
        self.remember_recent(path);
        Ok(())
    }

    /// Opens a song that a crash left behind, as a song with unsaved changes.
    pub fn open_left_behind(&mut self, left: LeftBehind) {
        let song = match left.load() {
            Ok(song) => song,
            Err(e) => {
                self.log.error(format!("{e:#}"));
                return;
            }
        };
        self.replace_song(song, left.path.clone());
        self.session.mark_unsaved();
        let name = left.name();
        // The old copy goes once this session has one.
        if self.keep_copy() {
            left.discard();
        }
        self.log
            .info(format!("{name} is back with its unsaved changes"));
    }

    /// Puts `path` first in File > Recent.
    pub fn remember_recent(&mut self, path: &Path) {
        if let Err(e) = self.recent.add(path) {
            self.log
                .warn(format!("could not update the recent songs list: {e}"));
        }
    }

    /// The current song with the live plugin states stored in it. Slots whose state cannot
    /// be stored keep their earlier one, and are reported.
    fn song_with_states(&mut self) -> Song {
        let mut song = self.session.song().clone();
        if let Err(errors) = self.engine.store_plugin_states(&mut song) {
            for error in errors.slots() {
                let name = error
                    .slot
                    .map_or(String::new(), |slot| self.slot_title(slot));
                self.log.warn(format!("{name}: {}", error.message));
            }
        }
        song
    }

    /// Stores the plugins' states in the song and writes it.
    pub fn save(&mut self, path: &Path) -> Result<()> {
        self.end_gesture();
        // Knob turns still waiting to be an undo step are saved too: as a step made after the
        // save, they would count as a change to it.
        self.finish_knobs(true);
        let song = self.song_with_states();
        // A song that would not load again is not written over a good file.
        song.validate()
            .with_context(|| format!("not saving {}", path.display()))?;
        song_files::for_saving(&song, path)
            .save(path)
            .with_context(|| format!("saving {}", path.display()))?;
        self.session.replace_quietly(song);
        self.session.mark_saved(path.to_path_buf());
        self.rewatch_saved_plugins();
        self.remember_recent(path);
        self.log
            .summary(LogLevel::Info, format!("saved {}", path.display()));
        Ok(())
    }

    /// Renders the song to a file in the export format in the background, with the plugins
    /// as they sound now. The song remembers the file and the settings for
    /// [`export_again`](Self::export_again).
    pub fn start_export(&mut self, path: PathBuf) -> Result<()> {
        let settings = self.export_settings.clone();
        self.export_with(path, settings)
    }

    /// Exports a file per layer beside `resource` and the Godot resource that plays them,
    /// with the export format's settings. Refused outside a Godot project.
    pub fn start_layer_export(&mut self, resource: PathBuf) -> Result<()> {
        let settings = ExportSettings {
            layers: true,
            ..self.export_settings.clone()
        };
        self.export_with(resource, settings)
    }

    /// Exports the song as it was last exported: to the same file, with the same settings.
    pub fn export_again(&mut self) -> Result<()> {
        let Some(last) = self.song().last_export.clone() else {
            return Err(anyhow!("this song has not been exported yet"));
        };
        self.export_with(last.path.clone(), ExportSettings::of(&last))
    }

    fn export_with(&mut self, path: PathBuf, settings: ExportSettings) -> Result<()> {
        if self.export.is_some() {
            return Err(anyhow!("an export is already running"));
        }
        let path = std::path::absolute(&path).unwrap_or(path);
        if settings.layers {
            export_file::layers::project_of(&path)?;
        }
        self.session
            .remember_export(settings.to_last_export(path.clone()));
        let mut song = self.song_with_states();
        if song.arrangement.is_empty() {
            self.log
                .warn("the arrangement is empty: the export holds only the plugins' tail");
        }
        if let Some(dir) = self.song_dir() {
            resolve_paths(&mut song, &dir);
        }
        self.log.info(format!("exporting {}...", path.display()));
        if settings.looping.lacks_intro(&song) {
            self.log.info(
                "Intro + loop: the loop starts at the song's start, so there is no intro; \
                 exporting a plain loop",
            );
        }
        self.export = Some(ExportJob::start(
            song,
            path,
            settings,
            self.plugin_dirs.clone(),
        ));
        Ok(())
    }

    fn poll_export(&mut self) {
        let Some(result) = self.export.as_ref().and_then(ExportJob::poll) else {
            return;
        };
        self.export = None;
        match result {
            Ok(summary) => {
                let clip_note = match summary.over_full_scale {
                    0 => String::new(),
                    count if summary.format.clips() => format!(", {count} samples clipped"),
                    count => format!(", {count} samples over 0 dBFS, which players may clip"),
                };
                let loop_note = summary
                    .looping
                    .map(|l| format!(", loop {}..{} samples", l.start, l.end))
                    .unwrap_or_default();
                let godot_note = godot_note(summary.godot, summary.godot_import.as_ref())
                    .map(|note| format!("; {note}"))
                    .unwrap_or_default();
                let layers = match summary.layers.as_slice() {
                    [] => String::new(),
                    layers => format!(" with {} layers ({})", layers.len(), layers.join(", ")),
                };
                let mut text = format!(
                    "exported {}{layers} ({:.2} s, peak {:.1} dBFS{clip_note}{loop_note}){godot_note}",
                    summary.path.display(),
                    summary.seconds,
                    analysis::to_db(summary.peak)
                );
                let mut level = LogLevel::Info;
                // The file is written; only Godot's settings for it are not.
                if let Some(GodotImport::Failed(why)) = &summary.godot_import {
                    level = LogLevel::Warning;
                    text.push_str(&format!("; {why}"));
                }
                self.log.summary(level, text);
            }
            Err(e) => self
                .log
                .summary(LogLevel::Error, format!("export failed: {e:#}")),
        }
    }

    /// Stops a running export; its file is not written.
    pub fn cancel_export(&mut self) {
        if let Some(job) = self.export.take() {
            job.cancel(Duration::from_secs(1));
            let path = job.path.display();
            self.log.info(format!("the export to {path} was stopped"));
        }
    }

    /// Imports a Live set in the background; [`poll`](Self::poll) opens the song when it is
    /// done. The user has already agreed to discard the song's unsaved changes.
    pub fn start_import(&mut self, request: ImportRequest) -> Result<()> {
        if self.import.is_some() {
            return Err(anyhow!("an import is already running"));
        }
        self.import_may_discard = self
            .unsaved_changes()
            .then(|| (self.song_number, self.session.changes()));
        self.log.info(format!(
            "importing {} into {}...",
            request.set.display(),
            request.out.display()
        ));
        self.import = Some(ImportJob::start(request));
        Ok(())
    }

    fn poll_import(&mut self) {
        let Some(result) = self.import.as_ref().and_then(ImportJob::poll) else {
            return;
        };
        let job = self.import.take().expect("polled above");
        let may_discard = self.import_may_discard.take();
        match result {
            Ok(summary) => {
                self.last_import = Some(summary);
                let current = (self.song_number, self.session.changes());
                if self.unsaved_changes() && may_discard != Some(current) {
                    // Changed while the import ran: ask again (after any question already open).
                    crate::views::files::guarded(self, crate::views::files::Discard::OpenImported);
                } else {
                    self.open_imported();
                }
            }
            Err(e) => self.log.summary(
                LogLevel::Error,
                format!("importing {} failed: {e:#}", job.request.set.display()),
            ),
        }
    }

    /// Opens the song the last import wrote and shows its report.
    pub fn open_imported(&mut self) {
        let Some(summary) = self.last_import.clone() else {
            return;
        };
        if let Err(e) = self.open(&summary.song_path) {
            self.log.error(format!("{e:#}"));
            return;
        }
        let level = if summary.missing > 0 {
            LogLevel::Warning
        } else {
            LogLevel::Info
        };
        self.log.summary(level, summary.status());
        self.report = Some(ReportView::of_import(&summary));
        self.views.show_import_report = true;
    }

    /// Whether File > Import report has a report to show: the one beside the open song, or
    /// this session's last import.
    pub fn has_import_report(&self) -> bool {
        self.last_import.is_some()
            || self
                .session
                .path
                .as_deref()
                .is_some_and(|p| report_file(p).is_file())
    }

    /// Shows the report of the import that wrote the open song, read from beside it, or else
    /// this session's last import.
    pub fn show_import_report(&mut self) {
        let path = self.session.path.clone();
        let last = self.last_import.as_ref();
        let report = match (path, last) {
            (Some(path), Some(last)) if last.song_path == path => Ok(ReportView::of_import(last)),
            (Some(path), _) if report_file(&path).is_file() => ReportView::read(&path),
            (_, Some(last)) => Ok(ReportView::of_import(last)),
            (_, None) => Err(anyhow!("this song has no import report beside it")),
        };
        match report {
            Ok(report) => {
                self.report = Some(report);
                self.views.show_import_report = true;
            }
            Err(e) => self.log.error(format!("{e:#}")),
        }
    }

    /// Before quitting: stop a running export and a pattern proposal, release notes and hand
    /// every plugin back for deactivation while the audio still runs. Returns once nothing is
    /// pending or after `timeout`.
    pub fn shut_down(&mut self, timeout: std::time::Duration) {
        self.cancel_export();
        self.cancel_propose();
        self.release_all();
        let _ = self.engine.stop();
        let _ = self.engine.unload();
        self.engine.wait_for_retirements(timeout);
    }
}

/// "1 note", "3 notes".
pub(crate) fn notes_text(count: usize) -> String {
    match count {
        1 => "1 note".to_owned(),
        n => format!("{n} notes"),
    }
}

//! The main-thread half of the engine.

use crate::command::{Chain, Command, Retired, SongMirror};
use crate::delay::{self, Hold};
use crate::latency::{self, Alignment, Link, Strip};
use crate::meter::{Meter, MeterReading, ProbeFrame};
use crate::routing::Routing;
use crate::signal::{SignalFiles, SignalSource};
use crate::track::{MAX_EFFECTS, Mix, SlotRuntime, SourceRuntime, TrackRuntime};
use crate::{EngineConfig, MAX_TRACKS, PlayedNote, Status};
use anyhow::{Result, anyhow, bail};
use host::{AudioProcessor, Bundle, HostEvent, PluginInstance, discovery};
use song::{
    Audibility, BarPosition, PluginSlot, SlotId, Song, Source, TestSignal, Tick, Timing, TrackId,
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const QUEUE_FULL: &str = "the engine's command queue is full; is the audio thread running?";

/// Something the GUI may want to show or react to, from [`EngineHandle::poll`].
#[derive(Clone, Debug, PartialEq)]
pub enum EngineEvent {
    /// A plugin reported something; most often its editor changed a parameter.
    Plugin { slot: SlotId, event: HostEvent },
    /// Plugin `process` calls that failed since the last poll; their output was silenced.
    ProcessErrors(u32),
    /// Note or automation events dropped because a track's per-block queue was full.
    DroppedEvents(u32),
    /// A plugin was deactivated and activated again by
    /// [`restart_plugin`](EngineHandle::restart_plugin) and is processing again.
    PluginRestarted { slot: SlotId },
    /// A restarting plugin failed to activate again; its slot is silent or passes audio
    /// through until it is replaced.
    RestartFailed { slot: SlotId, message: String },
    /// Blocks containing NaN or infinite samples since the last poll. They were silenced
    /// before reaching the mixer. `slot` is the plugin that produced the last one, or `None`
    /// for a test signal.
    InvalidOutput { slot: Option<SlotId>, count: u32 },
    /// Commands that did not fit the queue. A `sync` that loses one fails; call it again.
    DroppedCommands(u32),
}

/// A slot (or test signal) that could not be prepared during [`EngineHandle::sync`]. The
/// track still plays: a missing instrument is silent and a missing effect passes through.
#[derive(Clone, Debug, PartialEq)]
pub struct SlotError {
    /// The track, or `None` for the master bus.
    pub track: Option<TrackId>,
    pub slot: Option<SlotId>,
    pub message: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SyncReport {
    pub errors: Vec<SlotError>,
}

/// Slots whose state [`EngineHandle::store_plugin_states`] could not store. Every other
/// slot was stored, so the song is still worth saving.
#[derive(Clone, Debug, PartialEq)]
pub struct StateErrors(Vec<SlotError>);

impl StateErrors {
    pub fn slots(&self) -> &[SlotError] {
        &self.0
    }
}

impl std::fmt::Display for StateErrors {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let n = self.0.len();
        write!(
            f,
            "the state of {n} plugin{} was not stored",
            if n == 1 { "" } else { "s" }
        )?;
        for error in &self.0 {
            let slot = error.slot.map_or("-".to_owned(), |s| s.to_string());
            write!(f, "; slot {slot}: {}", error.message)?;
        }
        Ok(())
    }
}

impl std::error::Error for StateErrors {}

/// Where playback is, as of the last processed block.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Playhead {
    pub playing: bool,
    pub sample: u64,
    pub seconds: f64,
    pub tick: f64,
    /// Ticks played since the transport last started, across loops and jumps (see
    /// [`PlayedNote::elapsed`](crate::PlayedNote::elapsed)).
    pub elapsed: f64,
    pub position: BarPosition,
    /// The tempo there.
    pub bpm: f64,
}

/// Controls the engine from the main (GUI) thread. Owns every [`PluginInstance`]; their
/// processors live in the [`Engine`](crate::Engine).
///
/// The song model stays with the caller: edit a [`Song`], then call [`sync`](Self::sync) and
/// the handle works out which plugins to create, move or retire. Call [`poll`](Self::poll)
/// regularly (every GUI frame) to service plugins and free retired objects.
pub struct EngineHandle {
    config: EngineConfig,
    commands: rtrb::Producer<Command>,
    retired: rtrb::Consumer<Retired>,
    status: Arc<Status>,
    master_meter: Arc<Meter>,
    scope: rtrb::Consumer<[f32; 2]>,
    probe: rtrb::Consumer<ProbeFrame>,
    played: rtrb::Consumer<PlayedNote>,
    song: Option<Song>,
    /// The tempo map of the last song synced (also when it was not sent again).
    timing: Timing,
    tracks: Vec<TrackMirror>,
    /// The render order of the last song synced.
    order: Vec<TrackId>,
    /// The cables last sent, or `None` when the engine's tracks have changed since.
    routing: Option<Routing>,
    master: MasterMirror,
    instances: HashMap<u64, Hosted>,
    slots: HashMap<SlotId, u64>,
    slot_errors: HashMap<SlotId, String>,
    next_key: u64,
    bundles: HashMap<String, Bundle>,
    search_paths: Vec<PathBuf>,
    /// Instance keys whose processor is out of its slot for a restart.
    restarting: HashSet<u64>,
    /// Restarting instances whose slot was retired while the processor was away; freed when
    /// the processor comes back.
    orphaned: HashSet<u64>,
    /// Events produced while freeing retired objects, returned by the next `poll`.
    pending_events: Vec<EngineEvent>,
    /// Why an instance's saved state was not loaded; its slot keeps that state when the
    /// song's states are stored, until [`accept_plugin_state`](Self::accept_plugin_state).
    state_problems: HashMap<u64, String>,
    /// Commands lost to a full queue since the last `poll`.
    dropped_commands: u32,
    signal_files: SignalFiles,
    /// How late the engine's output is, in frames, by the last plan (see [`crate::latency`]).
    output_latency: usize,
    /// A plugin's latency changed, or the plan's commands did not fit the queue: `poll` plans
    /// again.
    misaligned: bool,
}

struct Hosted {
    slot: SlotId,
    instance: PluginInstance,
    /// Removed from the song; waiting for the audio thread to return its processor.
    retiring: bool,
    /// What the plugin reported when it was activated or last said it changed, in frames.
    latency: usize,
}

/// What the audio thread has (or will have once queued commands run) for the master bus.
struct MasterMirror {
    effects: Vec<SlotMirror>,
    gain: f32,
}

/// What the audio thread has (or will have once queued commands run) for one track.
struct TrackMirror {
    id: TrackId,
    source: SourceMirror,
    effects: Vec<SlotMirror>,
    mix: Mix,
    meter: Arc<Meter>,
    /// How late the chain's output is, and how long the track's own sound waits in front of
    /// the effects, in frames.
    latency: usize,
    source_delay: usize,
}

#[derive(Clone, PartialEq)]
enum SourceMirror {
    None,
    Instrument(SlotMirror),
    Signal(TestSignal),
}

#[derive(Clone, PartialEq)]
struct SlotMirror {
    id: SlotId,
    plugin_id: String,
    bypass: bool,
    sidechain: Option<song::Sidechain>,
    /// The instance built for this slot. Slot ids can be reused within one `sync`, so
    /// releasing goes by key.
    key: u64,
    /// How its sidechain is lined up with its input.
    alignment: Alignment,
}

impl SlotMirror {
    /// A wanted slot, not built yet.
    fn of(slot: &PluginSlot) -> Self {
        Self::built(slot, 0)
    }

    fn built(slot: &PluginSlot, key: u64) -> Self {
        Self {
            id: slot.id,
            plugin_id: slot.plugin_id.clone(),
            bypass: slot.bypass,
            sidechain: slot.sidechain,
            key,
            alignment: Alignment::default(),
        }
    }

    /// The slot as the latency plan sees it.
    fn link(&self, instances: &HashMap<u64, Hosted>, instrument: bool) -> Link {
        if self.bypass {
            return Link {
                instrument,
                ..Link::default()
            };
        }
        Link {
            latency: instances.get(&self.key).map_or(0, |hosted| hosted.latency),
            key: self.sidechain.map(|sidechain| sidechain.track),
            instrument,
        }
    }

    fn same_plugin(&self, other: &SlotMirror) -> bool {
        self.id == other.id && self.plugin_id == other.plugin_id
    }
}

impl SourceMirror {
    /// The mirror of `source` as built into `runtime` (whose instrument has a key).
    fn built(source: &Source, runtime: &SourceRuntime) -> Self {
        match (source, runtime) {
            (Source::Instrument(slot), SourceRuntime::Instrument(built)) => {
                SourceMirror::Instrument(SlotMirror::built(slot, built.key))
            }
            _ => Self::of(source),
        }
    }

    fn of(source: &Source) -> Self {
        match source {
            Source::None => SourceMirror::None,
            Source::Instrument(slot) => SourceMirror::Instrument(SlotMirror::of(slot)),
            Source::TestSignal(signal) => SourceMirror::Signal(signal.clone()),
        }
    }

    /// Whether switching between the two needs a new source (as opposed to a bypass change).
    fn same_source(&self, other: &SourceMirror) -> bool {
        match (self, other) {
            (SourceMirror::None, SourceMirror::None) => true,
            (SourceMirror::Instrument(a), SourceMirror::Instrument(b)) => a.same_plugin(b),
            (SourceMirror::Signal(a), SourceMirror::Signal(b)) => a == b,
            _ => false,
        }
    }

    fn slot(&self) -> Option<(SlotId, u64)> {
        match self {
            SourceMirror::Instrument(slot) => Some((slot.id, slot.key)),
            _ => None,
        }
    }

    fn instrument_mut(&mut self) -> Option<&mut SlotMirror> {
        match self {
            SourceMirror::Instrument(slot) => Some(slot),
            _ => None,
        }
    }
}

impl TrackMirror {
    fn slots(&self) -> Vec<(SlotId, u64)> {
        self.source
            .slot()
            .into_iter()
            .chain(self.effects.iter().map(|e| (e.id, e.key)))
            .collect()
    }

    /// The chain as the latency plan sees it: the instrument, if there is one, then the
    /// effects.
    fn links(&self, instances: &HashMap<u64, Hosted>) -> Vec<Link> {
        let instrument = match &self.source {
            SourceMirror::Instrument(slot) => Some(slot.link(instances, true)),
            _ => None,
        };
        let effects = self.effects.iter().map(|e| e.link(instances, false));
        instrument.into_iter().chain(effects).collect()
    }

    /// The slots in the order of [`links`](Self::links).
    fn slots_mut(&mut self) -> impl Iterator<Item = &mut SlotMirror> {
        self.source
            .instrument_mut()
            .into_iter()
            .chain(self.effects.iter_mut())
    }
}

pub(crate) struct HandleParts {
    pub config: EngineConfig,
    pub commands: rtrb::Producer<Command>,
    pub retired: rtrb::Consumer<Retired>,
    pub status: Arc<Status>,
    pub master_meter: Arc<Meter>,
    pub scope: rtrb::Consumer<[f32; 2]>,
    pub probe: rtrb::Consumer<ProbeFrame>,
    pub played: rtrb::Consumer<PlayedNote>,
}

impl EngineHandle {
    pub(crate) fn new(parts: HandleParts) -> Self {
        let search_paths = discovery::search_paths(&parts.config.plugin_dirs);
        Self {
            config: parts.config,
            commands: parts.commands,
            retired: parts.retired,
            status: parts.status,
            master_meter: parts.master_meter,
            scope: parts.scope,
            probe: parts.probe,
            played: parts.played,
            song: None,
            timing: Timing::default(),
            tracks: Vec::new(),
            order: Vec::new(),
            routing: None,
            master: MasterMirror {
                effects: Vec::new(),
                gain: 1.0,
            },
            instances: HashMap::new(),
            slots: HashMap::new(),
            slot_errors: HashMap::new(),
            next_key: 1,
            bundles: HashMap::new(),
            search_paths,
            restarting: HashSet::new(),
            orphaned: HashSet::new(),
            pending_events: Vec::new(),
            state_problems: HashMap::new(),
            dropped_commands: 0,
            signal_files: SignalFiles::default(),
            output_latency: 0,
            misaligned: false,
        }
    }

    pub fn config(&self) -> &EngineConfig {
        &self.config
    }

    /// The song as of the last [`sync`](Self::sync).
    pub fn song(&self) -> Option<&Song> {
        self.song.as_ref()
    }

    // ---- Structure ----------------------------------------------------------------------

    /// Makes the engine play `song`: creates and activates plugins for new slots, retires
    /// removed ones, reorders effects (the master bus's too) and updates mixer settings,
    /// sequencing and the loop.
    /// Slots are matched by id, so unchanged plugins keep running (and keep their state), also
    /// an effect moved to another chain: its plugin moves along, editor and all.
    /// Saved plugin state is only applied when a slot is first created.
    ///
    /// Fails only if the audio thread is not consuming commands; plugin load failures are
    /// returned in the report and leave a silent or pass-through slot.
    pub fn sync(&mut self, song: &Song) -> Result<SyncReport> {
        // Every command this sync could send: removing what is there (a track, its source
        // and each effect, or moving the effect to another chain) and building what is wanted
        // (track, source, mix, and per effect an insert or move plus a bypass and a sidechain
        // change), the same for the master bus, the cables, and the delays that make up for
        // latency (one per track, two per plugin).
        let removals: usize = self.tracks.iter().map(|t| 2 + 2 * t.effects.len()).sum();
        let additions: usize = song.tracks.iter().map(|t| 4 + 4 * t.effects.len()).sum();
        let master = 2 * self.master.effects.len() + 1 + 4 * song.master.effects.len();
        let delays: usize = song.tracks.iter().map(|t| 3 + 2 * t.effects.len()).sum();
        let delays = delays + 2 * song.master.effects.len();
        let worst_case = 2 + removals + additions + master + delays;
        if self.commands.slots() < worst_case {
            bail!(QUEUE_FULL);
        }
        let dropped_before = self.dropped_commands;
        let mut report = SyncReport::default();
        if self.song.as_ref() != Some(song) {
            // The audio thread only sequences; mixer and plugin edits reach it as their own
            // commands, and a new song ends held notes, so it is sent only when needed.
            let timing = song.timing();
            let old = self.song.as_ref();
            let same_events = old.is_some_and(|old| same_events(old, song));
            if !(same_events && self.timing == timing) {
                self.send(Command::SetSong {
                    song: Box::new(SongMirror {
                        song: song.clone(),
                        timing: timing.clone(),
                    }),
                    tempo_only: same_events,
                });
            }
            self.song = Some(song.clone());
            self.timing = timing;
        }

        let wanted: HashSet<TrackId> = song.tracks.iter().map(|t| t.id).collect();
        let mut kept = Vec::new();
        for mirror in std::mem::take(&mut self.tracks) {
            if wanted.contains(&mirror.id) {
                kept.push(mirror);
            } else {
                self.remove_track(mirror);
            }
        }
        self.transfer_effects(&mut kept, song);
        let heard = song.audibility();

        if song.tracks.len() > MAX_TRACKS {
            report.errors.push(SlotError {
                track: Some(song.tracks[MAX_TRACKS].id),
                slot: None,
                message: format!("only the first {MAX_TRACKS} tracks are played"),
            });
        }
        for track in song.tracks.iter().take(MAX_TRACKS) {
            match kept.iter().position(|m| m.id == track.id) {
                Some(index) => {
                    let mut mirror = kept.swap_remove(index);
                    self.update_track(&mut mirror, track, &heard, &mut report);
                    self.tracks.push(mirror);
                }
                None => {
                    let (runtime, mirror) = self.build_track(track, &heard, &mut report);
                    self.send(Command::AddTrack(runtime));
                    self.tracks.push(mirror);
                    // New tracks join the engine's list at the end, wherever they render.
                    self.routing = None;
                }
            }
        }
        // Tracks pushed past the track limit stop playing.
        for mirror in kept {
            self.remove_track(mirror);
        }
        let mut effects = std::mem::take(&mut self.master.effects);
        self.update_chain(
            Chain::Master,
            &mut effects,
            &song.master.effects,
            &mut report,
        );
        self.master.effects = effects;
        let gain = song.master.volume_gain();
        if gain != self.master.gain {
            self.master.gain = gain;
            self.send(Command::SetMasterGain(gain));
        }
        self.order = song.render_order();
        self.order
            .retain(|id| self.tracks.iter().any(|t| t.id == *id));
        for broken in song.broken_sidechains() {
            report.errors.push(SlotError {
                track: broken.track,
                slot: Some(broken.slot),
                message: format!("{}; the sidechain may be silent", broken.problem),
            });
        }
        for broken in song.broken_cables() {
            report.errors.push(SlotError {
                track: Some(broken.from),
                slot: None,
                message: format!("{}; nothing comes through", broken.problem),
            });
        }
        self.align();
        let lost = self.dropped_commands - dropped_before;
        if lost > 0 {
            // Unreachable with the budget above; the next sync starts from a fresh song.
            self.song = None;
            bail!("{lost} engine commands did not fit the queue; sync again");
        }
        Ok(report)
    }

    /// Removes every track and master effect. Plugins are deactivated as the audio thread
    /// hands them back during later [`poll`](Self::poll)s; see
    /// [`pending_retirements`](Self::pending_retirements).
    pub fn unload(&mut self) -> Result<()> {
        if self.commands.slots() < self.tracks.len() + self.master.effects.len() {
            bail!(QUEUE_FULL);
        }
        for mirror in std::mem::take(&mut self.tracks) {
            self.remove_track(mirror);
        }
        for effect in std::mem::take(&mut self.master.effects) {
            let slot = effect.id;
            self.send(Command::RemoveEffect {
                chain: Chain::Master,
                slot,
            });
            self.release_slots(&[(slot, effect.key)]);
        }
        Ok(())
    }

    /// Plugins removed from the song whose processors the audio thread has not returned yet.
    /// Drop the handle only when this is zero (or after the engine is gone).
    pub fn pending_retirements(&self) -> usize {
        self.instances.values().filter(|h| h.retiring).count()
    }

    /// Polls until [`pending_retirements`](Self::pending_retirements) is zero or `timeout`
    /// has passed, while the audio thread hands the plugins back, e.g. after
    /// [`unload`](Self::unload) when quitting.
    pub fn wait_for_retirements(&mut self, timeout: Duration) {
        let start = Instant::now();
        while self.pending_retirements() > 0 && start.elapsed() < timeout {
            std::thread::sleep(Duration::from_millis(5));
            self.poll();
        }
    }

    /// Writes every live plugin's current state into the matching slots of `song`, e.g.
    /// before saving it. Slots keep the state they have when their plugin did not load,
    /// cannot save state, or did not accept its saved state (see
    /// [`accept_plugin_state`](Self::accept_plugin_state)). Failures are collected, not
    /// fatal: every other slot is stored either way.
    pub fn store_plugin_states(&mut self, song: &mut Song) -> Result<(), StateErrors> {
        let mut errors = Vec::new();
        for track in &mut song.tracks {
            let track_id = track.id;
            for slot in track.slots_mut() {
                errors.extend(self.store_plugin_state(Some(track_id), slot));
            }
        }
        for slot in &mut song.master.effects {
            errors.extend(self.store_plugin_state(None, slot));
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(StateErrors(errors))
        }
    }

    /// Stores one slot's live state; see [`store_plugin_states`](Self::store_plugin_states).
    fn store_plugin_state(
        &mut self,
        track: Option<TrackId>,
        slot: &mut PluginSlot,
    ) -> Option<SlotError> {
        let key = *self.slots.get(&slot.id)?;
        let hosted = self.instances.get_mut(&key)?;
        slot.bundle = Some(hosted.instance.bundle_path().to_path_buf());
        if let Some(problem) = self.state_problems.get(&key) {
            return Some(SlotError {
                track,
                slot: Some(slot.id),
                message: format!("kept the saved state that did not load ({problem})"),
            });
        }
        if !hosted.instance.can_save_state() {
            return None;
        }
        match hosted.instance.save_state() {
            Ok(bytes) => {
                slot.state = Some(bytes);
                slot.state_damage = None;
                None
            }
            Err(e) => Some(SlotError {
                track,
                slot: Some(slot.id),
                message: format!("{e:#}"),
            }),
        }
    }

    /// Why `slot`'s saved state was not loaded (the plugin runs with default settings), if
    /// it was not.
    pub fn state_problem(&self, slot: SlotId) -> Option<&str> {
        let key = self.slots.get(&slot)?;
        self.state_problems.get(key).map(String::as_str)
    }

    /// Lets [`store_plugin_states`](Self::store_plugin_states) replace a saved state that
    /// did not load with the plugin's current one. Returns whether there was one.
    pub fn accept_plugin_state(&mut self, slot: SlotId) -> bool {
        self.slots
            .get(&slot)
            .is_some_and(|key| self.state_problems.remove(key).is_some())
    }

    // ---- Plugins ------------------------------------------------------------------------

    /// The live plugin in `slot`: list parameters, open its editor, read values.
    pub fn plugin(&self, slot: SlotId) -> Option<&PluginInstance> {
        let key = self.slots.get(&slot)?;
        self.instances.get(key).map(|h| &h.instance)
    }

    /// How many blocks plugins with nothing to do have been left out of, all together.
    pub fn rested_blocks(&self) -> u64 {
        self.status.rested_blocks.load(Ordering::Relaxed)
    }

    /// Whether any plugin's editor is open.
    pub fn any_editor_open(&self) -> bool {
        self.instances.values().any(|h| h.instance.is_gui_open())
    }

    pub fn plugin_mut(&mut self, slot: SlotId) -> Option<&mut PluginInstance> {
        let key = self.slots.get(&slot)?;
        self.instances.get_mut(key).map(|h| &mut h.instance)
    }

    /// Why `slot` has no plugin, if it failed to load.
    pub fn slot_error(&self, slot: SlotId) -> Option<&str> {
        self.slot_errors.get(&slot).map(String::as_str)
    }

    /// Changes a parameter live; it reaches the plugin at the start of the next block.
    pub fn set_param(&mut self, slot: SlotId, param_id: u32, value: f64) -> Result<()> {
        self.plugin_mut(slot)
            .ok_or_else(|| anyhow!("no plugin in slot {slot}"))?
            .set_param(param_id, value)
    }

    /// Deactivates and reactivates the plugin in `slot`, as CLAP's `request_restart` asks
    /// (reported as [`HostEvent::RestartRequested`]). The instance, its parameters, state and
    /// editor are kept. While its processor is away the slot is silent (instrument) or passes
    /// audio through (effect); [`EngineEvent::PluginRestarted`] reports it running again.
    /// A restart already in progress is not repeated.
    pub fn restart_plugin(&mut self, slot: SlotId) -> Result<()> {
        let key = *self
            .slots
            .get(&slot)
            .ok_or_else(|| anyhow!("no plugin in slot {slot}"))?;
        let Some(hosted) = self.instances.get(&key) else {
            bail!("no plugin in slot {slot}");
        };
        if hosted.retiring || self.restarting.contains(&key) {
            return Ok(());
        }
        self.try_send(Command::ReplaceProcessor {
            slot,
            key,
            processor: Box::new(None),
        })?;
        self.restarting.insert(key);
        Ok(())
    }

    /// How late a track's chain puts out its sound, in samples: the latency its plugins
    /// report, bypassed ones left out, and any wait for a later sidechain.
    pub fn track_latency(&self, track: TrackId) -> u32 {
        let mirror = self.tracks.iter().find(|t| t.id == track);
        mirror.map_or(0, |t| t.latency as u32)
    }

    /// How late the engine's output is, in frames: the latency of the latest track's plugins
    /// and of the master bus's. Every other track is held back to join that one, so a note
    /// drawn on a sample is heard this many frames later, whatever its track. Offline
    /// renders of a song drop as many frames from the start.
    pub fn output_latency(&self) -> usize {
        self.output_latency
    }

    // ---- Live input and transport ---------------------------------------------------------

    /// Plays `key` on a track's instrument (or opens a `Notes`-gated test signal) until
    /// [`note_off`](Self::note_off), whether or not the transport is running.
    pub fn note_on(&mut self, track: TrackId, key: u8, velocity: f32) -> Result<()> {
        self.send_note(track, key, Some(velocity), false)
    }

    pub fn note_off(&mut self, track: TrackId, key: u8) -> Result<()> {
        self.send_note(track, key, None, false)
    }

    /// Like [`note_on`](Self::note_on), and while the transport plays the engine reports
    /// where it sounded ([`read_played`](Self::read_played)), for recording.
    pub fn note_on_reported(&mut self, track: TrackId, key: u8, velocity: f32) -> Result<()> {
        self.send_note(track, key, Some(velocity), true)
    }

    /// Like [`note_off`](Self::note_off), reported as [`note_on_reported`](Self::note_on_reported) is.
    pub fn note_off_reported(&mut self, track: TrackId, key: u8) -> Result<()> {
        self.send_note(track, key, None, true)
    }

    fn send_note(
        &mut self,
        track: TrackId,
        key: u8,
        velocity: Option<f32>,
        report: bool,
    ) -> Result<()> {
        self.try_send(Command::Note {
            track,
            key: key.min(127),
            velocity: velocity.unwrap_or(0.0),
            on: velocity.is_some(),
            report,
        })
    }

    /// Appends the reported live notes the engine played since the last call, in order.
    pub fn read_played(&mut self, out: &mut Vec<PlayedNote>) -> usize {
        drain(&mut self.played, out)
    }

    /// Ends every live and sequenced note on every track.
    pub fn all_notes_off(&mut self) -> Result<()> {
        self.try_send(Command::AllNotesOff)
    }

    pub fn play(&mut self) -> Result<()> {
        self.try_send(Command::Play)
    }

    /// Stops the transport where it is; sequenced notes end, plugin tails ring out.
    pub fn stop(&mut self) -> Result<()> {
        self.try_send(Command::Stop)
    }

    pub fn seek(&mut self, tick: Tick) -> Result<()> {
        let sample = self.timing.tick_to_sample(tick, self.config.sample_rate);
        self.try_send(Command::Seek(sample))
    }

    /// Whether playback follows the song's loop region (on by default).
    pub fn set_loop_enabled(&mut self, enabled: bool) -> Result<()> {
        self.try_send(Command::SetLoopEnabled(enabled))
    }

    /// How many more frames some plugin said it may keep sounding for after the last block:
    /// an echo or reverb its reported tail after its input fell silent, held or releasing
    /// voices `u64::MAX`. Zero once every audible plugin's reported tail has run out.
    pub fn tail_frames(&self) -> u64 {
        self.status.tail_frames.load(Ordering::Acquire)
    }

    pub fn playhead(&self) -> Playhead {
        let sample = self.status.position.load(Ordering::Acquire);
        let rate = self.config.sample_rate;
        let tick = self.timing.samples_to_ticks(sample as f64, rate);
        Playhead {
            playing: self.status.playing.load(Ordering::Acquire),
            sample,
            seconds: sample as f64 / rate,
            tick,
            elapsed: f64::from_bits(self.status.elapsed_ticks.load(Ordering::Acquire)),
            position: self.timing.position(tick.floor() as Tick),
            bpm: self.timing.bpm_at_sample(sample, rate),
        }
    }

    // ---- Meters ---------------------------------------------------------------------------

    /// Master levels; the peak resets with each call.
    pub fn master_meter(&self) -> MeterReading {
        self.master_meter.take()
    }

    /// A track's post-fader levels; the peak resets with each call.
    pub fn track_meter(&self, track: TrackId) -> Option<MeterReading> {
        self.tracks
            .iter()
            .find(|t| t.id == track)
            .map(|t| t.meter.take())
    }

    /// Appends the master frames rendered since the last call (up to
    /// [`SCOPE_FRAMES`](crate::SCOPE_FRAMES)) for an oscilloscope or spectrum view.
    pub fn read_scope(&mut self, out: &mut Vec<[f32; 2]>) -> usize {
        drain(&mut self.scope, out)
    }

    /// Chooses the track whose audio is copied to the probe ring: its source output before the
    /// effect chain and the chain's output before the fader, mute and solo. `None` turns the
    /// probe off. Frames still queued from an earlier choice are discarded.
    pub fn set_probe(&mut self, track: Option<TrackId>) -> Result<()> {
        self.try_send(Command::SetProbe(track))?;
        let mut discard = Vec::new();
        self.read_probe(&mut discard);
        Ok(())
    }

    /// Appends the probe frames rendered since the last call (up to
    /// [`PROBE_FRAMES`](crate::PROBE_FRAMES)), e.g. for comparing an effect's input and output.
    pub fn read_probe(&mut self, out: &mut Vec<ProbeFrame>) -> usize {
        drain(&mut self.probe, out)
    }

    // ---- Servicing --------------------------------------------------------------------------

    /// Frees objects the audio thread retired, services every plugin's main-thread requests
    /// and editor, and reports what happened.
    pub fn poll(&mut self) -> Vec<EngineEvent> {
        while let Ok(item) = self.retired.pop() {
            self.finish(item);
        }
        let mut events = std::mem::take(&mut self.pending_events);
        for hosted in self.instances.values_mut() {
            for event in hosted.instance.poll() {
                if let HostEvent::LatencyChanged { samples } = event {
                    hosted.latency = samples as usize;
                    self.misaligned = true;
                }
                events.push(EngineEvent::Plugin {
                    slot: hosted.slot,
                    event,
                });
            }
        }
        let errors = self.status.process_errors.swap(0, Ordering::AcqRel);
        if errors > 0 {
            events.push(EngineEvent::ProcessErrors(errors));
        }
        let dropped = self.status.dropped_events.swap(0, Ordering::AcqRel);
        if dropped > 0 {
            events.push(EngineEvent::DroppedEvents(dropped));
        }
        let invalid = self.status.invalid_output.swap(0, Ordering::AcqRel);
        if invalid > 0 {
            let slot = self.status.invalid_slot.load(Ordering::Acquire);
            events.push(EngineEvent::InvalidOutput {
                slot: (slot != u32::MAX).then_some(SlotId(slot)),
                count: invalid,
            });
        }
        if self.dropped_commands > 0 {
            events.push(EngineEvent::DroppedCommands(std::mem::take(
                &mut self.dropped_commands,
            )));
        }
        if self.misaligned {
            self.align();
        }
        events
    }

    // ---- Internals --------------------------------------------------------------------------

    fn try_send(&mut self, command: Command) -> Result<()> {
        self.commands.push(command).map_err(|_| anyhow!(QUEUE_FULL))
    }

    /// Sends a command whose room `sync` already checked. A command that still does not fit
    /// is counted (and fails the `sync`); anything it carried is freed here.
    fn send(&mut self, command: Command) {
        if let Err(rtrb::PushError::Full(command)) = self.commands.push(command) {
            self.dropped_commands += 1;
            // Unreachable after the room check, but never leak an activated plugin.
            match command {
                Command::AddTrack(track) => self.finish(Retired::Track(track)),
                Command::SetSource { source, .. } => self.finish(Retired::Source(source)),
                Command::InsertEffect { slot, .. } => self.finish(Retired::Slot(slot)),
                _ => {}
            }
        }
    }

    /// Plans the delays that make up for plugin latency (see [`crate::latency`]) and sends
    /// the ones that changed, and the cables between the tracks if they did. Without room for
    /// them all in the queue it sends none, and the next `poll` tries again.
    fn align(&mut self) {
        let slots: usize = self.tracks.iter().map(|t| 1 + t.effects.len()).sum();
        let most = 1 + self.tracks.len() + 2 * (slots + self.master.effects.len());
        self.misaligned = self.commands.slots() < most;
        if self.misaligned {
            return;
        }
        let Some(song) = &self.song else { return };
        let instances = &self.instances;
        let strip = |mirror: &TrackMirror| Strip {
            id: mirror.id,
            links: mirror.links(instances),
            fed_by: song.fed_by(mirror.id).map(|feeder| feeder.id).collect(),
            sounds: mirror.source != SourceMirror::None,
            to_mix: song.track(mirror.id).is_some_and(|t| t.output.is_none()),
        };
        self.order
            .retain(|id| self.tracks.iter().any(|t| t.id == *id));
        let mirrors = self.order.iter();
        let strips: Vec<Strip> = mirrors
            .filter_map(|id| self.tracks.iter().find(|t| t.id == *id))
            .map(strip)
            .collect();
        let master: Vec<Link> = (self.master.effects.iter())
            .map(|effect| effect.link(instances, false))
            .collect();
        let reach = delay::reach(self.config.sample_rate);
        let plan = latency::plan(&strips, &master, reach);
        let routing = Routing::new(song, &self.order, &plan, &song.audibility());

        let commands = &mut self.commands;
        // The room was checked above.
        let mut send = |command: Command| drop(commands.push(command));
        for (strip, planned) in strips.iter().zip(&plan.tracks) {
            let Some(track) = self.tracks.iter_mut().find(|t| t.id == strip.id) else {
                continue;
            };
            track.latency = planned.latency;
            if track.source_delay != planned.source_delay {
                track.source_delay = planned.source_delay;
                send(Command::SetSourceDelay {
                    track: track.id,
                    hold: hold(planned.source_delay),
                });
            }
            for (slot, alignment) in track.slots_mut().zip(&planned.links) {
                align_slot(slot, *alignment, &mut send);
            }
        }
        for (slot, alignment) in self.master.effects.iter_mut().zip(&plan.master) {
            align_slot(slot, *alignment, &mut send);
        }
        if self.routing.as_ref() != Some(&routing) {
            self.routing = Some(routing.clone());
            send(Command::SetRouting(Box::new(routing)));
        }
        self.output_latency = plan.output;
    }

    fn remove_track(&mut self, mirror: TrackMirror) {
        self.send(Command::RemoveTrack(mirror.id));
        self.release_slots(&mirror.slots());
    }

    /// Marks the instances `slots` were built with as retiring. A slot id that a newer
    /// instance took over in the same sync keeps pointing at that one.
    fn release_slots(&mut self, slots: &[(SlotId, u64)]) {
        for &(id, key) in slots {
            if self.slots.get(&id) == Some(&key) {
                self.slots.remove(&id);
                self.slot_errors.remove(&id);
            }
            self.state_problems.remove(&key);
            if let Some(hosted) = self.instances.get_mut(&key) {
                hosted.instance.close_gui();
                hosted.retiring = true;
            }
        }
    }

    fn finish(&mut self, item: Retired) {
        match item {
            // Freed here rather than on the audio thread.
            Retired::Song(song) => drop(song),
            Retired::Routing(routing) => drop(routing),
            Retired::Hold(hold) => drop(hold),
            Retired::Track(mut track) => {
                for slot in track.slots_mut() {
                    self.finish_slot(slot);
                }
            }
            Retired::Source(mut source) => {
                if let SourceRuntime::Instrument(slot) = &mut *source {
                    self.finish_slot(slot);
                }
            }
            Retired::Slot(mut slot) => self.finish_slot(&mut slot),
            Retired::Processor { key, mut processor } => {
                match processor.take() {
                    Some(processor) => self.reactivate(key, processor),
                    // The emptied box of a completed swap, or a slot that had gone.
                    None => {
                        self.restarting.remove(&key);
                    }
                }
            }
        }
    }

    /// The second half of a restart: the processor is back from the audio thread.
    fn reactivate(&mut self, key: u64, processor: AudioProcessor) {
        let (sample_rate, max_block) = (self.config.sample_rate, self.config.max_block as u32);
        let Some(hosted) = self.instances.get_mut(&key) else {
            self.restarting.remove(&key);
            return;
        };
        hosted.instance.deactivate(processor);
        let slot = hosted.slot;
        if hosted.retiring {
            self.restarting.remove(&key);
            if self.orphaned.remove(&key) {
                self.instances.remove(&key);
            }
            return;
        }
        match hosted.instance.activate(sample_rate, max_block) {
            Ok(processor) => {
                hosted.latency = hosted.instance.latency() as usize;
                self.misaligned = true;
                // `sync` and `poll` keep the queue drained; if it is full the restart is
                // abandoned and the plugin stays inactive rather than leaking.
                let command = Command::ReplaceProcessor {
                    slot,
                    key,
                    processor: Box::new(Some(processor)),
                };
                match self.commands.push(command) {
                    Ok(()) => self
                        .pending_events
                        .push(EngineEvent::PluginRestarted { slot }),
                    Err(rtrb::PushError::Full(Command::ReplaceProcessor {
                        mut processor, ..
                    })) => {
                        if let Some(processor) = processor.take()
                            && let Some(hosted) = self.instances.get_mut(&key)
                        {
                            hosted.instance.deactivate(processor);
                        }
                        self.restarting.remove(&key);
                        self.pending_events.push(EngineEvent::RestartFailed {
                            slot,
                            message: "the engine's command queue is full".into(),
                        });
                    }
                    Err(_) => {}
                }
            }
            Err(e) => {
                self.restarting.remove(&key);
                let message = format!("{e:#}");
                self.slot_errors.insert(slot, message.clone());
                self.pending_events
                    .push(EngineEvent::RestartFailed { slot, message });
            }
        }
    }

    fn finish_slot(&mut self, slot: &mut SlotRuntime) {
        let processor = slot.processor.take();
        if processor.is_none() && self.restarting.contains(&slot.key) {
            // The processor is away for a restart; free the instance when it returns.
            self.orphaned.insert(slot.key);
            return;
        }
        if let Some(mut hosted) = self.instances.remove(&slot.key) {
            if let Some(processor) = processor {
                hosted.instance.deactivate(processor);
            }
            if self.slots.get(&hosted.slot) == Some(&slot.key) {
                self.slots.remove(&hosted.slot);
            }
        }
    }

    fn build_track(
        &mut self,
        track: &song::Track,
        heard: &Audibility,
        report: &mut SyncReport,
    ) -> (Box<TrackRuntime>, TrackMirror) {
        let source = self.build_source(track.id, &track.source, report);
        let source_mirror = SourceMirror::built(&track.source, &source);
        let mut effects = Vec::with_capacity(MAX_EFFECTS);
        let mut mirrors = Vec::new();
        for slot in track.effects.iter().take(MAX_EFFECTS) {
            let runtime = self.build_slot(Some(track.id), slot, report);
            mirrors.push(SlotMirror::built(slot, runtime.key));
            effects.push(runtime);
        }
        check_effect_count(Some(track.id), &track.effects, report);
        let mix = Mix::new(track, heard);
        let runtime = TrackRuntime::new(
            track.id,
            Box::new(source),
            effects,
            mix,
            self.config.sample_rate,
            self.config.max_block,
        );
        let mirror = TrackMirror {
            id: track.id,
            source: source_mirror,
            effects: mirrors,
            mix,
            meter: runtime.meter.clone(),
            latency: 0,
            source_delay: 0,
        };
        (Box::new(runtime), mirror)
    }

    fn update_track(
        &mut self,
        mirror: &mut TrackMirror,
        track: &song::Track,
        heard: &Audibility,
        report: &mut SyncReport,
    ) {
        let source = SourceMirror::of(&track.source);
        if !mirror.source.same_source(&source) {
            if let Some(slot) = mirror.source.slot() {
                self.release_slots(&[slot]);
            }
            let runtime = self.build_source(track.id, &track.source, report);
            mirror.source = SourceMirror::built(&track.source, &runtime);
            self.send(Command::SetSource {
                track: track.id,
                source: Box::new(runtime),
            });
        } else if let (SourceMirror::Instrument(have), SourceMirror::Instrument(want)) =
            (&mut mirror.source, &source)
        {
            self.update_slot(have, want);
        }

        self.update_chain(
            Chain::Track(track.id),
            &mut mirror.effects,
            &track.effects,
            report,
        );

        let mix = Mix::new(track, heard);
        if mix != mirror.mix {
            mirror.mix = mix;
            self.send(Command::SetMix {
                track: track.id,
                mix,
            });
        }
    }

    /// Moves each effect the song now has in another chain (the same slot id and plugin) there
    /// as it is, to the end; [`update_chain`](Self::update_chain) then puts it in place. Only
    /// between chains that stay, `tracks` (the kept ones) and the master bus: a new track
    /// builds its effects, a removed one releases them. A full chain gets a new instance.
    fn transfer_effects(&mut self, tracks: &mut [TrackMirror], song: &Song) {
        let mut wanted: HashMap<SlotId, (Chain, &str)> = HashMap::new();
        for track in song.tracks.iter().take(MAX_TRACKS) {
            for slot in track.effects.iter().take(MAX_EFFECTS) {
                wanted.insert(slot.id, (Chain::Track(track.id), &slot.plugin_id));
            }
        }
        for slot in song.master.effects.iter().take(MAX_EFFECTS) {
            wanted.insert(slot.id, (Chain::Master, &slot.plugin_id));
        }
        let have = tracks
            .iter()
            .map(|t| (Chain::Track(t.id), &t.effects))
            .chain([(Chain::Master, &self.master.effects)]);
        let mut moves = Vec::new();
        for (from, effects) in have {
            for effect in effects {
                if let Some(&(to, plugin_id)) = wanted.get(&effect.id)
                    && to != from
                    && plugin_id == effect.plugin_id
                {
                    moves.push((effect.id, from, to));
                }
            }
        }
        for (slot, from, to) in moves {
            let master = &mut self.master;
            let room = chain_mirror(tracks, master, to).is_some_and(|e| e.len() < MAX_EFFECTS);
            let Some(source) = chain_mirror(tracks, master, from).filter(|_| room) else {
                continue;
            };
            let Some(index) = source.iter().position(|e| e.id == slot) else {
                continue;
            };
            let moved = source.remove(index);
            if let Some(target) = chain_mirror(tracks, master, to) {
                target.push(moved);
            }
            self.send(Command::TransferEffect { from, to, slot });
        }
    }

    /// Brings an effect chain from what `mirrors` says is there to `slots`: removes, moves and
    /// inserts effects and sends bypass changes.
    fn update_chain(
        &mut self,
        chain: Chain,
        mirrors: &mut Vec<SlotMirror>,
        slots: &[PluginSlot],
        report: &mut SyncReport,
    ) {
        let owner = match chain {
            Chain::Track(track) => Some(track),
            Chain::Master => None,
        };
        let wanted: Vec<SlotMirror> = slots.iter().take(MAX_EFFECTS).map(SlotMirror::of).collect();
        let mut index = 0;
        while index < mirrors.len() {
            let have = &mirrors[index];
            if wanted.iter().any(|w| w.same_plugin(have)) {
                index += 1;
            } else {
                let removed = mirrors.remove(index);
                self.send(Command::RemoveEffect {
                    chain,
                    slot: removed.id,
                });
                self.release_slots(&[(removed.id, removed.key)]);
            }
        }
        for (index, (want, slot)) in wanted.iter().zip(slots).enumerate() {
            match mirrors.iter().position(|m| m.id == want.id) {
                Some(at) if at == index => {}
                Some(at) => {
                    let moved = mirrors.remove(at);
                    mirrors.insert(index, moved);
                    self.send(Command::MoveEffect {
                        chain,
                        slot: want.id,
                        index,
                    });
                }
                None => {
                    let runtime = self.build_slot(owner, slot, report);
                    mirrors.insert(index, SlotMirror::built(slot, runtime.key));
                    self.send(Command::InsertEffect {
                        chain,
                        index,
                        slot: runtime,
                    });
                }
            }
            self.update_slot(&mut mirrors[index], want);
        }
        check_effect_count(owner, slots, report);
    }

    /// Sends the bypass and sidechain changes that bring `have` to `want`.
    fn update_slot(&mut self, have: &mut SlotMirror, want: &SlotMirror) {
        let (slot, bypass, sidechain) = (want.id, want.bypass, want.sidechain);
        if have.bypass != bypass {
            have.bypass = bypass;
            self.send(Command::SetBypass { slot, bypass });
        }
        if have.sidechain != sidechain {
            have.sidechain = sidechain;
            self.send(Command::SetSidechain { slot, sidechain });
        }
    }

    fn build_source(
        &mut self,
        track: TrackId,
        source: &Source,
        report: &mut SyncReport,
    ) -> SourceRuntime {
        match source {
            Source::None => SourceRuntime::None,
            Source::Instrument(slot) => {
                SourceRuntime::Instrument(*self.build_slot(Some(track), slot, report))
            }
            Source::TestSignal(signal) => {
                match SignalSource::new(signal, self.config.sample_rate, &mut self.signal_files) {
                    Ok(generator) => SourceRuntime::Signal {
                        source: generator,
                        gate: signal.gate,
                        open: false,
                    },
                    Err(e) => {
                        report.errors.push(SlotError {
                            track: Some(track),
                            slot: None,
                            message: format!("{e:#}"),
                        });
                        SourceRuntime::None
                    }
                }
            }
        }
    }

    fn build_slot(
        &mut self,
        track: Option<TrackId>,
        slot: &PluginSlot,
        report: &mut SyncReport,
    ) -> Box<SlotRuntime> {
        let key = self.next_key;
        self.next_key += 1;
        self.slot_errors.remove(&slot.id);
        let processor = match self.instantiate(slot) {
            Ok((mut instance, processor, state_problem)) => {
                let latency = instance.latency() as usize;
                if let Some(problem) = state_problem {
                    report.errors.push(SlotError {
                        track,
                        slot: Some(slot.id),
                        message: format!(
                            "{problem}; the plugin runs with its default settings and the \
                             saved state is kept"
                        ),
                    });
                    self.state_problems.insert(key, problem);
                }
                self.instances.insert(
                    key,
                    Hosted {
                        slot: slot.id,
                        instance,
                        retiring: false,
                        latency,
                    },
                );
                Some(processor)
            }
            Err(e) => {
                let message = format!("{e:#}");
                self.slot_errors.insert(slot.id, message.clone());
                report.errors.push(SlotError {
                    track,
                    slot: Some(slot.id),
                    message,
                });
                None
            }
        };
        self.slots.insert(slot.id, key);
        Box::new(SlotRuntime::new(
            key,
            slot.id,
            processor,
            slot.bypass,
            slot.sidechain,
        ))
    }

    /// Creates, restores and activates the plugin for `slot`. A saved state that is damaged
    /// or rejected is not fatal: the plugin starts with defaults and the reason is returned.
    fn instantiate(
        &mut self,
        slot: &PluginSlot,
    ) -> Result<(PluginInstance, AudioProcessor, Option<String>)> {
        let bundle = self.bundle_for(&slot.plugin_id, slot.bundle.as_deref())?;
        let mut instance = bundle.instantiate(&slot.plugin_id)?;
        let mut problem = None;
        if let Some(damage) = slot.state_problem() {
            problem = Some(damage.to_owned());
        } else if let Some(state) = &slot.state
            && let Err(e) = instance.load_state(state)
        {
            problem = Some(format!("{e:#}"));
            // A half-applied state is not the defaults: start over.
            instance = bundle.instantiate(&slot.plugin_id)?;
        }
        let processor = instance.activate(self.config.sample_rate, self.config.max_block as u32)?;
        Ok((instance, processor, problem))
    }

    fn bundle_for(&mut self, plugin_id: &str, hint: Option<&Path>) -> Result<Bundle> {
        if let Some(bundle) = self.bundles.get(plugin_id) {
            return Ok(bundle.clone());
        }
        let bundle = discovery::locate(plugin_id, hint, &self.search_paths)?;
        for descriptor in bundle.descriptors() {
            self.bundles
                .entry(descriptor.id.clone())
                .or_insert_with(|| bundle.clone());
        }
        Ok(bundle)
    }
}

/// Sends what brings a slot's sidechain alignment from what `slot` says it is to `wanted`.
fn align_slot(slot: &mut SlotMirror, wanted: Alignment, send: &mut impl FnMut(Command)) {
    let (key, have) = (slot.key, &mut slot.alignment);
    if have.key_delay != wanted.key_delay {
        send(Command::SetKeyDelay {
            key,
            frames: wanted.key_delay,
        });
    }
    if have.input_delay != wanted.input_delay {
        let hold = hold(wanted.input_delay);
        send(Command::SetInputDelay { key, hold });
    }
    *have = wanted;
}

/// A delay of `frames`, unless that is none.
fn hold(frames: usize) -> Option<Box<Hold>> {
    (frames > 0).then(|| Box::new(Hold::new(frames)))
}

/// The effects the audio thread has in `chain`, if it is a track among `tracks` or the master.
fn chain_mirror<'a>(
    tracks: &'a mut [TrackMirror],
    master: &'a mut MasterMirror,
    chain: Chain,
) -> Option<&'a mut Vec<SlotMirror>> {
    match chain {
        Chain::Track(id) => tracks
            .iter_mut()
            .find(|t| t.id == id)
            .map(|t| &mut t.effects),
        Chain::Master => Some(&mut master.effects),
    }
}

fn check_effect_count(track: Option<TrackId>, effects: &[PluginSlot], report: &mut SyncReport) {
    if effects.len() > MAX_EFFECTS {
        let chain = if track.is_some() {
            "a track"
        } else {
            "the master bus"
        };
        report.errors.push(SlotError {
            track,
            slot: Some(effects[MAX_EFFECTS].id),
            message: format!("only the first {MAX_EFFECTS} effects of {chain} are used"),
        });
    }
}

/// Appends everything queued in `ring` to `out`; returns how many items that was.
fn drain<T: Copy>(ring: &mut rtrb::Consumer<T>, out: &mut Vec<T>) -> usize {
    let available = ring.slots();
    if let Ok(chunk) = ring.read_chunk(available) {
        let (a, b) = chunk.as_slices();
        out.extend_from_slice(a);
        out.extend_from_slice(b);
        chunk.commit_all();
    }
    available
}

/// Whether two songs hold the same events in ticks (arrangement, loop and patterns),
/// whatever their tempo.
fn same_events(a: &Song, b: &Song) -> bool {
    a.arrangement == b.arrangement
        && a.loop_region == b.loop_region
        && a.tracks.len() == b.tracks.len()
        && a.tracks
            .iter()
            .zip(&b.tracks)
            .all(|(x, y)| x.id == y.id && x.patterns == y.patterns)
}

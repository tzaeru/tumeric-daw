use crate::limits::*;
use crate::plugin_state::{AnyState, StateDamage, StoredState};
use crate::{
    AuxSend, DEFAULT_TICKS_PER_BEAT, EarlierSource, ExportedFormat, FORMAT_VERSION, LastExport,
    PatternId, Sidechain, SlotId, SongError, Tick, Timing, TrackId,
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// A whole song: tempo, tracks with their patterns, and an arrangement of clips.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Song {
    pub format_version: u32,
    pub name: String,
    /// The tempo from the start up to the first of `tempo_changes`.
    pub bpm: f64,
    #[serde(default = "default_beats_per_bar")]
    pub beats_per_bar: u32,
    #[serde(default = "default_ticks_per_beat")]
    pub ticks_per_beat: u32,
    /// Tempo steps, sorted by tick, at most one per tick and none at tick 0.
    #[serde(default)]
    pub tempo_changes: Vec<TempoChange>,
    #[serde(default)]
    pub tracks: Vec<Track>,
    /// The bus every track is summed into. Left out of the file while it is unused.
    #[serde(default, skip_serializing_if = "Master::is_unused")]
    pub master: Master,
    /// Clips in any order; clips may overlap, also on the same track.
    #[serde(default)]
    pub arrangement: Vec<Clip>,
    /// When set, live playback wraps from `end` back to `start`. A plain render ignores it; a
    /// loop export renders it.
    #[serde(default)]
    pub loop_region: Option<LoopRegion>,
    /// Where and how the song was last exported. Left out of the file until it is exported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_export: Option<LastExport>,
}

/// One instrument (or test signal) with its effect chain, mixer settings and patterns.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Track {
    pub id: TrackId,
    pub name: String,
    pub source: Source,
    /// Processed in order, after the source.
    #[serde(default)]
    pub effects: Vec<PluginSlot>,
    /// Fader gain in dB; 0.0 is unity.
    #[serde(default)]
    pub volume_db: f32,
    /// Balance from -1.0 (left) to 1.0 (right). The centre leaves both channels at unity;
    /// panning attenuates the opposite channel linearly.
    #[serde(default)]
    pub pan: f32,
    #[serde(default)]
    pub mute: bool,
    /// When any track is soloed, only soloed tracks are heard. Mute still wins.
    #[serde(default)]
    pub solo: bool,
    /// The layer of a layered export the track plays in (see [`Track::layer_name`]): a
    /// lowercase word of `a-z`, `0-9` and `_`. `None` is [`MAIN_LAYER`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer: Option<String>,
    /// The track whose effects its sound goes through next, after its fader. `None` is the
    /// master bus.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<TrackId>,
    /// Further copies of its sound for other tracks, at most one each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sends: Vec<AuxSend>,
    /// Other tracks whose instruments also play this track's notes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plays: Vec<TrackId>,
    /// The sources the track had before, at most one of a kind, so that changing back brings
    /// the settings back (see [`Song::change_source`]). Left out of the file while empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub earlier: Vec<EarlierSource>,
    #[serde(default)]
    pub patterns: Vec<Pattern>,
}

/// The layer of tracks that name none.
pub const MAIN_LAYER: &str = "main";

/// The master bus: the sum of the tracks runs through its effect chain, then its fader.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Master {
    /// Processed in order on the sum of the tracks. Their slot ids are unique across the song,
    /// tracks included.
    #[serde(default)]
    pub effects: Vec<PluginSlot>,
    /// Fader gain in dB after the effects; 0.0 is unity.
    #[serde(default)]
    pub volume_db: f32,
}

/// What generates a track's sound.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Source {
    /// Silence: useful for a track that only processes a test signal elsewhere, or a stub.
    None,
    Instrument(PluginSlot),
    /// A generated signal, for testing effects without an instrument.
    TestSignal(TestSignal),
}

/// A CLAP plugin in a track: its instrument or one effect in its chain.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "SlotFile", into = "SlotFile")]
pub struct PluginSlot {
    pub id: SlotId,
    /// The CLAP plugin id, e.g. `"tumeric.test.sine"`.
    pub plugin_id: String,
    /// Where the bundle was last found. A hint only: the host searches the CLAP paths when
    /// the file is missing or does not contain `plugin_id`.
    #[serde(default)]
    pub bundle: Option<PathBuf>,
    /// A bypassed effect passes its input through; a bypassed instrument is silent.
    #[serde(default)]
    pub bypass: bool,
    /// A user-visible name for this slot, e.g. "Pedal" or "Reverb “Cathedral”". `None` shows
    /// the plugin's own name. At most [`MAX_LABEL_CHARS`](crate::limits::MAX_LABEL_CHARS) characters.
    pub label: Option<String>,
    /// The plugin's own saved state (CLAP state extension). Song files store it as base64
    /// with its length and CRC-32.
    pub state: Option<Vec<u8>>,
    /// Set when the state read from a file was damaged; see
    /// [`state_problem`](Self::state_problem).
    pub state_damage: Option<StateDamage>,
    /// The track this plugin listens to on its sidechain input, before or after that track's
    /// fader. `None`: the sidechain input is silent. Never the slot's own track, and never a
    /// loop of tracks listening to each other (see [`Song::can_listen`]).
    pub sidechain: Option<Sidechain>,
}

/// [`PluginSlot`] as written in song files.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SlotFile {
    id: SlotId,
    plugin_id: String,
    #[serde(default)]
    bundle: Option<PathBuf>,
    #[serde(default)]
    bypass: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sidechain: Option<Sidechain>,
    #[serde(
        default,
        deserialize_with = "any_state",
        skip_serializing_if = "Option::is_none"
    )]
    state: Option<StoredForm>,
}

/// A state as read (either version) or as written (version 2).
enum StoredForm {
    Read(AnyState),
    Write(StoredState),
}

fn any_state<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<StoredForm>, D::Error> {
    Ok(Option::<AnyState>::deserialize(d)?.map(StoredForm::Read))
}

impl Serialize for StoredForm {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            StoredForm::Write(stored) => stored.serialize(serializer),
            StoredForm::Read(_) => unreachable!("read forms are converted on load"),
        }
    }
}

impl From<SlotFile> for PluginSlot {
    fn from(file: SlotFile) -> Self {
        let (state, state_damage) = match file.state {
            Some(StoredForm::Read(any)) => any.read(),
            Some(StoredForm::Write(stored)) => AnyState::Checked(stored).read(),
            None => (None, None),
        };
        PluginSlot {
            id: file.id,
            plugin_id: file.plugin_id,
            bundle: file.bundle,
            bypass: file.bypass,
            label: file.label,
            state,
            state_damage,
            sidechain: file.sidechain,
        }
    }
}

impl From<PluginSlot> for SlotFile {
    fn from(slot: PluginSlot) -> Self {
        let state = match (&slot.state_damage, &slot.state) {
            // Still the damaged state as read: write it back exactly as it was.
            (Some(damage), state) if damage.decoded == *state => {
                Some(StoredForm::Write(damage.stored.clone()))
            }
            (_, Some(bytes)) => Some(StoredForm::Write(StoredState::of(bytes))),
            (_, None) => None,
        };
        SlotFile {
            id: slot.id,
            plugin_id: slot.plugin_id,
            bundle: slot.bundle,
            bypass: slot.bypass,
            label: slot.label,
            sidechain: slot.sidechain,
            state,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TestSignal {
    pub kind: SignalKind,
    /// Peak amplitude, 1.0 being full scale.
    #[serde(default = "default_amplitude")]
    pub amplitude: f32,
    #[serde(default)]
    pub gate: SignalGate,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum SignalKind {
    Sine {
        hz: f32,
    },
    /// Exponential sweep from `start_hz` to `end_hz` over `seconds`, then again from the start.
    Sweep {
        start_hz: f32,
        end_hz: f32,
        seconds: f32,
    },
    /// White noise from a fixed-seed generator, so renders are reproducible.
    Noise,
    /// Single-sample impulses `hz` times per second.
    Impulses {
        hz: f32,
    },
    /// An audio file (WAV, FLAC, MP3, Ogg Vorbis or AIFF) played in a loop. Relative paths resolve
    /// against the song file's folder.
    Wav {
        path: PathBuf,
    },
}

/// When a test signal sounds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SignalGate {
    /// Whenever the engine runs, also while the transport is stopped.
    #[default]
    Always,
    /// Only while the transport is playing.
    Playing,
    /// Only while at least one note (sequenced or live) is held on the track.
    Notes,
}

/// A repeatable block of notes and automation belonging to one track.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pattern {
    pub id: PatternId,
    pub name: String,
    /// Length in ticks; a clip repeats the pattern every `length` ticks.
    pub length: Tick,
    #[serde(default)]
    pub notes: Vec<Note>,
    #[serde(default)]
    pub automation: Vec<AutomationLane>,
    /// Lanes that shape the pattern's notes as they play: at most one per [`NoteTarget`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub note_lanes: Vec<NoteLane>,
    /// The scale or chord the piano roll highlights while this pattern is edited. A guide for
    /// the editor only: it changes nothing that plays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight: Option<Highlight>,
}

/// A scale or chord on a root, named as in Music Maker's insert menu.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Highlight {
    /// The root's pitch class, 0 (C) to 11 (B).
    pub root: u8,
    pub kind: HighlightKind,
    /// The scale's or chord's name, such as "Dorian" or "Minor add9".
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HighlightKind {
    Scale,
    Chord,
}

/// A note within a pattern. Notes are cut at the end of the pattern.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Note {
    pub start: Tick,
    pub length: Tick,
    /// MIDI key, 60 being middle C and 69 the A at 440 Hz.
    pub key: u8,
    /// 0.0 to 1.0.
    #[serde(default = "default_velocity")]
    pub velocity: f32,
}

/// `"C4"` for MIDI key 60 (middle C), `"A4"` for 69.
pub fn note_name(key: u8) -> String {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    format!("{}{}", NAMES[key as usize % 12], key as i32 / 12 - 1)
}

/// Values over a pattern for one target.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lane<T> {
    pub target: T,
    /// Sorted by tick. Before the first point the lane holds the first value; after the last,
    /// the last value.
    pub points: Vec<AutomationPoint>,
}

/// Values over time for one plugin parameter.
pub type AutomationLane = Lane<ParamTarget>;

/// Values over time that shape the pattern's notes: see [`NoteTarget`].
pub type NoteLane = Lane<NoteTarget>;

/// What a [`NoteLane`] changes. The lane is read at each note's drawn start (interpolated
/// like any lane), and the note plays changed; the pattern keeps it as drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NoteTarget {
    /// A scale for the note's velocity, 0.0 to 2.0 (1.0 leaves it as drawn); the result is
    /// clamped to 0.0..=1.0.
    Velocity,
    /// Milliseconds the note's start and end both move by, -100.0 to 100.0.
    Timing,
}

impl NoteTarget {
    pub const ALL: [NoteTarget; 2] = [NoteTarget::Velocity, NoteTarget::Timing];

    /// The values a lane may hold.
    pub fn range(self) -> std::ops::RangeInclusive<f64> {
        match self {
            NoteTarget::Velocity => NOTE_VELOCITY_SCALE,
            NoteTarget::Timing => NOTE_TIMING_MS,
        }
    }

    /// The value that leaves notes as drawn.
    pub fn neutral(self) -> f64 {
        match self {
            NoteTarget::Velocity => 1.0,
            NoteTarget::Timing => 0.0,
        }
    }

    /// The lane's name as Music Maker shows it.
    pub fn name(self) -> &'static str {
        match self {
            NoteTarget::Velocity => "Velocity scale",
            NoteTarget::Timing => "Note timing",
        }
    }
}

/// A parameter of a plugin slot, by CLAP parameter id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParamTarget {
    pub slot: SlotId,
    pub param_id: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AutomationPoint {
    pub tick: Tick,
    /// The CLAP "plain" value, within the parameter's reported range.
    pub value: f64,
    /// Shape of the segment that leaves this point.
    #[serde(default)]
    pub curve: Curve,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Curve {
    /// Hold this value until the next point.
    #[default]
    Step,
    /// Ramp linearly to the next point's value.
    Linear,
}

/// A pattern placed in the arrangement, repeated `repeats` times back to back.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Clip {
    pub track: TrackId,
    pub pattern: PatternId,
    pub start: Tick,
    #[serde(default = "default_repeats")]
    pub repeats: u32,
}

/// From `tick` on, the song plays at `bpm`, until the next change.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TempoChange {
    pub tick: Tick,
    pub bpm: f64,
}

/// Half-open tick range `start..end`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoopRegion {
    pub start: Tick,
    pub end: Tick,
}

fn default_beats_per_bar() -> u32 {
    4
}
fn default_ticks_per_beat() -> u32 {
    DEFAULT_TICKS_PER_BEAT
}
fn default_amplitude() -> f32 {
    0.5
}
fn default_velocity() -> f32 {
    0.8
}
fn default_repeats() -> u32 {
    1
}

impl Song {
    /// An empty song at 120 bpm in 4/4.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            format_version: FORMAT_VERSION,
            name: name.into(),
            bpm: 120.0,
            beats_per_bar: 4,
            ticks_per_beat: DEFAULT_TICKS_PER_BEAT,
            tempo_changes: Vec::new(),
            tracks: Vec::new(),
            master: Master::default(),
            arrangement: Vec::new(),
            loop_region: None,
            last_export: None,
        }
    }

    /// The song's tempo map, for converting between ticks, seconds and samples.
    pub fn timing(&self) -> Timing {
        Timing::new(
            self.bpm,
            self.ticks_per_beat,
            self.beats_per_bar,
            &self.tempo_changes,
        )
    }

    /// The tick where the last clip ends; 0 for an empty arrangement.
    pub fn length(&self) -> Tick {
        self.arrangement
            .iter()
            .filter_map(|clip| Some(clip.start.saturating_add(self.clip_length(clip)?)))
            .max()
            .unwrap_or(0)
    }

    /// Length of `clip` including repeats, or `None` if its pattern does not exist.
    pub fn clip_length(&self, clip: &Clip) -> Option<Tick> {
        let pattern = self.clip_pattern(clip)?;
        Some(pattern.length.saturating_mul(clip.repeats as Tick))
    }

    /// The pattern `clip` plays, if it exists.
    pub fn clip_pattern(&self, clip: &Clip) -> Option<&Pattern> {
        self.track(clip.track)?.pattern(clip.pattern)
    }

    pub fn track(&self, id: TrackId) -> Option<&Track> {
        self.tracks.iter().find(|t| t.id == id)
    }

    pub fn track_mut(&mut self, id: TrackId) -> Option<&mut Track> {
        self.tracks.iter_mut().find(|t| t.id == id)
    }

    pub fn track_index(&self, id: TrackId) -> Option<usize> {
        self.tracks.iter().position(|t| t.id == id)
    }

    /// The track slot with `id` and the track it belongs to. `slot` and `slot_mut` find track
    /// slots only; [`plugin_slot`](Self::plugin_slot) and
    /// [`plugin_slot_mut`](Self::plugin_slot_mut) find master slots too, and
    /// [`master_slot`](Self::master_slot) only those.
    pub fn slot(&self, id: SlotId) -> Option<(&Track, &PluginSlot)> {
        self.tracks
            .iter()
            .find_map(|track| Some((track, track.slots().find(|s| s.id == id)?)))
    }

    /// The master effect with `id`.
    pub fn master_slot(&self, id: SlotId) -> Option<&PluginSlot> {
        self.master.effects.iter().find(|s| s.id == id)
    }

    /// The slot with `id`, in a track or in the master chain.
    pub fn plugin_slot(&self, id: SlotId) -> Option<&PluginSlot> {
        self.all_slots().find(|s| s.id == id)
    }

    /// The track slot with `id`.
    pub fn slot_mut(&mut self, id: SlotId) -> Option<&mut PluginSlot> {
        self.tracks
            .iter_mut()
            .find_map(|track| track.slots_mut().find(|s| s.id == id))
    }

    /// The slot with `id`, in a track or in the master chain.
    pub fn plugin_slot_mut(&mut self, id: SlotId) -> Option<&mut PluginSlot> {
        self.all_slots_mut().find(|s| s.id == id)
    }

    /// Every plugin slot: each track's, in order, then the master chain's.
    pub fn all_slots(&self) -> impl Iterator<Item = &PluginSlot> {
        self.tracks
            .iter()
            .flat_map(|t| t.slots())
            .chain(&self.master.effects)
    }

    pub fn all_slots_mut(&mut self) -> impl Iterator<Item = &mut PluginSlot> {
        self.tracks
            .iter_mut()
            .flat_map(|t| t.slots_mut())
            .chain(&mut self.master.effects)
    }

    /// An unused track id.
    pub fn new_track_id(&self) -> TrackId {
        TrackId(self.tracks.iter().map(|t| t.id.0 + 1).max().unwrap_or(1))
    }

    /// An unused slot id, unique across all tracks (earlier sources too) and the master chain.
    pub fn new_slot_id(&self) -> SlotId {
        let max = self.stored_slots().map(|s| s.id.0 + 1).max();
        SlotId(max.unwrap_or(1))
    }

    /// Checks references and ranges that serde cannot: unique ids, clips pointing at real
    /// patterns, and every number within the limits in [`crate::limits`].
    pub fn validate(&self) -> Result<(), SongError> {
        if self.format_version > FORMAT_VERSION {
            return Err(SongError::UnsupportedVersion(self.format_version));
        }
        self.check().map_err(SongError::Invalid)
    }

    fn check(&self) -> Result<(), String> {
        in_range("bpm", self.bpm, BPM)?;
        in_range("ticks_per_beat", self.ticks_per_beat, TICKS_PER_BEAT)?;
        in_range("beats_per_bar", self.beats_per_bar, BEATS_PER_BAR)?;
        check_tempo_changes(&self.tempo_changes)?;
        let mut track_ids = HashSet::new();
        let mut slot_ids = HashSet::new();
        for track in &self.tracks {
            if !track_ids.insert(track.id) {
                return Err(format!("duplicate track id {}", track.id));
            }
            let at = |what: &str| format!("track {:?}: {what}", track.name);
            in_range(&at("volume_db"), track.volume_db, VOLUME_DB)?;
            in_range(&at("pan"), track.pan, PAN)?;
            if let Some(layer) = &track.layer {
                check_layer(layer).map_err(|e| at(&e))?;
            }
            for send in &track.sends {
                in_range(&at("send level_db"), send.level_db, VOLUME_DB)?;
            }
            let earlier = track.earlier.iter().map(|e| &e.source);
            for slot in track
                .slots()
                .chain(earlier.clone().filter_map(Source::slot))
            {
                if !slot_ids.insert(slot.id) {
                    return Err(format!("duplicate slot id {}", slot.id));
                }
                if let Some(label) = &slot.label {
                    check_label(label).map_err(|e| at(&format!("slot {}: {e}", slot.id)))?;
                }
            }
            for source in earlier.chain([&track.source]) {
                if let Source::TestSignal(signal) = source {
                    check_signal(signal).map_err(|e| at(&e))?;
                }
            }
            for lane in track.earlier.iter().flat_map(|e| &e.automation) {
                check_points(&lane.lane.points).map_err(|e| at(&e))?;
            }
            let mut pattern_ids = HashSet::new();
            for pattern in &track.patterns {
                if !pattern_ids.insert(pattern.id) {
                    return Err(format!(
                        "duplicate pattern id {} in track {}",
                        pattern.id, track.id
                    ));
                }
                check_pattern(pattern).map_err(|e| format!("pattern {:?}: {e}", pattern.name))?;
            }
        }
        in_range("master volume_db", self.master.volume_db, VOLUME_DB)?;
        for slot in &self.master.effects {
            if !slot_ids.insert(slot.id) {
                return Err(format!("duplicate slot id {}", slot.id));
            }
            if let Some(label) = &slot.label {
                check_label(label).map_err(|e| format!("master slot {}: {e}", slot.id))?;
            }
        }
        self.check_sidechains()?;
        self.check_cables()?;
        for clip in &self.arrangement {
            let Some(length) = self.clip_length(clip) else {
                return Err(format!(
                    "clip at tick {} refers to missing track {} / pattern {}",
                    clip.start, clip.track, clip.pattern
                ));
            };
            in_range("clip repeats", clip.repeats, REPEATS)?;
            in_range("clip end", clip.start.saturating_add(length), TICKS)?;
        }
        if let Some(region) = self.loop_region {
            in_range("loop end", region.end, TICKS)?;
            if region.end <= region.start {
                return Err("loop region must end after it starts".into());
            }
        }
        if let Some(export) = &self.last_export {
            check_last_export(export)?;
        }
        Ok(())
    }

    /// Parses and validates a song from RON text.
    pub fn from_ron(text: &str) -> Result<Self, SongError> {
        // Check the version first: a newer file may have fields this version rejects.
        #[derive(Deserialize)]
        struct Version {
            format_version: u32,
        }
        if let Ok(Version { format_version }) = ron::from_str::<Version>(text)
            && format_version > FORMAT_VERSION
        {
            return Err(SongError::UnsupportedVersion(format_version));
        }
        let mut song: Song = ron::from_str(text)?;
        song.validate()?;
        // Older versions read losslessly; the song is saved in the current format.
        song.format_version = FORMAT_VERSION;
        Ok(song)
    }

    pub fn to_ron(&self) -> Result<String, SongError> {
        let config = ron::ser::PrettyConfig::new().struct_names(false);
        Ok(ron::ser::to_string_pretty(self, config)?)
    }

    pub fn load(path: impl AsRef<Path>) -> Result<Self, SongError> {
        Self::from_ron(&std::fs::read_to_string(path)?)
    }

    /// Validates the song, then writes it through a temporary file in the same folder,
    /// synced to disk and renamed over `path`: a crash or full disk never leaves a
    /// half-written song, and a song that would not load again is not written at all.
    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), SongError> {
        self.validate()?;
        let path = path.as_ref();
        let text = self.to_ron()?;
        let name = path.file_name().ok_or_else(|| {
            SongError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("{} is not a file path", path.display()),
            ))
        })?;
        let dir = match path.parent() {
            Some(dir) if !dir.as_os_str().is_empty() => dir,
            _ => Path::new("."),
        };
        let temp = dir.join(format!(
            ".{}.{}.tmp",
            name.to_string_lossy(),
            std::process::id()
        ));
        let write = || -> std::io::Result<()> {
            let mut file = std::fs::File::create(&temp)?;
            std::io::Write::write_all(&mut file, text.as_bytes())?;
            file.sync_all()?;
            drop(file);
            std::fs::rename(&temp, path)?;
            // Make the rename itself durable; not every platform can sync a folder.
            if let Ok(folder) = std::fs::File::open(dir) {
                let _ = folder.sync_all();
            }
            Ok(())
        };
        write().map_err(|e| {
            let _ = std::fs::remove_file(&temp);
            SongError::Io(e)
        })
    }
}

impl Track {
    /// A track with unity volume, centred, and no patterns.
    pub fn new(id: TrackId, name: impl Into<String>, source: Source) -> Self {
        Self {
            id,
            name: name.into(),
            source,
            effects: Vec::new(),
            volume_db: 0.0,
            pan: 0.0,
            mute: false,
            solo: false,
            layer: None,
            output: None,
            sends: Vec::new(),
            plays: Vec::new(),
            earlier: Vec::new(),
            patterns: Vec::new(),
        }
    }

    /// The layer the track plays in: its own, or [`MAIN_LAYER`].
    pub fn layer_name(&self) -> &str {
        self.layer.as_deref().unwrap_or(MAIN_LAYER)
    }

    pub fn instrument(&self) -> Option<&PluginSlot> {
        self.source.slot()
    }

    /// The instrument slot (if any) followed by the effect slots, in processing order.
    pub fn slots(&self) -> impl Iterator<Item = &PluginSlot> {
        self.instrument().into_iter().chain(&self.effects)
    }

    pub fn slots_mut(&mut self) -> impl Iterator<Item = &mut PluginSlot> {
        let instrument = self.source.slot_mut();
        instrument.into_iter().chain(&mut self.effects)
    }

    pub fn pattern(&self, id: PatternId) -> Option<&Pattern> {
        self.patterns.iter().find(|p| p.id == id)
    }

    pub fn pattern_mut(&mut self, id: PatternId) -> Option<&mut Pattern> {
        self.patterns.iter_mut().find(|p| p.id == id)
    }

    pub fn new_pattern_id(&self) -> PatternId {
        PatternId(self.patterns.iter().map(|p| p.id.0 + 1).max().unwrap_or(1))
    }

    /// Linear gain of the fader.
    pub fn volume_gain(&self) -> f32 {
        10f32.powf(self.volume_db / 20.0)
    }
}

impl PluginSlot {
    pub fn new(id: SlotId, plugin_id: impl Into<String>) -> Self {
        Self {
            id,
            plugin_id: plugin_id.into(),
            bundle: None,
            bypass: false,
            label: None,
            state: None,
            state_damage: None,
            sidechain: None,
        }
    }

    /// Why the saved state cannot be trusted, if it was damaged in the file it came from (not
    /// valid base64, wrong length or checksum) and has not been replaced since. Such a state
    /// must not be given to the plugin; saving keeps it as it was.
    pub fn state_problem(&self) -> Option<&str> {
        self.state_damage
            .as_ref()
            .filter(|damage| damage.decoded == self.state)
            .map(|damage| damage.problem.as_str())
    }
}

impl Pattern {
    pub fn new(id: PatternId, name: impl Into<String>, length: Tick) -> Self {
        Self {
            id,
            name: name.into(),
            length,
            notes: Vec::new(),
            automation: Vec::new(),
            note_lanes: Vec::new(),
            highlight: None,
        }
    }

    /// The automation lane for `target`, created empty if missing.
    pub fn lane_mut(&mut self, target: ParamTarget) -> &mut AutomationLane {
        lane_for(&mut self.automation, target)
    }

    /// The note lane for `target`, if the pattern has one.
    pub fn note_lane(&self, target: NoteTarget) -> Option<&NoteLane> {
        self.note_lanes.iter().find(|l| l.target == target)
    }

    /// The note lane for `target`, created empty if missing.
    pub fn note_lane_mut(&mut self, target: NoteTarget) -> &mut NoteLane {
        lane_for(&mut self.note_lanes, target)
    }
}

/// The lane in `lanes` for `target`, added empty if missing.
fn lane_for<T: PartialEq>(lanes: &mut Vec<Lane<T>>, target: T) -> &mut Lane<T> {
    let index = match lanes.iter().position(|l| l.target == target) {
        Some(index) => index,
        None => {
            lanes.push(Lane {
                target,
                points: Vec::new(),
            });
            lanes.len() - 1
        }
    };
    &mut lanes[index]
}

impl Master {
    /// Whether the master bus does nothing: no effects, unity gain. Such a master is left out
    /// of song files.
    pub fn is_unused(&self) -> bool {
        self.effects.is_empty() && self.volume_db == 0.0
    }

    /// Linear gain of the fader.
    pub fn volume_gain(&self) -> f32 {
        10f32.powf(self.volume_db / 20.0)
    }
}

impl<T> Lane<T> {
    /// The lane's value at `tick` (pattern-relative), or `None` for an empty lane.
    pub fn value_at(&self, tick: f64) -> Option<f64> {
        let first = self.points.first()?;
        if tick <= first.tick as f64 {
            return Some(first.value);
        }
        let index = self.points.partition_point(|p| p.tick as f64 <= tick) - 1;
        let point = self.points[index];
        match (point.curve, self.points.get(index + 1)) {
            (Curve::Linear, Some(next)) => {
                let span = (next.tick - point.tick) as f64;
                let t = (tick - point.tick as f64) / span;
                Some(point.value + (next.value - point.value) * t)
            }
            _ => Some(point.value),
        }
    }

    /// Inserts a point, keeping the points sorted and replacing any point on the same tick.
    pub fn insert(&mut self, point: AutomationPoint) {
        match self.points.binary_search_by_key(&point.tick, |p| p.tick) {
            Ok(index) => self.points[index] = point,
            Err(index) => self.points.insert(index, point),
        }
    }
}

/// `Err` naming `what` unless `value` lies in `range` (NaN never does).
fn in_range<T: PartialOrd + std::fmt::Display + Copy>(
    what: &str,
    value: T,
    range: std::ops::RangeInclusive<T>,
) -> Result<(), String> {
    if range.contains(&value) {
        Ok(())
    } else {
        Err(format!(
            "{what} must be within {}..={}, got {value}",
            range.start(),
            range.end()
        ))
    }
}

fn check_last_export(export: &LastExport) -> Result<(), String> {
    in_range("export sample_rate", export.sample_rate, EXPORT_SAMPLE_RATE)?;
    match export.format {
        ExportedFormat::Vorbis { quality } => in_range("export quality", quality, VORBIS_QUALITY),
        ExportedFormat::Mp3 { vbr } => in_range("export vbr", vbr, MP3_VBR),
        ExportedFormat::WavPcm16 | ExportedFormat::WavFloat32 => Ok(()),
    }
}

/// A layer names a file (`<song>-<layer>.ogg`), so it is a plain lowercase word.
pub fn check_layer(layer: &str) -> Result<(), String> {
    let word = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_';
    if layer.is_empty() || layer.len() > MAX_LAYER_CHARS || !layer.chars().all(word) {
        return Err(format!(
            "layer {layer:?} must be 1 to {MAX_LAYER_CHARS} of a-z, 0-9 and _"
        ));
    }
    Ok(())
}

fn check_label(label: &str) -> Result<(), String> {
    let chars = label.chars().count();
    if chars > MAX_LABEL_CHARS {
        return Err(format!(
            "label must be at most {MAX_LABEL_CHARS} characters, got {chars}"
        ));
    }
    if label.chars().any(char::is_control) {
        return Err("label must not contain control characters".into());
    }
    Ok(())
}

fn check_tempo_changes(changes: &[TempoChange]) -> Result<(), String> {
    if changes.len() > MAX_TEMPO_CHANGES {
        return Err(format!(
            "at most {MAX_TEMPO_CHANGES} tempo changes, got {}",
            changes.len()
        ));
    }
    let mut previous = 0;
    for change in changes {
        in_range("tempo change tick", change.tick, 1..=MAX_TICK)?;
        in_range("tempo change bpm", change.bpm, BPM)?;
        if change.tick <= previous {
            return Err("tempo changes must be sorted by tick, one per tick".into());
        }
        previous = change.tick;
    }
    Ok(())
}

fn check_pattern(pattern: &Pattern) -> Result<(), String> {
    in_range("length", pattern.length, 1..=MAX_TICK)?;
    if let Some(highlight) = &pattern.highlight {
        in_range("highlight root", highlight.root, 0..=11)?;
        if highlight.name.chars().count() > MAX_LABEL_CHARS {
            return Err("highlight name is too long".into());
        }
    }
    for note in &pattern.notes {
        in_range("note key", note.key, 0..=127)?;
        in_range("note start", note.start, TICKS)?;
        in_range("note length", note.length, TICKS)?;
        in_range("note velocity", note.velocity, VELOCITY)?;
    }
    for lane in &pattern.automation {
        check_points(&lane.points)?;
    }
    let mut note_targets = HashSet::new();
    for lane in &pattern.note_lanes {
        if !note_targets.insert(lane.target) {
            return Err(format!("more than one {} lane", lane.target.name()));
        }
        check_points(&lane.points)?;
        for point in &lane.points {
            in_range(lane.target.name(), point.value, lane.target.range())?;
        }
    }
    Ok(())
}

fn check_points(points: &[AutomationPoint]) -> Result<(), String> {
    if !points.is_sorted_by_key(|p| p.tick) {
        return Err("automation points are not sorted".into());
    }
    for point in points {
        in_range("automation tick", point.tick, TICKS)?;
        if !point.value.is_finite() {
            return Err(format!("automation value {} is not finite", point.value));
        }
    }
    Ok(())
}

fn check_signal(signal: &TestSignal) -> Result<(), String> {
    in_range("signal amplitude", signal.amplitude, AMPLITUDE)?;
    match &signal.kind {
        SignalKind::Sine { hz } => in_range("sine frequency", *hz, 0.0..=MAX_SIGNAL_HZ),
        SignalKind::Sweep {
            start_hz,
            end_hz,
            seconds,
        } => {
            in_range("sweep start", *start_hz, SIGNAL_HZ)?;
            in_range("sweep end", *end_hz, SIGNAL_HZ)?;
            in_range("sweep duration", *seconds, SWEEP_SECONDS)
        }
        SignalKind::Impulses { hz } => in_range("impulse rate", *hz, SIGNAL_HZ),
        SignalKind::Noise | SignalKind::Wav { .. } => Ok(()),
    }
}

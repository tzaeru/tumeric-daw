//! What mm-try plays: one track (an instrument, or Tumeric FM into an effect) driven by a
//! mode, a tempo and a note. [`Rig::apply`] turns settings into engine commands.

use anyhow::Result;
use engine::{EngineHandle, SyncReport};
use song::{
    Clip, LoopRegion, Note, Pattern, PatternId, PluginSlot, SignalGate, SignalKind, SlotId, Song,
    Source, TestSignal, Track, TrackId,
};
use std::path::PathBuf;

pub const TRACK: TrackId = TrackId(1);
pub const INSTRUMENT: SlotId = SlotId(1);
pub const EFFECT: SlotId = SlotId(2);
const PATTERN: PatternId = PatternId(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Off,
    /// One live note held until the mode or the key changes.
    Continuous,
    /// A one-bar loop with a 16th-length note at the start of each beat.
    Sixteenths,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub mode: Mode,
    pub bpm: f64,
    pub key: u8,
    pub velocity: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: Mode::Off,
            bpm: 120.0,
            key: 60,
            velocity: 0.8,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Plugin {
    pub id: String,
    pub bundle: PathBuf,
}

/// The track's source (a sine gated by notes when `instrument` is `None`) and its effect.
#[derive(Clone, Debug)]
pub struct Setup {
    pub instrument: Option<Plugin>,
    pub effect: Option<Plugin>,
}

pub fn build_song(setup: &Setup, settings: &Settings) -> Song {
    let slot = |id, plugin: &Plugin| PluginSlot {
        bundle: Some(plugin.bundle.clone()),
        ..PluginSlot::new(id, plugin.id.clone())
    };
    let source = match &setup.instrument {
        Some(plugin) => Source::Instrument(slot(INSTRUMENT, plugin)),
        None => Source::TestSignal(TestSignal {
            kind: SignalKind::Sine {
                hz: analysis::key_hz(settings.key as f32),
            },
            amplitude: 0.25,
            gate: SignalGate::Notes,
        }),
    };
    let mut track = Track::new(TRACK, "mm-try", source);
    track
        .effects
        .extend(setup.effect.iter().map(|p| slot(EFFECT, p)));

    let mut song = Song::new("mm-try");
    song.bpm = settings.bpm;
    let beat = song.ticks_per_beat as u64;
    let bar = song.timing().ticks_per_bar();
    let mut pattern = Pattern::new(PATTERN, "16th on every beat", bar);
    pattern.notes = (0..song.beats_per_bar as u64)
        .map(|b| Note {
            start: b * beat,
            length: beat / 4,
            key: settings.key,
            velocity: settings.velocity,
        })
        .collect();
    track.patterns.push(pattern);
    song.tracks.push(track);
    song.arrangement.push(Clip {
        track: TRACK,
        pattern: PATTERN,
        start: 0,
        repeats: 1,
    });
    song.loop_region = Some(LoopRegion { start: 0, end: bar });
    song
}

/// Keeps the engine in line with the settings: the song, the transport and the held note.
pub struct Rig {
    setup: Setup,
    applied: Option<Settings>,
    held: Option<u8>,
}

impl Rig {
    pub fn new(setup: Setup) -> Self {
        Self {
            setup,
            applied: None,
            held: None,
        }
    }

    pub fn apply(&mut self, handle: &mut EngineHandle, settings: Settings) -> Result<SyncReport> {
        let old = self.applied;
        if old == Some(settings) {
            return Ok(SyncReport::default());
        }
        let song = build_song(&self.setup, &settings);
        let report = handle.sync(&song)?;

        // A tempo change keeps the playhead on its beat, so the loop carries on.
        let was_looping = old.is_some_and(|o| o.mode == Mode::Sixteenths);
        if settings.mode == Mode::Sixteenths {
            if !was_looping {
                handle.seek(0)?;
                handle.play()?;
            }
        } else if was_looping {
            handle.stop()?;
        }

        let wanted = (settings.mode == Mode::Continuous).then_some(settings.key);
        if self.held != wanted {
            if let Some(key) = self.held.take() {
                handle.note_off(TRACK, key)?;
            }
            if let Some(key) = wanted {
                handle.note_on(TRACK, key, settings.velocity)?;
                self.held = Some(key);
            }
        }
        self.applied = Some(settings);
        Ok(report)
    }
}

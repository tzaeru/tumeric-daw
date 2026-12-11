//! Song builders shared by the engine tests. Everything uses the `test-plugins` fixture.
#![allow(dead_code, unused_imports)]

pub use analysis::peak;
use engine::EngineConfig;
use engine::offline::{OfflineSession, RenderOptions};
use host::fixture::{GAIN_ID, SINE_ID, test_plugins};
use song::*;
use std::path::PathBuf;

pub const RATE: f64 = 48_000.0;
/// At 120 bpm and 96 ticks per beat, one tick is 250 samples at 48 kHz.
pub const SAMPLES_PER_TICK: usize = 250;

pub fn plugin_dir() -> PathBuf {
    test_plugins().parent().unwrap().to_path_buf()
}

pub fn config() -> EngineConfig {
    EngineConfig {
        plugin_dirs: vec![plugin_dir()],
        ..EngineConfig::new(RATE)
    }
}

pub fn render_options() -> RenderOptions {
    RenderOptions {
        plugin_dirs: vec![plugin_dir()],
        ..RenderOptions::new(RATE)
    }
}

pub fn session() -> OfflineSession {
    OfflineSession::new(config())
}

/// The CLAP id of a fixture parameter, looked up by name.
pub fn param_id(plugin_id: &str, name: &str) -> u32 {
    let bundle = host::Bundle::load(test_plugins()).unwrap();
    bundle
        .instantiate(plugin_id)
        .unwrap()
        .find_param(name)
        .unwrap()
        .id
}

/// A saved state of a fixture plugin with `param` set to the CLAP value `value`.
pub fn state_with(plugin_id: &str, param: &str, value: f64) -> Vec<u8> {
    let bundle = host::Bundle::load(test_plugins()).unwrap();
    let mut instance = bundle.instantiate(plugin_id).unwrap();
    let id = instance.find_param(param).unwrap().id;
    instance.set_param(id, value).unwrap();
    instance.save_state().unwrap()
}

pub fn sine_slot(id: u32) -> PluginSlot {
    PluginSlot::new(SlotId(id), SINE_ID)
}

pub fn gain_slot(id: u32) -> PluginSlot {
    PluginSlot::new(SlotId(id), GAIN_ID)
}

pub fn instrument_track(id: u32, slot: u32) -> Track {
    Track::new(
        TrackId(id),
        format!("track {id}"),
        Source::Instrument(sine_slot(slot)),
    )
}

pub fn signal_track(id: u32, kind: SignalKind, amplitude: f32, gate: SignalGate) -> Track {
    Track::new(
        TrackId(id),
        format!("signal {id}"),
        Source::TestSignal(TestSignal {
            kind,
            amplitude,
            gate,
        }),
    )
}

pub fn note(start: Tick, length: Tick, key: u8) -> Note {
    Note {
        start,
        length,
        key,
        velocity: 1.0,
    }
}

/// A song with the given tracks; each track's first pattern is placed at `start` once.
pub fn song_with(tracks: Vec<Track>, start: Tick) -> Song {
    let mut song = Song::new("test");
    for track in &tracks {
        if let Some(pattern) = track.patterns.first() {
            song.arrangement.push(Clip {
                track: track.id,
                pattern: pattern.id,
                start,
                repeats: 1,
            });
        }
    }
    song.tracks = tracks;
    song
}

pub fn with_pattern(mut track: Track, length: Tick, notes: Vec<Note>) -> Track {
    let mut pattern = Pattern::new(PatternId(1), "p", length);
    pattern.notes = notes;
    track.patterns.push(pattern);
    track
}

pub fn pitch(signal: &[f32]) -> f32 {
    analysis::estimate_pitch(signal, RATE as f32, 50.0, 4_000.0).expect("a pitched signal")
}

pub fn assert_near(actual: f32, expected: f32, tolerance: f32, what: &str) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{what}: expected {expected} ± {tolerance}, got {actual}"
    );
}

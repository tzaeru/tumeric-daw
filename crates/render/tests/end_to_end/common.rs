//! Builds the real plugin bundles and sets up songs, sessions and parameters for them.

use engine::offline::OfflineSession;
use engine::{EngineConfig, EngineEvent, EngineHandle};
use host::fixture::link_debug_bundles;
use song::*;
use std::path::PathBuf;
use std::sync::OnceLock;

pub const RATE: f64 = 48_000.0;

pub const FM_ID: &str = "tumeric-quest.fm-synth";

pub const TRACK: TrackId = TrackId(1);
/// The instrument slot of every test song.
pub const INSTRUMENT: SlotId = SlotId(1);

/// The folder holding `tumeric-fm.clap`, building the plugin crate (debug) first. A no-op
/// when it is up to date.
pub fn plugin_dir() -> PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        link_debug_bundles("real-plugins", &[("fm-synth", "tumeric-fm")])
            .unwrap_or_else(|e| panic!("could not build the plugin: {e:#}"))
    })
    .clone()
}

pub fn bundle_path(plugin_id: &str) -> PathBuf {
    let name = match plugin_id {
        FM_ID => "tumeric-fm.clap",
        other => panic!("unknown plugin {other}"),
    };
    plugin_dir().join(name)
}

pub fn config() -> EngineConfig {
    EngineConfig {
        plugin_dirs: vec![plugin_dir()],
        ..EngineConfig::new(RATE)
    }
}

/// Converts display text to the plain value the plugin's own parser gives, as the player's
/// parameter entry does.
pub fn value_from_text(instance: &mut host::PluginInstance, id: &str, text: &str) -> f64 {
    let param = clap_param_id(id);
    assert!(
        instance.param(param).is_some(),
        "{} has no parameter {id}",
        instance.descriptor().name
    );
    instance
        .text_to_value(param, text)
        .unwrap_or_else(|| panic!("{id} does not parse {text:?}"))
}

/// Changes parameters of a live slot from display text; they reach the plugin at the start of
/// the next rendered block.
pub fn set(handle: &mut EngineHandle, slot: SlotId, settings: &[(&str, &str)]) {
    for &(id, text) in settings {
        let instance = handle.plugin_mut(slot).expect("a plugin in the slot");
        let value = value_from_text(instance, id, text);
        handle.set_param(slot, clap_param_id(id), value).unwrap();
    }
}

pub fn slot(id: SlotId, plugin_id: &str, state: Option<Vec<u8>>) -> PluginSlot {
    PluginSlot {
        state,
        ..PluginSlot::new(id, plugin_id)
    }
}

/// One track playing FM, with `notes` in a pattern of `length` ticks placed at tick 0.
pub fn fm_song(state: Option<Vec<u8>>, length: Tick, notes: Vec<Note>) -> Song {
    let mut track = Track::new(
        TRACK,
        "fm",
        Source::Instrument(slot(INSTRUMENT, FM_ID, state)),
    );
    let mut pattern = Pattern::new(PatternId(1), "notes", length);
    pattern.notes = notes;
    track.patterns.push(pattern);
    let mut song = Song::new("fm test");
    song.arrangement.push(Clip {
        track: TRACK,
        pattern: PatternId(1),
        start: 0,
        repeats: 1,
    });
    song.tracks.push(track);
    song
}

pub fn note(start: Tick, length: Tick, key: u8, velocity: f32) -> Note {
    Note {
        start,
        length,
        key,
        velocity,
    }
}

/// A session with `song` loaded; fails the test on any slot error.
pub fn session_with(song: &Song) -> OfflineSession {
    let mut session = OfflineSession::new(config());
    let report = session.handle().sync(song).unwrap();
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    session
}

/// Plays the song's arrangement from tick 0 and renders `frames` frames of it.
pub fn play(session: &mut OfflineSession, frames: usize) -> Vec<f32> {
    let handle = session.handle();
    handle.seek(0).unwrap();
    handle.play().unwrap();
    let start = session.frames();
    session.render(frames);
    session.output().left[start..].to_vec()
}

/// Fails on process errors or dropped events reported while rendering.
pub fn assert_clean(session: &mut OfflineSession) {
    for event in session.take_events() {
        assert!(
            !matches!(
                event,
                EngineEvent::ProcessErrors(_) | EngineEvent::DroppedEvents(_)
            ),
            "{event:?}"
        );
    }
}

pub fn seconds(seconds: f64) -> usize {
    (seconds * RATE) as usize
}

/// The first index where two renders differ, if they do within the shorter one.
pub fn first_difference(a: &[f32], b: &[f32]) -> Option<usize> {
    a.iter()
        .zip(b)
        .position(|(x, y)| x.to_bits() != y.to_bits())
}

//! Plugin settings live in the plugins, not the song. Knob turns are undo steps of their own,
//! in order with the song's edits.

use crate::common::{Rig, fixture_plugin, harness, sine_and_gain, window};
use egui_kittest::Harness;
use engine::EngineEvent;
use host::HostEvent;
use player::edit::tracks;
use player::studio::Studio;
use song::*;

/// The id of the fixture gain's Gain parameter.
fn gain_param(studio: &Studio, slot: SlotId) -> u32 {
    studio
        .engine
        .plugin(slot)
        .unwrap()
        .find_param("Gain")
        .unwrap()
        .id
}

/// A stand-in for a plugin's editor: the plugin takes each value as its control turns, and
/// reports it with the value before, inside a gesture when `gesture` (as the plugin's audio
/// thread would, through the engine's poll).
fn turn(
    harness: &mut Harness<'_, Rig>,
    slot: SlotId,
    param_id: u32,
    values: &[f64],
    gesture: bool,
) {
    let studio = &mut harness.state_mut().studio;
    let report = |studio: &mut Studio, event| {
        studio.handle_event(EngineEvent::Plugin { slot, event });
    };
    if gesture {
        report(studio, HostEvent::GestureBegin { param_id });
    }
    for &value in values {
        let plugin = studio.engine.plugin_mut(slot).unwrap();
        let previous = plugin.param_value(param_id).unwrap();
        plugin.set_param(param_id, value).unwrap();
        let changed = HostEvent::ParamChanged {
            param_id,
            value,
            previous,
        };
        report(studio, changed);
    }
    if gesture {
        report(studio, HostEvent::GestureEnd { param_id });
    }
}

#[test]
fn knob_turns_undo_as_steps_in_order_with_song_edits() {
    let (song, slot) = sine_and_gain();
    let mut harness = harness(song, |_, _| {});
    let studio = &mut harness.state_mut().studio;
    let plugin = studio.engine.plugin(slot).unwrap();
    let (gain, ceiling) = (
        gain_param(studio, slot),
        plugin.find_param("Ceiling").unwrap().id,
    );
    let state = |studio: &mut Studio| {
        let mut song = studio.song().clone();
        studio.engine.store_plugin_states(&mut song).unwrap();
        song.slot(slot).unwrap().1.state.clone().unwrap()
    };
    // What the plugin itself holds, once a block has passed.
    let values = |harness: &mut Harness<'_, Rig>| {
        harness.run_steps(1);
        let plugin = harness.state_mut().studio.engine.plugin_mut(slot).unwrap();
        plugin.refresh_param_values();
        (
            plugin.param_value(gain).unwrap(),
            plugin.param_value(ceiling).unwrap(),
        )
    };
    let saved = state(studio);
    let start = values(&mut harness);

    // A gesture is one step, once nothing moves for half a second (frames are 1/60 s).
    turn(&mut harness, slot, gain, &[0.25, 0.5, 0.75], true);
    harness.run_steps(25);
    assert_eq!(harness.state().studio.session.undo_label(), None, "not yet");
    harness.run_steps(6);
    let label = harness.state().studio.session.undo_label();
    assert_eq!(label, Some("Gain 1x → 3x (Test Gain, track Test Sine)"));

    // Without gestures, changes less than half a second apart are one step, across parameters.
    turn(&mut harness, slot, ceiling, &[0.125], false);
    harness.run_steps(20);
    turn(&mut harness, slot, ceiling, &[0.375], false);
    harness.run_steps(20);
    turn(&mut harness, slot, gain, &[0.875], false);
    harness.run_steps(31);
    let studio = &harness.state().studio;
    assert_eq!(
        studio.session.undo_label(),
        Some("2 parameters (Test Gain, track Test Sine)")
    );
    assert_eq!(values(&mut harness), (0.875, 0.375));

    // A knob turned just before a note edit undoes after it.
    turn(&mut harness, slot, ceiling, &[0.625], false);
    let studio = &mut harness.state_mut().studio;
    studio.edit_pattern(|p| {
        p.notes.push(Note {
            start: 0,
            length: 96,
            key: 60,
            velocity: 0.8,
        })
    });
    studio.undo();
    assert!(studio.pattern().unwrap().notes.is_empty());
    assert_eq!(values(&mut harness), (0.875, 0.625), "the note went first");
    harness.state_mut().studio.undo();
    assert_eq!(values(&mut harness), (0.875, 0.375));
    harness.state_mut().studio.undo();
    assert_eq!(values(&mut harness), (0.75, start.1));
    harness.state_mut().studio.undo();
    assert_eq!(values(&mut harness), start, "back in the plugin");
    assert_eq!(
        state(&mut harness.state_mut().studio),
        saved,
        "and in what the song saves"
    );
    assert!(!harness.state().studio.can_undo());

    // Redo goes forward the same way.
    harness.state_mut().studio.redo();
    assert_eq!(values(&mut harness), (0.75, start.1));
}

/// On stage the next song must open without a question about changes nobody made.
#[test]
fn a_saved_song_stays_saved_until_it_is_changed() {
    let (mut song, gain) = sine_and_gain();
    let track = song.tracks[0].id;
    let late = fixture_plugin(host::fixture::LATE_ID, "Test Late");
    let late = tracks::add_effect(&mut song, track, &late, None).unwrap();
    let mut harness = harness(song, window);
    let studio = &mut harness.state_mut().studio;
    studio.select_slot(late);
    let delay = studio.engine.plugin(late).unwrap();
    let delay = delay.find_param("Delay").unwrap().id;
    let gain_param = gain_param(studio, gain);
    let path = std::env::temp_dir().join(format!("player-saved-{}.ron", std::process::id()));

    // The panel shows a parameter of many steps as it is, and sets nothing: a slider from 0 to
    // 1 rounded some of them to a hair beside the step, again on every frame.
    for value in (0..=4_800).step_by(97).map(f64::from) {
        turn(&mut harness, late, delay, &[value], false);
        harness.run_steps(31);
        harness.state_mut().studio.save(&path).unwrap();
        harness.run_steps(3);
        let studio = &harness.state().studio;
        assert!(!studio.session.is_dirty(), "changed by itself at {value}");
        let shown = studio.engine.plugin(late).unwrap();
        assert_eq!(shown.param_value(delay), Some(value));
    }

    // A knob turned a moment before the save is saved with the song, not a change to it.
    turn(&mut harness, gain, gain_param, &[0.5], false);
    harness.state_mut().studio.save(&path).unwrap();
    harness.run_steps(40);
    let session = &harness.state().studio.session;
    assert!(!session.is_dirty());
    assert!(session.undo_label().unwrap().starts_with("Gain"));
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn a_track_keeps_the_settings_of_the_instruments_it_had() {
    let mut harness = harness(crate::common::sine_song(), |_, _| {});
    let track = TrackId(1);
    let sine = |studio: &Studio| studio.song().track(track).unwrap().instrument().cloned();
    let before = sine(&harness.state().studio).unwrap();
    let level = |harness: &mut Harness<'_, Rig>| {
        harness.run_steps(1);
        let plugin = harness.state_mut().studio.engine.plugin_mut(before.id);
        let plugin = plugin.expect("the instrument plays");
        plugin.refresh_param_values();
        let id = plugin.params()[0].id;
        plugin.param_value(id).unwrap()
    };
    let start = level(&mut harness);
    let studio = &mut harness.state_mut().studio;
    let id = studio.engine.plugin(before.id).unwrap().params()[0].id;
    let turned = if start > 0.3 { 0.25 } else { 0.375 };
    turn(&mut harness, before.id, id, &[turned], true);
    harness.run_steps(40);
    let turned = level(&mut harness);
    assert_ne!(turned, start);

    // Another source, and back: the plugin is built anew with the settings it had, although
    // the song was never saved.
    let signal = Source::TestSignal(TestSignal {
        kind: SignalKind::Noise,
        amplitude: 0.25,
        gate: SignalGate::Playing,
    });
    let studio = &mut harness.state_mut().studio;
    studio.change_source(track, signal);
    harness.run_steps(2);
    assert!(harness.state().studio.engine.plugin(before.id).is_none());
    let again = Source::Instrument(PluginSlot::new(SlotId(99), before.plugin_id.clone()));
    harness.state_mut().studio.change_source(track, again);
    assert_eq!(level(&mut harness), turned);

    // Undo steps back through the sources.
    harness.state_mut().studio.undo();
    assert!(sine(&harness.state().studio).is_none());
    harness.state_mut().studio.undo();
    assert_eq!(level(&mut harness), turned);
}

//! Plugin settings live in the plugins, not the song. Knob turns are undo steps of their own,
//! in order with the song's edits.

use crate::common::{Rig, harness, sine_and_gain};
use egui_kittest::Harness;
use engine::EngineEvent;
use host::HostEvent;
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

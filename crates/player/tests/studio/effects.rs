//! Effects in the real window: dragged between the tracks' chains and the master's with their
//! running plugin, and copied with Ctrl.

use crate::common::*;
use eframe::egui::{Event, Modifiers, PointerButton, Pos2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use player::edit::chains::{self, Chain};
use player::edit::tracks;
use player::views::effect_moves::Target;
use song::{SlotId, Song, TrackId};

/// Two tracks, "Lead" (the sine with Test Gain) and "Bass" (another sine), and the gain's slot.
fn lead_and_bass() -> (Song, SlotId) {
    let (mut song, gain) = sine_and_gain();
    song.tracks[0].name = "Lead".into();
    let sine = fixture_plugin(host::fixture::SINE_ID, "Test Sine");
    let bass = tracks::add_instrument_track(&mut song, &sine);
    song.track_mut(bass).unwrap().name = "Bass".into();
    (song, gain)
}

const LEAD: TrackId = TrackId(1);
const BASS: TrackId = TrackId(2);

fn effect_ids(harness: &Harness<'_, Rig>, chain: Chain) -> Vec<SlotId> {
    let song = harness.state().studio.song();
    let effects = chains::effects(song, chain).unwrap();
    effects.iter().map(|s| s.id).collect()
}

/// Releases the primary button at `pos` with `modifiers` held.
fn release(harness: &mut Harness<'_, Rig>, pos: Pos2, modifiers: Modifiers) {
    let event = Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed: false,
        modifiers,
    };
    harness.event_modifiers(event, modifiers);
    harness.run_steps(2);
}

/// The live plugin of `slot`: the instances retiring (a rebuilt plugin retires the old one)
/// and its value of `param`, which the plugin keeps as an `f32`.
fn live(harness: &Harness<'_, Rig>, slot: SlotId, param: u32) -> (usize, Option<f32>) {
    let engine = &harness.state().studio.engine;
    let value = engine.plugin(slot).and_then(|p| p.param_value(param));
    (engine.pending_retirements(), value.map(|v| v as f32))
}

/// The id of the fixture gain's "Gain" parameter.
fn gain_param(harness: &Harness<'_, Rig>, slot: SlotId) -> u32 {
    let engine = &harness.state().studio.engine;
    engine.plugin(slot).unwrap().find_param("Gain").unwrap().id
}

#[test]
fn effects_drag_between_chains_with_their_plugin_and_ctrl_copies_one() {
    let (song, gain) = lead_and_bass();
    let mut harness = harness_of(rig(song), window);
    // A setting made live and never saved into the song: a rebuilt plugin would lose it.
    let param = gain_param(&harness, gain);
    harness.state_mut().studio.set_param(gain, param, 0.1);
    harness.run_steps(2);
    let kept = (0, Some(0.1));

    // While it is dragged over the master row, that is the target.
    let name = leftmost(&harness, "Test Gain");
    let master = harness.state().studio.views.arrangement.master_pos();
    hold_drag(&mut harness, name, master);
    let moves = &harness.state().studio.views.effect_moves;
    assert_eq!(moves.dragged(), Some(gain));
    assert_eq!(moves.target(), Some(Target::end(Chain::Master)));
    release(&mut harness, master, Modifiers::NONE);
    assert_eq!(harness.state().studio.views.effect_moves.dragged(), None);
    assert_eq!(effect_ids(&harness, Chain::Master), vec![gain]);
    assert!(effect_ids(&harness, Chain::Track(LEAD)).is_empty());
    assert_eq!(live(&harness, gain, param), kept, "the same plugin, moved");
    harness.get_by_label_contains("Moved Test Gain to the master bus");

    // One undo step; redo moves it again, the plugin along each time.
    undo(&mut harness);
    assert_eq!(effect_ids(&harness, Chain::Track(LEAD)), vec![gain]);
    assert!(effect_ids(&harness, Chain::Master).is_empty());
    assert_eq!(live(&harness, gain, param), kept);
    redo(&mut harness);
    assert_eq!(effect_ids(&harness, Chain::Master), vec![gain]);
    assert_eq!(live(&harness, gain, param), kept);

    // With the master shown, its effect drags onto a track's lane.
    harness.state_mut().studio.select_master();
    harness.run_steps(2);
    let name = leftmost(&harness, "Test Gain");
    let bass = harness.state().studio.views.arrangement.lane_pos(1, 200.0);
    hold_drag(&mut harness, name, bass);
    let target = harness.state().studio.views.effect_moves.target();
    assert_eq!(target, Some(Target::end(Chain::Track(BASS))));
    release(&mut harness, bass, Modifiers::NONE);
    assert_eq!(effect_ids(&harness, Chain::Track(BASS)), vec![gain]);
    assert!(effect_ids(&harness, Chain::Master).is_empty());
    assert_eq!(live(&harness, gain, param), kept);
    assert!(
        harness.state().studio.sel.master,
        "the panel stays on the master"
    );

    // Ctrl at the drop copies it, with a plugin of its own at the same live setting.
    harness.state_mut().studio.select_track(BASS);
    harness.run_steps(2);
    let name = leftmost(&harness, "Test Gain");
    let lead = harness.state().studio.views.arrangement.lane_pos(0, 200.0);
    hold_drag(&mut harness, name, lead);
    release(&mut harness, lead, Modifiers::CTRL);
    let copies = effect_ids(&harness, Chain::Track(LEAD));
    assert_eq!(copies.len(), 1);
    assert_ne!(copies[0], gain);
    assert_eq!(
        effect_ids(&harness, Chain::Track(BASS)),
        vec![gain],
        "the original stays"
    );
    harness.run_steps(2);
    assert_eq!(live(&harness, copies[0], param), kept, "its own plugin");
    assert_eq!(live(&harness, gain, param), kept);
    undo(&mut harness);
    assert!(effect_ids(&harness, Chain::Track(LEAD)).is_empty());
}

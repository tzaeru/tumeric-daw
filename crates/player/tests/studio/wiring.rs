//! The Wiring tab: cables dragged between boxes, pulled out and undone.

use crate::common::*;
use eframe::egui::{PointerButton, Pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use player::edit::{tracks, wiring};
use player::views::BottomTab;
use player::views::wiring::{Outlet, TrackBox};
use song::{AuxSend, Track, TrackId};

const ONE: TrackId = TrackId(1);
const TWO: TrackId = TrackId(2);
const BUS: TrackId = TrackId(3);

fn track_box(harness: &Harness<'_, Rig>, track: Option<TrackId>) -> TrackBox {
    let boxes = &harness.state().studio.views.wiring.boxes;
    boxes.iter().find(|b| b.track == track).unwrap().clone()
}

fn plug(harness: &mut Harness<'_, Rig>, from: TrackId, outlet: Outlet, to: Option<TrackId>) {
    let start = track_box(harness, Some(from)).outlet(outlet);
    let end = track_box(harness, to).rect.center_bottom() - vec2(0.0, 12.0);
    drag(harness, start, end);
    harness.run_steps(2);
}

#[test]
fn cables_are_plugged_in_pulled_out_and_undone() {
    let mut song = sine_song();
    let sine = fixture_plugin(host::fixture::SINE_ID, "Test Sine");
    assert_eq!(tracks::add_instrument_track(&mut song, &sine), TWO);
    assert_eq!(wiring::add_bus(&mut song), BUS);
    let key = fixture_plugin(host::fixture::KEY_ID, "Test Key");
    let slot = tracks::add_effect(&mut song, BUS, &key, None).unwrap();
    let mut harness = harness(song, window);
    harness.state_mut().studio.views.bottom = BottomTab::Wiring;
    harness.run_steps(3);
    let track = |harness: &Harness<'_, Rig>, id: TrackId| -> Track {
        harness.state().studio.song().track(id).unwrap().clone()
    };

    // Two tracks into the bus, one of them by a send, and the notes of one on the other.
    plug(&mut harness, ONE, Outlet::Output, Some(BUS));
    assert_eq!(track(&harness, ONE).output, Some(BUS));
    plug(&mut harness, TWO, Outlet::Send, Some(BUS));
    assert_eq!(track(&harness, TWO).sends, [AuxSend::new(BUS)]);
    plug(&mut harness, ONE, Outlet::Notes, Some(TWO));
    assert_eq!(track(&harness, ONE).plays, [TWO]);

    // What cannot be stays as it is: a loop, a send to the master, notes for a bus.
    plug(&mut harness, BUS, Outlet::Output, Some(ONE));
    plug(&mut harness, BUS, Outlet::Send, None);
    plug(&mut harness, TWO, Outlet::Notes, Some(BUS));
    let bus = track(&harness, BUS);
    assert!(bus.output.is_none() && bus.sends.is_empty());
    assert!(track(&harness, TWO).plays.is_empty());

    // A send dropped on a plugin's sidechain socket is its sidechain.
    let start = track_box(&harness, Some(TWO)).outlet(Outlet::Send);
    let on_the_bus = track_box(&harness, Some(BUS)).rect;
    drag(&mut harness, start, on_the_bus.left_top() + vec2(2.0, 34.0));
    harness.run_steps(2);
    let sidechain = |harness: &Harness<'_, Rig>| {
        let song = harness.state().studio.song();
        song.plugin_slot(slot).unwrap().sidechain
    };
    assert_eq!(sidechain(&harness).map(|s| s.track), Some(TWO));

    // A cable's menu pulls it out too.
    let at = track_box(&harness, Some(TWO)).notes_in() - vec2(12.0, -2.0);
    click(&mut harness, at, PointerButton::Secondary);
    harness.run_steps(2);
    harness.get_by_label("Notes: Test Sine to Test Sine 2");
    harness.get_by_label("Pull it out").click();
    harness.run_steps(3);
    assert!(track(&harness, ONE).plays.is_empty());
    assert!(harness.query_by_label("Pull it out").is_none());

    // Dragged off by its middle, the bus's cable falls out and the sound goes to the master
    // again; undo plugs it back in.
    let from = track_box(&harness, Some(ONE)).outlet(Outlet::Output);
    let near_the_plug = |harness: &Harness<'_, Rig>| -> Pos2 {
        track_box(harness, Some(BUS)).sound_in() - vec2(14.0, 0.0)
    };
    assert!(from.x < near_the_plug(&harness).x);
    let cables = |harness: &Harness<'_, Rig>| {
        [ONE, TWO].map(|id| {
            let track = track(harness, id);
            (track.output, track.sends)
        })
    };
    let before = cables(&harness);
    let start = near_the_plug(&harness);
    drag(&mut harness, start, start + vec2(-20.0, 160.0));
    harness.run_steps(2);
    let [one, two] = cables(&harness);
    let gone = [one.0.is_none(), two.1.is_empty()];
    assert_eq!(gone.iter().filter(|gone| **gone).count(), 1, "{gone:?}");
    undo(&mut harness);
    assert_eq!(cables(&harness), before);
}

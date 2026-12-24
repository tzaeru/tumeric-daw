//! The studio harness: the app's own frame loop around the real views, and pointer gestures.

use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, Vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use player::catalog::Catalog;
use player::edit::{PluginRef, tracks};
use player::studio::Studio;
use player::templates;
use song::{SlotId, Song, TrackId};
use std::path::PathBuf;

/// The studio and the audio half of its engine, rendered by hand each frame.
pub struct Rig {
    pub studio: Studio,
    pub engine: engine::Engine,
}

pub fn fixture_dir() -> PathBuf {
    host::fixture::test_plugins()
        .parent()
        .unwrap()
        .to_path_buf()
}

pub fn rig(song: Song) -> Rig {
    rig_at(song, None)
}

/// A rig whose song was opened from `path`.
pub fn rig_at(song: Song, path: Option<PathBuf>) -> Rig {
    let dirs = vec![fixture_dir()];
    let (handle, engine) = engine::create(engine::EngineConfig {
        plugin_dirs: dirs.clone(),
        ..engine::EngineConfig::new(48_000.0)
    });
    let catalog = Catalog::scan(&dirs);
    Rig {
        studio: Studio::new(song, path, handle, catalog, dirs),
        engine,
    }
}

pub fn fixture_plugin(plugin_id: &str, name: &str) -> PluginRef {
    PluginRef {
        plugin_id: plugin_id.into(),
        name: name.into(),
        bundle: None,
    }
}

/// A song with one track playing the fixture's sine instrument.
pub fn sine_song() -> Song {
    let sine = fixture_plugin(host::fixture::SINE_ID, "Test Sine");
    templates::one_track(Some(&sine))
}

/// `sine_song` with the fixture's gain as an effect, and that effect's slot.
pub fn sine_and_gain() -> (Song, SlotId) {
    let mut song = sine_song();
    let gain = fixture_plugin(host::fixture::GAIN_ID, "Test Gain");
    let slot = tracks::add_effect(&mut song, TrackId(1), &gain, None).unwrap();
    (song, slot)
}

/// One frame of the app's own loop: engine block, sync, poll, then the views.
pub fn frame(ui: &mut egui::Ui, rig: &mut Rig, view: fn(&mut egui::Ui, &mut Studio)) {
    let (mut left, mut right) = (vec![0.0; 800], vec![0.0; 800]);
    rig.engine.process(&mut left, &mut right);
    rig.studio.sync_engine();
    rig.studio.poll(1.0 / 60.0);
    view(ui, &mut rig.studio);
    if !ui.input(|i| i.pointer.any_down()) {
        rig.studio.end_gesture();
    }
    rig.studio.sync_engine();
}

pub const AUDIO: player::app::AudioInfo<'static> = player::app::AudioInfo {
    device: "test",
    status: "audio ok",
    state: audio_out::AudioState::Running,
};

/// The whole window, as the app lays it out, with its shortcuts.
pub fn window(ui: &mut egui::Ui, studio: &mut Studio) {
    player::app::global_shortcuts(ui.ctx(), studio);
    player::app::layout(ui, studio, &AUDIO, &[])
}

pub fn harness(song: Song, view: fn(&mut egui::Ui, &mut Studio)) -> Harness<'static, Rig> {
    harness_of(rig(song), view)
}

/// `view` at the app's default window size. Frames are 1/60 s apart.
pub fn harness_of(rig: Rig, view: fn(&mut egui::Ui, &mut Studio)) -> Harness<'static, Rig> {
    let mut harness = Harness::builder()
        .with_size(Vec2::new(1600.0, 980.0))
        .with_step_dt(1.0 / 60.0)
        .build_ui_state(move |ui, rig: &mut Rig| frame(ui, rig, view), rig);
    harness.run_steps(4);
    harness
}

pub fn press(harness: &mut Harness<'_, Rig>, pos: Pos2, button: PointerButton, pressed: bool) {
    harness.event(Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    });
    harness.run_steps(2);
}

pub fn click(harness: &mut Harness<'_, Rig>, pos: Pos2, button: PointerButton) {
    harness.hover_at(pos);
    harness.run_steps(2);
    press(harness, pos, button, true);
    press(harness, pos, button, false);
}

/// Presses at `from` and moves to `to` over six frames, the button still held.
pub fn hold_drag(harness: &mut Harness<'_, Rig>, from: Pos2, to: Pos2) {
    harness.hover_at(from);
    harness.run_steps(2);
    press(harness, from, PointerButton::Primary, true);
    for i in 1..=6 {
        harness.hover_at(from + (to - from) * (i as f32 / 6.0));
        harness.run_steps(1);
    }
}

/// Presses at `from`, moves to `to` over six frames and releases.
pub fn drag(harness: &mut Harness<'_, Rig>, from: Pos2, to: Pos2) {
    hold_drag(harness, from, to);
    press(harness, to, PointerButton::Primary, false);
}

/// The leftmost widget labelled `label`: the track panel's, when the plugin panel has one too.
pub fn leftmost(harness: &Harness<'_, Rig>, label: &str) -> Pos2 {
    harness
        .query_all_by_label(label)
        .min_by(|a, b| a.rect().left().total_cmp(&b.rect().left()))
        .unwrap_or_else(|| panic!("no {label:?}"))
        .rect()
        .center()
}

pub fn undo(harness: &mut Harness<'_, Rig>) {
    harness.state_mut().studio.undo();
    harness.run_steps(2);
}

pub fn redo(harness: &mut Harness<'_, Rig>) {
    harness.state_mut().studio.redo();
    harness.run_steps(2);
}

//! A minimal egui editor: a heading and one slider per parameter.

use nih_plug::prelude::*;
use nih_plug_egui::egui;
use nih_plug_egui::{EguiState, create_egui_editor};
use std::sync::Arc;

pub const WIDTH: u32 = 260;
pub const HEIGHT: u32 = 150;

pub fn default_state() -> Arc<EguiState> {
    EguiState::from_size(WIDTH, HEIGHT)
}

/// Builds an editor that shows `title` above whatever `draw` adds for `params`.
pub fn create<P: Params + 'static>(
    title: &'static str,
    state: Arc<EguiState>,
    params: Arc<P>,
    draw: fn(&mut egui::Ui, &ParamSetter, &P),
) -> Option<Box<dyn Editor>> {
    create_egui_editor(
        state,
        (),
        |_, _| {},
        move |ctx, setter, _| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.heading(title);
                draw(ui, setter, &params);
            });
        },
    )
}

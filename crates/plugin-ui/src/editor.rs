//! What every plugin editor window shares: its persisted state, opening it with the theme and a
//! preset bar, and the header line.

use std::sync::Arc;

use nih_plug::params::persist::PersistentField;
use nih_plug::prelude::{Editor, ParamSetter};
use nih_plug_egui::{EguiState, create_egui_editor};

use crate::PresetBar;
use crate::egui::{self, Align, Layout, RichText, Ui};
use crate::presets::PresetParams;
use crate::theme::{self, SPACING, palette};

/// The editor window's state, persisted with the plugin as `#[persist = "editor-state"]`. The
/// layouts have one fixed size, so a size a song saved (perhaps with an older, differently sized
/// layout) is not restored.
pub struct EditorState(Arc<EguiState>);

impl EditorState {
    /// A window of `size` logical pixels.
    pub fn new(size: (u32, u32)) -> Self {
        Self(EguiState::from_size(size.0, size.1))
    }

    pub fn egui_state(&self) -> Arc<EguiState> {
        self.0.clone()
    }
}

impl<'a> PersistentField<'a, EguiState> for EditorState {
    fn set(&self, _saved: EguiState) {}

    fn map<F, R>(&self, f: F) -> R
    where
        F: Fn(&EguiState) -> R,
    {
        f(&self.0)
    }
}

/// Opens an editor that draws every frame with `draw`, in the theme, with `bar` as its preset
/// bar. The bar rescans its user folder every time the editor opens, so presets saved
/// elsewhere show up.
pub fn create(
    state: Arc<EguiState>,
    bar: PresetBar,
    draw: impl Fn(&egui::Context, &ParamSetter, &mut PresetBar) + Send + Sync + 'static,
) -> Option<Box<dyn Editor>> {
    create_egui_editor(
        state,
        bar,
        |ctx, bar| {
            theme::apply(ctx);
            bar.rescan();
        },
        draw,
    )
}

/// The plugin's name, the preset bar and, on the right, a line on how its signal flows.
pub fn header(
    ui: &mut Ui,
    title: &str,
    flow: &str,
    bar: &mut PresetBar,
    params: &impl PresetParams,
    setter: &ParamSetter,
) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).heading().color(palette::TITLE));
        ui.add_space(2.0 * SPACING);
        bar.ui(ui, params, setter);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(flow).small().color(palette::TEXT_DIM));
        });
    });
}

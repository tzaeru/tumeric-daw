//! What every plugin editor window shares: its persisted state, opening it with the theme, its
//! remembered size and a preset bar, and the header line.

use std::any::Any;
use std::sync::Arc;

use nih_plug::params::persist::PersistentField;
use nih_plug::prelude::{Editor, GuiContext, ParamSetter, ParentWindowHandle};
use nih_plug_egui::{EguiState, create_egui_editor};

use crate::PresetBar;
use crate::egui::{self, Align, Layout, RichText, Ui};
use crate::presets::PresetParams;
use crate::size::{self, EditorSize};
use crate::theme::{self, SPACING, palette};

/// The editor window's state, persisted with the plugin as `#[persist = "editor-state"]`. The
/// layouts have one fixed size, so a size a song saved (perhaps with an older, differently sized
/// layout) is not restored, and what is saved is the size at 100 %: the zoom belongs to the
/// screen, not to the song (see [`crate::size`]).
pub struct EditorState {
    state: Arc<EguiState>,
    layout: Arc<EguiState>,
}

impl EditorState {
    /// A window of `size` logical pixels.
    pub fn new(size: (u32, u32)) -> Self {
        let state = || EguiState::from_size(size.0, size.1);
        Self {
            state: state(),
            layout: state(),
        }
    }

    pub fn egui_state(&self) -> Arc<EguiState> {
        self.state.clone()
    }

    pub fn is_open(&self) -> bool {
        self.state.is_open()
    }
}

impl<'a> PersistentField<'a, EguiState> for EditorState {
    fn set(&self, _saved: EguiState) {}

    fn map<F, R>(&self, f: F) -> R
    where
        F: Fn(&EguiState) -> R,
    {
        f(&self.layout)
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
    let plugin = bar.plugin();
    create_with(state, plugin, bar, |_, bar| bar.rescan(), draw)
}

/// Like [`create`], with any `user` state kept between openings instead of a preset bar, and
/// `opened` called with it every time the editor opens. `plugin` names the plugin in the file of
/// remembered sizes.
pub fn create_with<T: Send + Sync + 'static>(
    state: Arc<EguiState>,
    plugin: &'static str,
    user: T,
    opened: impl Fn(&egui::Context, &mut T) + Send + Sync + 'static,
    draw: impl Fn(&egui::Context, &ParamSetter, &mut T) + Send + Sync + 'static,
) -> Option<Box<dyn Editor>> {
    let size = Arc::new(EditorSize::new(state.clone(), plugin, size::sizes_file()));
    let installed = size.clone();
    let editor = create_egui_editor(
        state,
        user,
        move |ctx, user| {
            theme::apply(ctx);
            installed.install(ctx);
            opened(ctx, user);
        },
        draw,
    )?;
    Some(Box::new(SizedEditor { editor, size }))
}

/// An editor that takes on its remembered size before the host asks how large it is.
struct SizedEditor {
    editor: Box<dyn Editor>,
    size: Arc<EditorSize>,
}

impl Editor for SizedEditor {
    fn spawn(
        &self,
        parent: ParentWindowHandle,
        context: Arc<dyn GuiContext>,
    ) -> Box<dyn Any + Send> {
        self.editor.spawn(parent, context)
    }

    fn size(&self) -> (u32, u32) {
        self.size.recall();
        self.editor.size()
    }

    fn set_scale_factor(&self, factor: f32) -> bool {
        self.editor.set_scale_factor(factor)
    }

    fn param_value_changed(&self, id: &str, normalized_value: f32) {
        self.editor.param_value_changed(id, normalized_value);
    }

    fn param_modulation_changed(&self, id: &str, modulation_offset: f32) {
        self.editor.param_modulation_changed(id, modulation_offset);
    }

    fn param_values_changed(&self) {
        self.editor.param_values_changed();
    }
}

/// The plugin's name, the preset bar and, on the right, a line on how its signal flows and the
/// size menu.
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
            size::menu(ui, setter);
            ui.label(RichText::new(flow).small().color(palette::TEXT_DIM));
        });
    });
}

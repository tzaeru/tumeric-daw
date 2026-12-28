//! The generic effect editor: a title, the preset bar, then a row of sections, and under them
//! the effect's live view if it has one. Each section has an optional line of selectors and
//! toggles on top and a row of knobs below, and the knob rows line up.
//!
//! ```ignore
//! vec![
//!     Section::new("Filter", [
//!         selector(&p.mode, "Type", ""),
//!         knob(&p.cutoff, "Cutoff", "Corner frequency"),
//!     ]),
//!     Section::new("LFO", [
//!         toggle(&p.lfo_sync, "Sync", "Follow the host tempo"),
//!         either(&p.lfo_sync, knob(&p.lfo_div, "Rate", ""), knob(&p.lfo_rate, "Rate", "")),
//!     ]),
//! ]
//! ```

use std::sync::Arc;

use nih_plug::prelude::{BoolParam, Editor, Param, ParamPtr, ParamSetter};
use nih_plug_egui::EguiState;
use plugin_ui::egui::{self, Align, Layout, Response, RichText, TextStyle, Ui, UiBuilder, vec2};
use plugin_ui::theme::{DIMMED_OPACITY, palette};
use plugin_ui::{Drawn, Knob, PresetBar, Selector, Toggle};

use super::Effect;
use super::live::History;

type DrawFn<'a> = Box<dyn FnOnce(&mut Ui, &ParamSetter) -> Response + 'a>;

/// Where a control sits in its section.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Row {
    Top,
    Knobs,
}

/// One widget bound to a parameter (or two, for [`either`]).
pub struct Control<'a> {
    row: Row,
    params: Vec<ParamPtr>,
    draw: DrawFn<'a>,
}

impl<'a> Control<'a> {
    /// `add` puts the widget in the ui; a hint, unless empty, shows on hover.
    fn new(
        row: Row,
        param: ParamPtr,
        hint: &'static str,
        add: impl FnOnce(&mut Ui, &ParamSetter) -> Response + 'a,
    ) -> Self {
        Self {
            row,
            params: vec![param],
            draw: Box::new(move |ui, setter| {
                let response = add(ui, setter);
                if hint.is_empty() {
                    response
                } else {
                    response.on_hover_text(hint)
                }
            }),
        }
    }
}

/// A knob in the section's knob row. Stepped parameters (divisions, steps) work too.
pub fn knob<'a, P: Param>(param: &'a P, label: &'static str, hint: &'static str) -> Control<'a> {
    Control::new(Row::Knobs, param.as_ptr(), hint, move |ui, setter| {
        ui.add(Knob::new(param, setter).label(label))
    })
}

/// Segmented buttons on the section's top line, for enums and short int ranges.
pub fn selector<'a, P: Param>(
    param: &'a P,
    label: &'static str,
    hint: &'static str,
) -> Control<'a> {
    Control::new(Row::Top, param.as_ptr(), hint, move |ui, setter| {
        ui.add(Selector::new(param, setter).label(label))
    })
}

/// An on/off switch on the section's top line.
pub fn toggle<'a>(param: &'a BoolParam, label: &'static str, hint: &'static str) -> Control<'a> {
    Control::new(Row::Top, param.as_ptr(), hint, move |ui, setter| {
        ui.add(Toggle::new(param, setter).label(label))
    })
}

/// `on` while `switch` is on, `off` otherwise, in one slot: for example the synced and free
/// versions of a rate. Both must go in the same row.
pub fn either<'a>(switch: &BoolParam, on: Control<'a>, off: Control<'a>) -> Control<'a> {
    either_if(switch.value(), on, off)
}

/// `on` while `condition` holds, `off` otherwise, in one slot, as [`either`] for conditions on
/// more than one switch.
pub fn either_if<'a>(condition: bool, on: Control<'a>, off: Control<'a>) -> Control<'a> {
    let mut params = on.params.clone();
    params.extend(&off.params);
    let shown = if condition { on } else { off };
    Control { params, ..shown }
}

/// `control` faded while `dim` holds, for a control that does nothing in the current setting.
/// It stays editable.
pub fn dimmed_if(dim: bool, control: Control<'_>) -> Control<'_> {
    if !dim {
        return control;
    }
    let Control { row, params, draw } = control;
    Control {
        row,
        params,
        draw: Box::new(move |ui, setter| {
            ui.scope(|ui| {
                ui.multiply_opacity(DIMMED_OPACITY);
                draw(ui, setter)
            })
            .inner
        }),
    }
}

/// A titled group of controls. Selectors and toggles go on the top line, knobs below.
pub struct Section<'a> {
    title: &'static str,
    top: Vec<Control<'a>>,
    knobs: Vec<Control<'a>>,
}

impl<'a> Section<'a> {
    pub fn new(title: &'static str, controls: impl IntoIterator<Item = Control<'a>>) -> Self {
        let (top, knobs) = controls
            .into_iter()
            .partition(|control| control.row == Row::Top);
        Self { title, top, knobs }
    }
}

/// The preset list's width: narrower than the synths', so the bar fits the smallest editors.
const LIST_WIDTH: f32 = 140.0;

pub fn create<E: Effect>(
    params: Arc<E::Params>,
    state: Arc<EguiState>,
    history: Arc<History>,
) -> Option<Box<dyn Editor>> {
    plugin_ui::editor::create(
        state,
        PresetBar::new(&E::PRESETS).list_width(LIST_WIDTH),
        move |ctx, setter, bar| {
            draw_with::<E>(ctx, &params, setter, bar, &history);
        },
    )
}

/// Draws the editor with the factory presets only, touching no files, and a live view (if
/// any) from `history`: for tests and screenshots.
pub fn draw<E: Effect>(
    ctx: &egui::Context,
    params: &E::Params,
    setter: &ParamSetter,
    history: &History,
) -> Drawn {
    let mut bar = PresetBar::factory_only(&E::PRESETS).list_width(LIST_WIDTH);
    draw_with::<E>(ctx, params, setter, &mut bar, history)
}

pub fn draw_with<E: Effect>(
    ctx: &egui::Context,
    params: &E::Params,
    setter: &ParamSetter,
    bar: &mut PresetBar,
    history: &History,
) -> Drawn {
    let sections = E::layout(params);
    let mut bound = Vec::new();
    let rect = egui::CentralPanel::default()
        .show(ctx, |ui| {
            let line = ui.available_rect_before_wrap();
            let title = ui.label(RichText::new(E::NAME).heading().color(palette::TITLE));
            // Beside the title without taking part in the layout.
            let line = line.with_max_y(title.rect.bottom());
            let right = Layout::right_to_left(Align::Center);
            plugin_ui::size::menu(
                &mut ui.new_child(UiBuilder::new().max_rect(line).layout(right)),
                setter,
            );
            let presets = ui.horizontal(|ui| bar.ui(ui, params, setter)).response;
            let top_height = if sections.iter().any(|s| !s.top.is_empty()) {
                top_line_height(ui)
            } else {
                0.0
            };
            let row = ui.horizontal_top(|ui| {
                for section in sections {
                    draw_section(ui, section, setter, top_height, &mut bound);
                }
            });
            // Not `ui.min_rect()`: a central panel always fills the window.
            let mut used = title.rect.union(presets.rect).union(row.response.rect);
            if E::LIVE_VIEW {
                let width = row.response.rect.width();
                let live = ui.scope(|ui| {
                    ui.set_width(width);
                    E::draw_live(ui, params, history);
                });
                used = used.union(live.response.rect);
                ctx.request_repaint();
            }
            used
        })
        .inner;
    Drawn { rect, bound }
}

/// The height of a labelled selector, the tallest top-line control.
fn top_line_height(ui: &Ui) -> f32 {
    let label = ui.text_style_height(&TextStyle::Small);
    let buttons = ui.text_style_height(&TextStyle::Button) + 6.0;
    label + 3.0 + buttons + 1.0
}

fn draw_section(
    ui: &mut Ui,
    section: Section,
    setter: &ParamSetter,
    top_height: f32,
    bound: &mut Vec<ParamPtr>,
) {
    plugin_ui::Section::new(section.title).show(ui, |ui| {
        if top_height > 0.0 {
            let size = vec2(ui.available_width(), top_height);
            ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Max), |ui| {
                ui.set_min_height(top_height);
                for control in section.top {
                    bound.extend(&control.params);
                    (control.draw)(ui, setter);
                }
            });
        }
        ui.horizontal(|ui| {
            for control in section.knobs {
                bound.extend(&control.params);
                (control.draw)(ui, setter);
            }
        });
    });
}

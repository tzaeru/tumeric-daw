use std::sync::Arc;

use nih_plug::prelude::{Editor, ParamSetter};
use plugin_ui::egui::{self, Align, Layout, RichText, Ui, vec2};
use plugin_ui::theme::{SPACING, palette};
use plugin_ui::{Knob, PresetBar, Section, Selector, editor, size};

use crate::params::BitSfxParams;
use crate::presets::LIBRARY;

/// Editor size in logical pixels.
pub const SIZE: (u32, u32) = (716, 211);

pub fn create(params: Arc<BitSfxParams>) -> Option<Box<dyn Editor>> {
    editor::create(
        params.editor_state.egui_state(),
        PresetBar::new(&LIBRARY),
        move |ctx, setter, bar| {
            draw_with(ctx, &params, setter, bar);
        },
    )
}

/// Draws the editor with the factory presets only, touching no files, and returns the area its
/// contents use: for screenshots.
pub fn draw(ctx: &egui::Context, params: &BitSfxParams, setter: &ParamSetter) -> egui::Rect {
    draw_with(ctx, params, setter, &mut PresetBar::factory_only(&LIBRARY))
}

/// Draws the whole editor and returns the area its contents use.
///
/// Every knob sits on one row: the sections without a mode selector leave its space empty.
pub fn draw_with(
    ctx: &egui::Context,
    params: &BitSfxParams,
    setter: &ParamSetter,
    bar: &mut PresetBar,
) -> egui::Rect {
    egui::CentralPanel::default()
        .show(ctx, |ui| {
            let header = header(ui, params, setter, bar);
            let row = ui.horizontal_top(|ui| {
                let normalize = Section::new("Normalize")
                    .switch(&params.normalize_on, setter)
                    .show(ui, |ui| {
                        let mode = ui
                            .add(Selector::new(&params.normalize_mode, setter).label("Mode"))
                            .on_hover_text(MODE_HINT);
                        ui.horizontal(|ui| {
                            ui.add(Knob::new(&params.breadth, setter).label("Breadth"))
                                .on_hover_text("Window length in samples");
                            ui.add(Knob::new(&params.normalize_strength, setter).label("Strength"))
                                .on_hover_text("How far samples move toward the window's target");
                        });
                        mode.rect.height() + ui.spacing().item_spacing.y
                    });
                let above_knobs = normalize.inner;
                let size = vec2(0.0, normalize.response.rect.height());

                Section::new("Rate")
                    .switch(&params.rate_on, setter)
                    .min_size(size)
                    .show(ui, |ui| {
                        ui.add_space(above_knobs);
                        ui.add(Knob::new(&params.rate, setter).label("Rate"))
                            .on_hover_text(RATE_HINT);
                    });

                Section::new("Bittify")
                    .switch(&params.bittify_on, setter)
                    .min_size(size)
                    .show(ui, |ui| {
                        ui.add_space(above_knobs);
                        ui.horizontal(|ui| {
                            ui.add(Knob::new(&params.bits, setter).label("Bits"))
                                .on_hover_text("Converter resolution; fractions sweep smoothly");
                            ui.add(Knob::new(&params.bittify_strength, setter).label("Strength"))
                                .on_hover_text("Blend from the clean signal to the quantised one");
                        });
                    });
                Section::new("Tone")
                    .switch(&params.tone_on, setter)
                    .min_size(size)
                    .show(ui, |ui| {
                        ui.add_space(above_knobs);
                        ui.horizontal(|ui| {
                            ui.add(Knob::new(&params.low_pass, setter).label("Low-pass"))
                                .on_hover_text("Softens the stair-step edges, like a cheap DAC");
                            ui.add(Knob::new(&params.high_pass, setter).label("High-pass"))
                                .on_hover_text(
                                    "Blocks DC; higher settings sound like a tiny speaker",
                                );
                        });
                    });
                Section::new("Output").min_size(size).show(ui, |ui| {
                    ui.add_space(above_knobs);
                    ui.horizontal(|ui| {
                        ui.add(Knob::new(&params.mix, setter).label("Mix"))
                            .on_hover_text("Dry/wet; the dry signal is delayed to stay in line");
                        ui.add(Knob::new(&params.output_gain, setter).label("Gain"));
                    });
                });
            });
            // Not `ui.min_rect()`: a central panel always fills the window.
            header.union(row.response.rect)
        })
        .inner
}

const RATE_HINT: &str = "New samples per second; each one is held until the next, so the \
                         highs fold back down as aliasing, like an old sampler";
const MODE_HINT: &str = "Peak-keep keeps each window's loudest sample and flattens the rest.\n\
                         Hold samples and holds, like a lower sample rate.";

/// The title and the preset bar, with the latency and the size menu on the right. They go in
/// first, so the bar (and Save As's name field) keeps clear of it.
fn header(
    ui: &mut Ui,
    params: &BitSfxParams,
    setter: &ParamSetter,
    bar: &mut PresetBar,
) -> egui::Rect {
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            size::menu(ui, setter);
            let latency = format!("latency {} samples", bit_core::LATENCY);
            ui.label(RichText::new(latency).small().color(palette::TEXT_DIM));
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.label(
                    RichText::new("Tumeric Bit SFX")
                        .heading()
                        .color(palette::TITLE),
                );
                ui.add_space(2.0 * SPACING);
                bar.ui(ui, params, setter);
            });
        });
    })
    .response
    .rect
}

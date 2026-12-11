//! plugin-ui: every widget in one themed editor, switched on and off.

use std::io;

use nih_plug::prelude::*;
use plugin_ui::egui::{self, vec2};
use plugin_ui::testing::Headless;
use plugin_ui::{Knob, Section, Selector, Toggle, theme};

use crate::output::Output;

#[derive(Enum, Debug, PartialEq)]
enum Wave {
    Sine,
    Square,
    Noise,
}

#[derive(Enum, Debug, PartialEq)]
enum Shape {
    Sine,
    Triangle,
    Saw,
    Square,
    Noise,
}

struct Params {
    on: BoolParam,
    off: BoolParam,
    level: FloatParam,
    cutoff: FloatParam,
    steps: IntParam,
    wave: EnumParam<Wave>,
    shape: EnumParam<Shape>,
    sync: BoolParam,
}

impl Params {
    fn new() -> Self {
        Self {
            on: BoolParam::new("On", true),
            off: BoolParam::new("Off", false),
            level: FloatParam::new("Level", 0.7, FloatRange::Linear { min: 0.0, max: 1.0 })
                .with_unit("%")
                .with_value_to_string(formatters::v2s_f32_percentage(0)),
            cutoff: FloatParam::new(
                "Cutoff",
                2_000.0,
                FloatRange::Skewed {
                    min: 20.0,
                    max: 20_000.0,
                    factor: FloatRange::skew_factor(-2.0),
                },
            )
            .with_value_to_string(formatters::v2s_f32_hz_then_khz(0)),
            steps: IntParam::new("Steps", 4, IntRange::Linear { min: 1, max: 16 }),
            wave: EnumParam::new("Wave", Wave::Square),
            shape: EnumParam::new("Shape", Shape::Saw),
            sync: BoolParam::new("Sync", true),
        }
    }
}

pub fn generate(out: &Output) -> io::Result<()> {
    let params = Params::new();
    // Lay out once on a large window to find the size the contents need.
    let mut used = egui::Rect::NOTHING;
    Headless::new(1_000, 1_000).frame(Vec::new(), |ctx, setter| {
        used = draw(ctx, &params, setter);
    });
    let margin = theme::SPACING;
    let size = (
        (used.right() + margin).ceil() as u32,
        (used.bottom() + margin).ceil() as u32,
    );
    out.screenshot("plugin-ui-widgets.png", size, |ctx, setter| {
        draw(ctx, &params, setter);
    })
}

/// Every widget: knobs for a float, a skewed float and an int, a toggle, both selector styles,
/// and a switched-off section. Returns the area used.
fn draw(ctx: &egui::Context, params: &Params, setter: &ParamSetter) -> egui::Rect {
    egui::CentralPanel::default()
        .show(ctx, |ui| {
            let row = ui.horizontal_top(|ui| {
                let on = Section::new("Section")
                    .switch(&params.on, setter)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.add(Knob::new(&params.level, setter));
                            ui.add(Knob::new(&params.cutoff, setter));
                            ui.add(Knob::new(&params.steps, setter));
                        });
                        ui.add(Toggle::new(&params.sync, setter));
                    });
                let size = vec2(0.0, on.response.rect.height());
                Section::new("Selectors").min_size(size).show(ui, |ui| {
                    ui.add(Selector::new(&params.wave, setter));
                    ui.add(Selector::new(&params.shape, setter).dropdown());
                });
                Section::new("Off")
                    .switch(&params.off, setter)
                    .min_size(size)
                    .show(ui, |ui| {
                        ui.add(Knob::new(&params.level, setter));
                    });
            });
            row.response.rect
        })
        .inner
}

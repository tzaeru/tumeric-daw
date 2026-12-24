//! The editor: the TB-303's own knobs on top with the filter's curve, the two motions under them,
//! and Follow, Mutate and Drive along the bottom.

use std::sync::Arc;

use acid_core::filter::response_db;
use acid_core::mutate::{self, Mutation};
use acid_core::{Patch, Shape};
use nih_plug::prelude::{Editor, Param, ParamSetter};
use plugin_ui::controls::{dimmed, fixed_width};
use plugin_ui::egui::{
    self, Align, Color32, CornerRadius, Painter, Rect, RichText, Sense, Stroke, Ui, Vec2, pos2,
    vec2,
};
use plugin_ui::presets::Values;
use plugin_ui::theme::{SPACING, palette};
use plugin_ui::{Controls, Drawn, PresetBar, Selector, editor};

use crate::params::{AcidParams, MotionParams};
use crate::presets::LIBRARY;

/// Editor size in logical pixels.
pub const SIZE: (u32, u32) = (860, 512);

/// Every knob gets a slot this wide, so knob columns line up across rows and sections.
const SLOT: f32 = 54.0;
/// The column for a drop-down.
const SIDE: f32 = 97.0;
/// What a section's frame adds around its contents.
const FRAME: f32 = 2.0 * (SPACING + 1.0);
const TOP_HEIGHT: f32 = 173.0;
const MOTION_HEIGHT: f32 = 140.0;
const BOTTOM_HEIGHT: f32 = 137.0;

pub fn create(params: Arc<AcidParams>) -> Option<Box<dyn Editor>> {
    editor::create(
        params.editor_state.egui_state(),
        PresetBar::new(&LIBRARY),
        move |ctx, setter, bar| {
            draw_with(ctx, &params, setter, bar);
        },
    )
}

/// Draws the editor with the factory presets only, touching no files: for tests and
/// screenshots.
pub fn draw(ctx: &egui::Context, params: &AcidParams, setter: &ParamSetter) -> Drawn {
    draw_with(ctx, params, setter, &mut PresetBar::factory_only(&LIBRARY))
}

pub fn draw_with(
    ctx: &egui::Context,
    params: &AcidParams,
    setter: &ParamSetter,
    bar: &mut PresetBar,
) -> Drawn {
    let controls = Controls::new(setter, SLOT);
    let patch = params.patch();
    let rect = egui::CentralPanel::default()
        .show(ctx, |ui| {
            let flow = "Wave ▶ Filter ▶ Accent ▶ Drive";
            editor::header(ui, "Tumeric Acid", flow, bar, params, setter);
            ui.horizontal_top(|ui| {
                box_section(ui, &controls, params);
                filter_view(ui, &controls, &patch);
            });
            ui.horizontal_top(|ui| {
                let width = (ui.available_width() - SPACING) / 2.0;
                let titles = ["Motion 1", "Motion 2"];
                for (title, motion) in titles.into_iter().zip(params.motions()) {
                    motion_section(ui, &controls, title, motion, width);
                }
            });
            ui.horizontal_top(|ui| {
                follow_section(ui, &controls, params);
                drive_section(ui, &controls, params);
                mutate_section(ui, &controls, params, &patch);
            });
            ui.min_rect()
        })
        .inner;
    controls.finish(rect)
}

/// The original's switch and seven knobs, and the two things it had no knob for.
fn box_section(ui: &mut Ui, controls: &Controls, params: &AcidParams) {
    controls
        .section("Acid", None)
        .min_size(vec2(5.0 * (SLOT + SPACING) + SIDE + FRAME, TOP_HEIGHT))
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                fixed_width(ui, SIDE, Align::Min, |ui| {
                    let waves = "Saw, or the hollow square the original makes of it";
                    controls
                        .selector(ui, &params.waveform, "Wave", false)
                        .on_hover_text(waves);
                });
                controls.knob(ui, &params.tuning, "Tuning", "Semitones up or down");
                controls.knob(ui, &params.cutoff, "Cutoff", CUTOFF_HINT);
                controls.knob(ui, &params.resonance, "Resonance", RESONANCE_HINT);
                controls.knob(ui, &params.env_mod, "Env Mod", ENV_MOD_HINT);
                controls.knob(ui, &params.decay, "Decay", DECAY_HINT);
            });
            ui.horizontal_top(|ui| {
                fixed_width(ui, SIDE, Align::Min, |_| {});
                controls.knob(ui, &params.accent, "Accent", ACCENT_HINT);
                controls.knob(ui, &params.accent_at, "From", ACCENT_FROM_HINT);
                controls.knob(ui, &params.slide_time, "Slide", SLIDE_HINT);
                fixed_width(ui, SLOT, Align::Min, |_| {});
                controls.knob(ui, &params.volume, "Volume", "Output level");
            });
        });
}

/// The filter's curve where the knobs put it, and how far the envelope opens it.
fn filter_view(ui: &mut Ui, controls: &Controls, patch: &Patch) {
    let size = vec2(ui.available_width(), TOP_HEIGHT);
    controls
        .section("Filter", None)
        .min_size(size)
        .show(ui, |ui| {
            let bottom = ui.min_rect().top() + size.y - FRAME;
            let area = well(ui, vec2(size.x - FRAME, bottom - ui.cursor().top()));
            let painter = ui.painter();
            let x_of = |hz: f32| area.left() + area.width() * (hz / 40.0).log2() / 8.6;
            for hz in [100.0, 1_000.0, 10_000.0] {
                let line = Stroke::new(1.0_f32, palette::PANEL);
                painter.vline(x_of(hz), area.y_range(), line);
            }
            let (top_db, span_db) = (24.0, 72.0);
            let curve = |cutoff: f32| {
                (0..=120)
                    .map(|i| {
                        let hz = 40.0 * (8.6 * i as f32 / 120.0).exp2();
                        let db = response_db(cutoff, patch.filter.resonance, hz);
                        let y = (top_db - db.clamp(top_db - span_db, top_db)) / span_db;
                        pos2(x_of(hz), area.top() + y * area.height())
                    })
                    .collect::<Vec<_>>()
            };
            let (closed, open) = acid_core::envelope_range(patch);
            painter.line(curve(open), Stroke::new(1.0_f32, palette::CONTROL_HOVER));
            painter.line(curve(closed), Stroke::new(1.5_f32, palette::ACCENT));
            let caption = format!("{closed:.0} Hz, opens to {open:.0} Hz");
            painter.text(
                area.right_top(),
                egui::Align2::RIGHT_TOP,
                caption,
                egui::TextStyle::Small.resolve(ui.style()),
                palette::TEXT_DIM,
            );
        });
}

fn motion_section(
    ui: &mut Ui,
    controls: &Controls,
    title: &'static str,
    motion: &MotionParams,
    width: f32,
) {
    let patch = motion.patch(&Values::Current);
    controls
        .section(title, None)
        .min_size(vec2(width, MOTION_HEIGHT))
        .show(ui, |ui| {
            let still = patch.is_still();
            ui.horizontal_top(|ui| {
                dimmed(ui, still, |ui| {
                    ui.vertical(|ui| {
                        dropdown(controls, ui, &motion.shape, "Shape", SHAPE_HINT);
                        dropdown(controls, ui, &motion.length, "Length", LENGTH_HINT);
                    });
                });
                ui.vertical(|ui| {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        controls.knob(ui, &motion.cutoff, "Cutoff", "How far it moves Cutoff");
                        let resonance = "How far it moves Resonance";
                        controls.knob(ui, &motion.resonance, "Reso", resonance);
                        controls.knob(ui, &motion.env_mod, "Env Mod", "How far it moves Env Mod");
                        controls.knob(ui, &motion.decay, "Decay", "How far it moves Decay");
                        controls.knob(ui, &motion.drive, "Drive", "How far it moves Drive");
                    });
                    let size = vec2(width - FRAME - SIDE - SPACING, 26.0);
                    let area = well(ui, size);
                    let colour = if still {
                        palette::CONTROL_EDGE
                    } else {
                        palette::ACCENT
                    };
                    shape_preview(ui.painter(), area, patch.shape, colour);
                });
            });
        });
}

/// Two rounds of the movement (eight of Random), so its repeat shows.
fn shape_preview(painter: &Painter, area: Rect, shape: Shape, colour: Color32) {
    let rounds = if shape == Shape::Random { 8.0 } else { 2.0 };
    let points = (0..=240)
        .map(|i| {
            let x = i as f64 / 240.0;
            // Just short of the end, where the next round would start.
            let level = shape.at((x * rounds).min(rounds - 1e-6), 1.0);
            let y = area.bottom() - level * area.height();
            pos2(area.left() + x as f32 * area.width(), y)
        })
        .collect();
    painter.line(points, Stroke::new(1.5_f32, colour));
}

fn follow_section(ui: &mut Ui, controls: &Controls, params: &AcidParams) {
    let follow = &params.follow;
    controls
        .section("Follow", None)
        .min_size(vec2(0.0, BOTTOM_HEIGHT))
        .show(ui, |ui| {
            caption(ui, "Notes move the filter");
            ui.horizontal_top(|ui| {
                controls.knob(ui, &follow.cutoff, "Key ▶ Cut", FOLLOW_CUTOFF_HINT);
                controls.knob(ui, &follow.resonance, "Key ▶ Res", FOLLOW_RESONANCE_HINT);
                controls.knob(ui, &follow.velocity, "Vel ▶ Cut", FOLLOW_VELOCITY_HINT);
            });
        });
}

fn drive_section(ui: &mut Ui, controls: &Controls, params: &AcidParams) {
    let drive = &params.drive;
    let moved = params.motions().iter().any(|m| m.drive.value() != 0.0);
    controls
        .section("Drive", None)
        .min_size(vec2(0.0, BOTTOM_HEIGHT))
        .show(ui, |ui| {
            caption(ui, "Leaves the lows clean");
            ui.horizontal_top(|ui| {
                controls.knob(ui, &drive.amount, "Drive", DRIVE_HINT);
                dimmed(ui, drive.amount.value() == 0.0 && !moved, |ui| {
                    controls.knob(ui, &drive.tone, "Tone", "Darker or brighter distortion");
                    controls.knob(ui, &drive.accent, "Accent", DRIVE_ACCENT_HINT);
                });
            });
        });
}

/// The chances, and what the dice throw: a row each of accents, slides and octaves over the
/// loop's 16ths.
fn mutate_section(ui: &mut Ui, controls: &Controls, params: &AcidParams, patch: &Patch) {
    let mutate = &params.mutate;
    let size = vec2(ui.available_width(), BOTTOM_HEIGHT);
    controls
        .section("Mutate", None)
        .min_size(size)
        .show(ui, |ui| {
            let bottom = ui.min_rect().top() + size.y - FRAME;
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                controls.knob(
                    ui,
                    &mutate.accent,
                    "Accents",
                    "Chance of an accent on a note",
                );
                controls.knob(ui, &mutate.slide, "Slides", MUTATE_SLIDE_HINT);
                controls.knob(ui, &mutate.octave, "Octaves", MUTATE_OCTAVE_HINT);
                let chances = &patch.mutate;
                let off = chances.accent + chances.slide + chances.octave == 0.0;
                dimmed(ui, off, |ui| {
                    controls.knob(ui, &mutate.length, "Loop", "Bars before it repeats");
                    controls.knob(ui, &mutate.seed, "Dice", MUTATE_DICE_HINT);
                });
            });
            let area = well(ui, vec2(size.x - FRAME, bottom - ui.cursor().top()));
            throws_preview(ui.painter(), area, patch);
        });
}

fn throws_preview(painter: &Painter, area: Rect, patch: &Patch) {
    let steps = patch.mutate.bars as usize * 16;
    let cell = vec2(area.width() / steps as f32, area.height() / 3.0);
    let gap = (cell.x * 0.2).min(1.5);
    for step in 0..steps {
        let left = area.left() + step as f32 * cell.x;
        if step % 16 == 0 && step > 0 {
            let line = Stroke::new(1.0_f32, palette::PANEL_EDGE);
            painter.vline(left, area.y_range(), line);
        }
        let Mutation {
            accent,
            slide,
            shift,
        } = mutate::throw(&patch.mutate, step as f64 / 4.0);
        for (row, on) in [accent, slide, shift != 0].into_iter().enumerate() {
            let min = pos2(left + gap, area.top() + row as f32 * cell.y + 1.0);
            let mut rect = Rect::from_min_size(min, cell - vec2(2.0 * gap, 2.0));
            // An octave down hangs low, one up stands high.
            match shift {
                12 if row == 2 => rect.max.y -= cell.y * 0.4,
                -12 if row == 2 => rect.min.y += cell.y * 0.4,
                _ => {}
            }
            let colour = match (on, row) {
                (false, _) => palette::PANEL,
                (true, 0) => palette::ACCENT,
                (true, 1) => palette::SELECTION,
                (true, _) => palette::ACCENT_BRIGHT,
            };
            painter.rect_filled(rect, CornerRadius::same(1), colour);
        }
    }
}

/// A sunken area `size` large; returns the part to draw in.
fn well(ui: &mut Ui, size: Vec2) -> Rect {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(3), palette::WELL);
    rect.shrink(4.0)
}

fn caption(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).small().color(palette::TEXT_DIM));
}

/// A drop-down filling the side column.
fn dropdown(controls: &Controls, ui: &mut Ui, param: &impl Param, label: &str, hint: &str) {
    controls.bind(param);
    fixed_width(ui, SIDE, Align::Min, |ui| {
        ui.spacing_mut().combo_width = SIDE;
        ui.add(
            Selector::new(param, controls.setter)
                .label(label)
                .dropdown(),
        )
    })
    .on_hover_text(hint);
}

const CUTOFF_HINT: &str = "Where the filter closes. The original's knob goes from about 300 Hz \
                           to 2.4 kHz";
const RESONANCE_HINT: &str = "The squelch: a peak at the cutoff";
const ENV_MOD_HINT: &str = "How far each note opens the filter, up to 4.5 octaves";
const DECAY_HINT: &str = "How long the filter takes to close again. The original's knob goes \
                          from 200 ms to 2 s; accents always use 200 ms or less";
const ACCENT_HINT: &str = "How much louder and brighter accented notes are. Several in a row \
                           climb";
const ACCENT_FROM_HINT: &str = "Notes this hard or harder are accented";
const SLIDE_HINT: &str = "Time to slide into a note that overlaps the one before";
const SHAPE_HINT: &str = "How it moves. It starts from the knobs and goes as far as the depths \
                          say";
const LENGTH_HINT: &str = "The length of one round, counted from the start of the song";
const FOLLOW_CUTOFF_HINT: &str = "Higher notes open the filter: at 100 % by an octave an octave, \
                                  counted from C3. Below zero they close it";
const FOLLOW_RESONANCE_HINT: &str = "Resonance for each octave above C3, and as much less for \
                                     each below";
const FOLLOW_VELOCITY_HINT: &str = "Harder notes open the filter: octaves from the softest to \
                                    the hardest";
const DRIVE_HINT: &str = "Distortion after the accents";
const DRIVE_ACCENT_HINT: &str = "Accents hit the drive harder";
const MUTATE_SLIDE_HINT: &str = "Chance that a note slides into the next, if that comes within \
                                 a 16th";
const MUTATE_OCTAVE_HINT: &str = "Chance that a note jumps an octave, up twice as often as down";
const MUTATE_DICE_HINT: &str = "Another number, another variation. The same number always gives \
                                the same";

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use nih_plug::prelude::Params;
    use plugin_ui::testing::Headless;

    use super::*;

    /// Every parameter has exactly one control, and the init patch and every factory preset fill
    /// the window without overflowing it.
    #[test]
    fn every_parameter_has_one_control_and_every_preset_fits_the_window() {
        let window = Rect::from_min_size(egui::Pos2::ZERO, vec2(SIZE.0 as f32, SIZE.1 as f32));
        let init = plugin_ui::presets::Preset::init();
        for preset in [init].into_iter().chain(crate::presets::factory()) {
            let name = preset.name.as_str();
            let params = AcidParams::with_defaults(&crate::presets::patch(&preset));
            params.preset.set(name, "");
            let mut drawn = None;
            let image = Headless::new(SIZE.0, SIZE.1)
                .render(|ctx, setter| drawn = Some(draw(ctx, &params, setter)));
            if let Ok(directory) = std::env::var("ACID_SYNTH_SNAPSHOTS") {
                let stem = name.to_lowercase().replace(' ', "-");
                image
                    .write_ppm(format!("{directory}/acid-{stem}.ppm"))
                    .unwrap();
            }
            let Drawn { rect: used, bound } = drawn.unwrap();

            let ids = params.param_map();
            let unique: HashSet<_> = bound.iter().collect();
            assert_eq!(unique.len(), bound.len(), "a parameter has two controls");
            let missing: Vec<_> = ids
                .iter()
                .filter(|(_, ptr, _)| !unique.contains(ptr))
                .collect();
            assert!(missing.is_empty(), "no control for {missing:?}");
            assert!(
                window.shrink(SPACING - 0.5).contains_rect(used),
                "{name}: {used:?} overflows {window:?}"
            );
            let gap = window.max - used.max;
            assert!(
                gap.x < SPACING + 2.0 && gap.y < SPACING + 2.0,
                "{name}: a gap of {gap:?}"
            );
        }
    }
}

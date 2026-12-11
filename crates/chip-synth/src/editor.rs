//! The editor: three oscillator strips with the filter beside them, and a row underneath for
//! the play mode and arpeggio, the C64 player tricks and the output.

use std::sync::Arc;

use chip_core::envelope::{CLOCK_HZ, attack_seconds, fall_seconds};
use chip_core::filter::response_db;
use chip_core::{Envelope, EnvelopePatch, Model, Waveform};
use nih_plug::prelude::{BoolParam, Editor, Param, ParamSetter};
use plugin_ui::controls::{dimmed, fixed_width};
use plugin_ui::egui::{
    self, Align, CornerRadius, Frame, Layout, Response, RichText, Sense, Stroke, Ui, Vec2, pos2,
    vec2,
};
use plugin_ui::theme::{DIMMED_OPACITY, SPACING, palette};
use plugin_ui::{Controls, Drawn, PresetBar, Selector, editor};

use crate::params::{ChipParams, EnvelopeParams, FilterParams, OscillatorParams, PlayModeParam};
use crate::presets::LIBRARY;

/// Editor size in logical pixels.
pub const SIZE: (u32, u32) = (1180, 628);

/// Every knob gets a slot this wide, so knob columns line up across rows and sections.
const SLOT: f32 = 48.0;
/// The column for a waveform drop-down or a caption.
const SIDE: f32 = 104.0;
const TOGGLES: f32 = 96.0;
const PREVIEW: Vec2 = vec2(112.0, 40.0);
/// Outer height of one oscillator strip, frame included.
const STRIP_HEIGHT: f32 = 106.0;
const OSCILLATORS_WIDTH: f32 =
    2.0 * (SPACING + 1.0) + SIDE + 8.0 * SLOT + TOGGLES + PREVIEW.x + 11.0 * SPACING;
/// The bottom row's sections: a title and two rows of controls.
const LOWER_HEIGHT: f32 = 240.0;

pub fn create(params: Arc<ChipParams>) -> Option<Box<dyn Editor>> {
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
pub fn draw(ctx: &egui::Context, params: &ChipParams, setter: &ParamSetter) -> Drawn {
    draw_with(ctx, params, setter, &mut PresetBar::factory_only(&LIBRARY))
}

pub fn draw_with(
    ctx: &egui::Context,
    params: &ChipParams,
    setter: &ParamSetter,
    bar: &mut PresetBar,
) -> Drawn {
    let controls = Controls::new(setter, SLOT);
    let rect = egui::CentralPanel::default()
        .show(ctx, |ui| {
            let flow =
                "Oscillators ▶ Filter ▶ Volume · ring and sync: 1 from 3, 2 from 1, 3 from 2";
            editor::header(ui, "Tumeric Chip", flow, bar, params, setter);
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    for (index, oscillator) in params.oscillators().into_iter().enumerate() {
                        oscillator_strip(ui, &controls, index, oscillator);
                    }
                });
                let height = 3.0 * STRIP_HEIGHT + 2.0 * SPACING;
                let size = vec2(ui.available_width(), height);
                filter_section(ui, &controls, params, size);
            });
            ui.horizontal_top(|ui| {
                play_section(ui, &controls, params);
                tricks_section(ui, &controls, params);
                output_section(ui, &controls, params);
            });
            ui.min_rect()
        })
        .inner;
    controls.finish(rect)
}

/// A drop-down filling the side column.
fn dropdown(controls: &Controls, ui: &mut Ui, param: &impl Param, label: &str) -> Response {
    controls.bind(param);
    fixed_width(ui, SIDE, Align::Min, |ui| {
        ui.spacing_mut().combo_width = SIDE;
        ui.add(
            Selector::new(param, controls.setter)
                .label(label)
                .dropdown(),
        )
    })
}

const NAMES: [&str; 3] = ["Oscillator 1", "Oscillator 2", "Oscillator 3"];

/// One oscillator: waveform, pulse width and tuning, its switches, and its envelope.
fn oscillator_strip(ui: &mut Ui, controls: &Controls, index: usize, oscillator: &OscillatorParams) {
    let waveform: Waveform = oscillator.waveform.value().into();
    let source = [3, 1, 2][index];
    controls
        .section(NAMES[index], Some(&oscillator.enabled))
        .min_size(vec2(OSCILLATORS_WIDTH, STRIP_HEIGHT))
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                dropdown(controls, ui, &oscillator.waveform, "Wave");
                dimmed(ui, !waveform.uses_pulse(), |ui| {
                    controls.knob(ui, &oscillator.pulse_width, "Width", PULSE_WIDTH_HINT);
                });
                let coarse = "Semitones from the note";
                controls.knob(ui, &oscillator.coarse, "Coarse", coarse);
                controls.knob(ui, &oscillator.fine, "Fine", "Cents from the note");
                controls.knob(ui, &oscillator.level, "Level", "Output level");
                fixed_width(ui, TOGGLES, Align::Min, |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    dimmed(ui, !waveform.uses_triangle(), |ui| {
                        let ring = format!("Ring {source}");
                        let hint = format!(
                            "Ring modulation: oscillator {source}'s top bit flips the triangle. \
                             Only waveforms with a triangle change."
                        );
                        controls.toggle(ui, &oscillator.ring, &ring, &hint);
                    });
                    let sync = format!("Sync {source}");
                    let hint =
                        format!("Hard sync: restart with every cycle of oscillator {source}");
                    controls.toggle(ui, &oscillator.sync, &sync, &hint);
                    let filter = "Through the filter, rather than straight to the output";
                    controls.toggle(ui, &oscillator.filtered, "Filter", filter);
                });
                envelope_knobs(ui, controls, &oscillator.envelope, ENVELOPE_HINTS);
            });
        });
}

/// Attack, decay, sustain and release knobs with the curve they make.
fn envelope_knobs(ui: &mut Ui, controls: &Controls, envelope: &EnvelopeParams, hints: [&str; 4]) {
    controls.knob(ui, &envelope.attack, "Attack", hints[0]);
    controls.knob(ui, &envelope.decay, "Decay", hints[1]);
    controls.knob(ui, &envelope.sustain, "Sustain", hints[2]);
    controls.knob(ui, &envelope.release, "Release", hints[3]);
    envelope_preview(ui, envelope.patch());
}

const ENVELOPE_HINTS: [&str; 4] = [
    "Linear rise to full level (the chip's rate table)",
    "Falls to the sustain level, steeply then slower, as on the chip",
    "Level while the key is held, in 16 steps",
    "Falls to silence after the key goes up",
];

/// The envelope's shape: each segment's width grows with the log of its time, so short and
/// long settings both read.
fn envelope_preview(ui: &mut Ui, patch: EnvelopePatch) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        ui.label(RichText::new("Envelope").small().color(palette::TEXT_DIM));
        let (rect, _) = ui.allocate_exact_size(PREVIEW, Sense::hover());
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(3), palette::WELL);
        let area = rect.shrink(4.0);
        let sustain = patch.sustain_counter();
        let segments = [
            (attack_seconds(patch.attack), true),
            (fall_seconds(patch.decay, 255, sustain), true),
            (0.3, true),
            (fall_seconds(patch.release, sustain, 0), false),
        ];
        let span = |seconds: f64| ((1.0 + seconds * 1000.0).log10() / 4.0) as f32 + 0.04;
        let total: f32 = segments.iter().map(|&(seconds, _)| span(seconds)).sum();
        let scale = area.width() / total;
        let mut envelope = Envelope::SILENT;
        envelope.gate_on();
        let mut points = vec![pos2(area.left(), area.bottom())];
        let mut x = area.left();
        for (seconds, gate) in segments {
            if !gate {
                envelope.gate_off();
            }
            const STEPS: usize = 24;
            let width = span(seconds) * scale;
            for step in 1..=STEPS {
                envelope.advance(&patch, CLOCK_HZ * seconds / STEPS as f64);
                let px = x + width * step as f32 / STEPS as f32;
                points.push(pos2(px, area.bottom() - envelope.level() * area.height()));
            }
            x += width;
        }
        painter.line(points, Stroke::new(1.5_f32, palette::ACCENT));
    });
}

/// The filter beside the oscillators: model and modes, cutoff and its modulation, the envelope,
/// and the response. It dims while no oscillator goes through it.
fn filter_section(ui: &mut Ui, controls: &Controls, params: &ChipParams, size: Vec2) {
    let filter = &params.filter;
    let used = params
        .oscillators()
        .iter()
        .any(|oscillator| oscillator.enabled.value() && oscillator.filtered.value());
    controls
        .section("Filter", None)
        .min_size(size)
        .show(ui, |ui| {
            // The section's frame adds its border and margin around the contents on both sides.
            let bottom = ui.min_rect().top() + size.y - 2.0 * (SPACING + 1.0);
            if !used {
                ui.multiply_opacity(DIMMED_OPACITY);
            }
            ui.horizontal_top(|ui| {
                controls
                    .selector(ui, &filter.model, "Chip", false)
                    .on_hover_text(MODEL_HINT);
                ui.add_space(SPACING);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.label(RichText::new("Outputs").small().color(palette::TEXT_DIM));
                    ui.horizontal(|ui| {
                        controls.toggle(ui, &filter.low_pass, "LP", "Low-pass");
                        controls.toggle(ui, &filter.band_pass, "BP", "Band-pass");
                        controls.toggle(ui, &filter.high_pass, "HP", "High-pass; with LP, a notch");
                    });
                });
                ui.add_space(SPACING / 2.0);
                dimmed(ui, filter.lfo_depth.value() == 0.0, |ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 3.0;
                        ui.label(RichText::new("LFO").small().color(palette::TEXT_DIM));
                        controls.toggle(ui, &filter.lfo_sync, "Sync", SYNC_HINT);
                    });
                });
            });
            ui.horizontal_top(|ui| {
                controls.knob(ui, &filter.cutoff, "Cutoff", CUTOFF_HINT);
                let resonance = "A peak at the cutoff, in 16 steps";
                controls.knob(ui, &filter.resonance, "Res", resonance);
                let amount = "How far the envelope moves the cutoff, in register steps";
                controls.knob(ui, &filter.envelope_amount, "Env", amount);
                let depth = "How far the triangle LFO swings the cutoff either way";
                controls.knob(ui, &filter.lfo_depth, "LFO", depth);
                let lfo_unused = filter.lfo_depth.value() == 0.0;
                dimmed(ui, lfo_unused, |ui| {
                    if filter.lfo_sync.value() {
                        let division = "One LFO cycle per division at the host tempo";
                        controls.knob(ui, &filter.lfo_division, "Rate", division);
                    } else {
                        controls.knob(ui, &filter.lfo_rate, "Rate", "LFO cycles per second");
                    }
                });
            });
            let enveloped = filter.envelope_amount.value() != 0.0;
            dimmed(ui, !enveloped, |ui| {
                ui.horizontal_top(|ui| {
                    envelope_knobs(ui, controls, &filter.envelope, FILTER_ENVELOPE_HINTS);
                });
            });
            response_view(ui, filter, used, bottom);
        });
}

const FILTER_ENVELOPE_HINTS: [&str; 4] = [
    "The filter envelope's rise",
    "Its fall to the sustain level",
    "Its level while the key is held",
    "Its fall after the key goes up",
];

/// The response at the cutoff the knob sets, before the envelope and LFO move it, down to
/// `bottom`.
fn response_view(ui: &mut Ui, filter: &FilterParams, used: bool, bottom: f32) {
    let patch = filter.patch();
    let model = patch.model;
    let cutoff_hz = model.cutoff_hz(patch.cutoff);
    let q = model.q(patch.resonance);
    let modes = chip_core::Modes {
        low: patch.low_pass,
        band: patch.band_pass,
        high: patch.high_pass,
    };
    let name = match model {
        Model::Mos6581 => "6581",
        Model::Mos8580 => "8580",
    };
    let caption = if used {
        format!(
            "Cutoff {:.0} is {} on the {name}, before modulation",
            patch.cutoff,
            format_hz(cutoff_hz)
        )
    } else {
        String::from("Off: switch Filter on in an oscillator to send it through")
    };
    ui.label(RichText::new(caption).small().color(palette::TEXT_DIM));
    let size = vec2(ui.available_width(), (bottom - ui.cursor().top()).max(40.0));
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(3), palette::WELL);
    let area = rect.shrink(4.0);
    let x_of = |hz: f32| area.left() + area.width() * (hz / 20.0).log10() / 3.0;
    for hz in [100.0, 1_000.0, 10_000.0] {
        painter.vline(
            x_of(hz),
            area.y_range(),
            Stroke::new(1.0_f32, palette::PANEL),
        );
    }
    let (top_db, span_db) = (12.0, 60.0);
    let y_of = |db: f32| area.top() + (top_db - db) / span_db * area.height();
    let zero = Stroke::new(1.0_f32, palette::PANEL_EDGE);
    painter.hline(area.x_range(), y_of(0.0), zero);
    painter.vline(x_of(cutoff_hz), area.y_range(), zero);
    if modes == chip_core::Modes::default() {
        let text = "No output switched on: filtered oscillators are silent";
        painter.text(
            area.center(),
            egui::Align2::CENTER_CENTER,
            text,
            egui::TextStyle::Small.resolve(ui.style()),
            palette::TEXT_DIM,
        );
        return;
    }
    let points = (0..=96)
        .map(|i| {
            let u = i as f32 / 96.0;
            let hz = 20.0 * 1000f32.powf(u);
            let db = response_db(modes, cutoff_hz, q, hz).clamp(top_db - span_db, top_db);
            pos2(area.left() + u * area.width(), y_of(db))
        })
        .collect();
    painter.line(points, Stroke::new(1.5_f32, palette::ACCENT));
}

/// Play mode with glide, and the arpeggio.
fn play_section(ui: &mut Ui, controls: &Controls, params: &ChipParams) {
    let (play, arpeggio) = (&params.play, &params.arpeggio);
    let mode = play.mode.value();
    controls
        .section("Play", None)
        .min_size(vec2(0.0, LOWER_HEIGHT))
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                controls
                    .selector(ui, &play.mode, "Mode", false)
                    .on_hover_text(MODE_HINT);
                dimmed(ui, mode != PlayModeParam::Mono, |ui| {
                    let glide = "Mono: slide from one note to the next, linear in frequency";
                    controls.knob(ui, &play.glide, "Glide", glide);
                });
            });
            dimmed(ui, mode != PlayModeParam::Arpeggio, |ui| {
                ui.horizontal_top(|ui| {
                    dropdown(controls, ui, &arpeggio.chord, "Arpeggio").on_hover_text(CHORD_HINT);
                    if arpeggio.sync.value() {
                        let division = "Step length at the host tempo";
                        controls.knob(ui, &arpeggio.division, "Step", division);
                    } else {
                        let rate = "Steps per second; 50 is one PAL frame each";
                        controls.knob(ui, &arpeggio.rate, "Rate", rate);
                    }
                    ui.vertical(|ui| {
                        ui.add_space(14.0);
                        controls.toggle(ui, &arpeggio.sync, "Sync", "Follow the host tempo");
                    });
                });
            });
        });
}

/// The player tricks, grouped, under the frame rate they step at.
fn tricks_section(ui: &mut Ui, controls: &Controls, params: &ChipParams) {
    let tricks = &params.tricks;
    let width = ui.available_width() - 120.0 - SPACING;
    controls
        .section("C64 Tricks", None)
        .min_size(vec2(width, LOWER_HEIGHT))
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                group(ui, "Frames", |ui| {
                    controls
                        .selector(ui, &tricks.frame_rate, "Update", false)
                        .on_hover_text(FRAME_HINT);
                });
                let sweeping = tricks.sweep_mode.value() != crate::params::SweepModeParam::Off;
                let sweep_sync = (&tricks.sweep_sync, !sweeping);
                switched_group(ui, controls, "Pulse width sweep", sweep_sync, |ui| {
                    ui.horizontal_top(|ui| {
                        controls
                            .selector(ui, &tricks.sweep_mode, "Shape", false)
                            .on_hover_text(SWEEP_HINT);
                        dimmed(ui, !sweeping, |ui| {
                            if tricks.sweep_sync.value() {
                                let division = "One sweep per division at the host tempo";
                                controls.knob(ui, &tricks.sweep_division, "Rate", division);
                            } else {
                                let rate = "Sweeps per second";
                                controls.knob(ui, &tricks.sweep_rate, "Rate", rate);
                            }
                            let depth = "How much of the width range it covers";
                            controls.knob(ui, &tricks.sweep_depth, "Depth", depth);
                        });
                    });
                });
                let off = tricks.vibrato_depth.value() == 0.0;
                let vibrato_sync = (&tricks.vibrato_sync, off);
                switched_group(ui, controls, "Vibrato", vibrato_sync, |ui| {
                    ui.horizontal_top(|ui| {
                        let depth = "Peak swing in cents; 0 is off";
                        controls.knob(ui, &tricks.vibrato_depth, "Depth", depth);
                        dimmed(ui, off, |ui| {
                            if tricks.vibrato_sync.value() {
                                let division = "One cycle per division at the host tempo";
                                controls.knob(ui, &tricks.vibrato_division, "Rate", division);
                            } else {
                                let rate = "Cycles per second";
                                controls.knob(ui, &tricks.vibrato_rate, "Rate", rate);
                            }
                            let delay = "Wait after the note starts";
                            controls.knob(ui, &tricks.vibrato_delay, "Delay", delay);
                        });
                    });
                });
            });
            ui.horizontal_top(|ui| {
                group(ui, "Slide in", |ui| {
                    ui.horizontal_top(|ui| {
                        let amount = "Start this far from the note and slide to it; 0 is off";
                        controls.knob(ui, &tricks.slide_amount, "From", amount);
                        dimmed(ui, tricks.slide_amount.value() == 0.0, |ui| {
                            controls.knob(ui, &tricks.slide_time, "Time", "Time to arrive");
                        });
                    });
                });
                let drum = tricks.drum.value();
                group(ui, "Attack wave", |ui| {
                    dimmed(ui, drum, |ui| {
                        ui.horizontal_top(|ui| {
                            let off = tricks.attack_frames.value() == 0;
                            dimmed(ui, off, |ui| {
                                dropdown(controls, ui, &tricks.attack_waveform, "Wave");
                            });
                            controls.knob(ui, &tricks.attack_frames, "Frames", ATTACK_HINT);
                        });
                    });
                });
                group(ui, "Drum", |ui| {
                    ui.horizontal_top(|ui| {
                        ui.vertical(|ui| {
                            ui.add_space(14.0);
                            controls.toggle(ui, &tricks.drum, "On", DRUM_HINT);
                        });
                        dimmed(ui, !drum, |ui| {
                            let drop = "Start this far above the note";
                            controls.knob(ui, &tricks.drum_drop, "Drop", drop);
                            let time = "Time to fall to the note, linear in frequency";
                            controls.knob(ui, &tricks.drum_time, "Time", time);
                            let noise = "Frames of noise at the start";
                            controls.knob(ui, &tricks.drum_noise, "Noise", noise);
                        });
                    });
                });
            });
        });
}

fn output_section(ui: &mut Ui, controls: &Controls, params: &ChipParams) {
    let output = &params.output;
    controls
        .section("Output", None)
        .min_size(vec2(ui.available_width(), LOWER_HEIGHT))
        .show(ui, |ui| {
            controls.knob(ui, &output.volume, "Volume", "The chip's master volume");
            let quantize = "Round the volume to the chip's 16 steps: fades come out stepped";
            controls.toggle(ui, &output.quantize, "4-bit", quantize);
            let velocity = "How much velocity sets a note's level; 0 ignores it, as the chip did";
            controls.knob(ui, &output.velocity, "Velocity", velocity);
        });
}

/// A captioned box inside a section.
fn group<R>(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    framed(ui, |ui| {
        ui.label(RichText::new(title).color(palette::TITLE));
        add(ui)
    })
}

/// A [`group`] with a Sync switch beside its title, dimmed with the rest when `dim`.
fn switched_group<R>(
    ui: &mut Ui,
    controls: &Controls,
    title: &str,
    (sync, dim): (&BoolParam, bool),
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    framed(ui, |ui| {
        // Not `horizontal`, whose rows are at least a button tall: the title row keeps the
        // height of a title.
        let row = Layout::left_to_right(Align::Center);
        ui.allocate_ui_with_layout(vec2(ui.available_width(), 0.0), row, |ui| {
            ui.label(RichText::new(title).color(palette::TITLE));
            ui.add_space(SPACING);
            dimmed(ui, dim, |ui| controls.toggle(ui, sync, "Sync", SYNC_HINT));
        });
        add(ui)
    })
}

/// The box a group draws in, its contents top-down.
fn framed<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new()
        .fill(palette::BACKGROUND)
        .stroke(Stroke::new(1.0_f32, palette::PANEL_EDGE))
        .corner_radius(4)
        .inner_margin(6)
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                add(ui)
            })
            .inner
        })
        .inner
}

fn format_hz(hz: f32) -> String {
    if hz < 1000.0 {
        format!("{hz:.0} Hz")
    } else {
        format!("{:.1} kHz", hz / 1000.0)
    }
}

const PULSE_WIDTH_HINT: &str = "12-bit pulse width; only waveforms with a pulse use it";
const MODEL_HINT: &str = "6581: darker curve, milder resonance, saturating. 8580: a clean, \
                          linear 30 Hz – 12 kHz";
const CUTOFF_HINT: &str = "The chip's 11-bit cutoff register, 0–2047; the model maps it to hertz";
const MODE_HINT: &str = "Poly plays up to 8 notes. Mono plays the newest key, legato. Arp \
                         cycles the held keys or a chord";
const CHORD_HINT: &str = "Cycle the held keys from the lowest, or a chord on the newest key";
const FRAME_HINT: &str = "How often the tricks update: once per PAL or NTSC frame, stepped \
                          like a C64 player, or every sample";
const SWEEP_HINT: &str = "LFO: a sine. Up and Down: ramps that wrap around like the 12-bit \
                          register. Bounce: up and back";
const ATTACK_HINT: &str = "Play this waveform for the first frames of every note; 0 is off";
const DRUM_HINT: &str = "Every note starts with noise, then falls fast in pitch";
const SYNC_HINT: &str = "Follow the host tempo: the rate is a note value";

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use chip_core::{Patch, PlayMode};
    use nih_plug::prelude::{ParamPtr, Params};
    use plugin_ui::egui::Rect;
    use plugin_ui::testing::Headless;

    use super::*;

    /// The layouts to look at: the init patch, everything switched on, and the other modes.
    fn layouts() -> Vec<(&'static str, Patch)> {
        let mut busy = Patch::default();
        for oscillator in &mut busy.oscillators {
            oscillator.enabled = true;
            oscillator.filtered = true;
            oscillator.ring = true;
            oscillator.waveform = Waveform::TrianglePulse;
        }
        busy.filter.envelope_amount = 600.0;
        busy.filter.lfo_depth = 200.0;
        busy.filter.band_pass = true;
        busy.tricks.drum.enabled = true;
        busy.tricks.sweep.mode = chip_core::SweepMode::Bounce;
        busy.tricks.vibrato.cents = 30.0;
        busy.filter.lfo_sync = true;
        busy.tricks.sweep.sync = true;
        busy.tricks.vibrato.sync = true;
        busy.play.mode = PlayMode::Mono;
        let mut arpeggio = Patch::default();
        arpeggio.play.mode = PlayMode::Arpeggio;
        arpeggio.play.arpeggio.sync = true;
        let mut silent = Patch::default();
        silent.filter.low_pass = false;
        vec![
            ("default", Patch::default()),
            ("busy", busy),
            ("arpeggio", arpeggio),
            ("no-filter-output", silent),
        ]
    }

    fn bound(params: &ChipParams) -> Vec<ParamPtr> {
        let mut editor = Headless::new(SIZE.0, SIZE.1);
        let mut bound = Vec::new();
        editor.frame(Vec::new(), |ctx, setter| {
            bound = draw(ctx, params, setter).bound
        });
        bound
    }

    /// A parameter's position in the map, comparable across parameter instances.
    fn index_of(params: &ChipParams, ptr: ParamPtr) -> usize {
        params
            .param_map()
            .iter()
            .position(|(_, candidate, _)| *candidate == ptr)
            .expect("a control bound to an unknown parameter")
    }

    /// Every layout binds each parameter to exactly one control, and every layout and factory
    /// preset fills the window without overflowing it.
    #[test]
    fn every_parameter_has_one_control_and_every_layout_fits_the_window() {
        let mut seen = HashSet::new();
        for (name, patch) in layouts() {
            let params = ChipParams::with_defaults(&patch);
            let bound = bound(&params);
            let unique: HashSet<usize> = bound.iter().map(|ptr| index_of(&params, *ptr)).collect();
            assert_eq!(
                unique.len(),
                bound.len(),
                "{name}: a parameter has two controls"
            );
            seen.extend(unique);
        }
        // The free and synced rates (arpeggio, filter LFO, sweep, vibrato) share one knob slot
        // each, so each layout shows one of them.
        let ids = ChipParams::default().param_map();
        let missing: Vec<&str> = (0..ids.len())
            .filter(|index| !seen.contains(index))
            .map(|index| ids[index].0.as_str())
            .collect();
        assert!(missing.is_empty(), "no control for {missing:?}");

        let window = Rect::from_min_size(egui::Pos2::ZERO, vec2(SIZE.0 as f32, SIZE.1 as f32));
        let margin = SPACING;
        let layouts = layouts()
            .into_iter()
            .map(|(name, patch)| (name.to_owned(), ChipParams::with_defaults(&patch)));
        // Every factory preset, its name in the preset bar.
        let presets = crate::presets::factory().into_iter().map(|preset| {
            let params = ChipParams::with_defaults(&crate::presets::patch(&preset));
            params.preset.set(&preset.name, "");
            let stem = preset.name.to_lowercase().replace(' ', "-");
            (format!("preset-{stem}"), params)
        });
        for (name, params) in layouts.chain(presets) {
            let mut editor = Headless::new(SIZE.0, SIZE.1);
            let mut used = Rect::NOTHING;
            let image = editor.render(|ctx, setter| used = draw(ctx, &params, setter).rect);
            if let Ok(directory) = std::env::var("CHIP_SYNTH_SNAPSHOTS") {
                image
                    .write_ppm(format!("{directory}/chip-editor-{name}.ppm"))
                    .unwrap();
            }
            assert!(
                window.shrink(margin - 0.5).contains_rect(used),
                "{name}: {used:?} overflows {window:?}"
            );
            assert!(
                window.right() - used.right() < margin + 2.0,
                "{name}: gap on the right"
            );
            assert!(
                window.bottom() - used.bottom() < margin + 2.0,
                "{name}: gap at the bottom"
            );
        }
    }
}

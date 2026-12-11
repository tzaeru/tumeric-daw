//! The editor: four rows of sections following the sound.
//!
//! ```text
//! | Source: six levels, the wave's shape, the waveform                     | Drive        |
//! | Filters: high-pass, low-pass, the response | Filter envelope | Amp                    |
//! | LFO 1: wave, rate, two routes              | LFO 2                                    |
//! | EQ  | Phantom: amount, speaker, the speaker check, what it adds to E1  | Voice        |
//! ```
//!
//! The speaker check in Phantom is not a parameter: it flips `SubParams::speaker_check`, and every
//! frame drawn tells it the editor is still open.

use std::sync::Arc;

use fm_params::params::VoiceModeParam;
use nih_plug::prelude::{Editor, EnumParam, FloatParam, Param, ParamSetter};
use plugin_ui::controls::{KNOB_DIAMETER, dimmed, fixed_width, knob_height};
use plugin_ui::egui::{
    self, Align, Align2, CornerRadius, Rect, Response, RichText, Sense, Stroke, TextStyle, Ui,
    Vec2, Widget, pos2, vec2,
};
use plugin_ui::envelope::exponential;
use plugin_ui::format::round_to;
use plugin_ui::theme::{SPACING, palette};
use plugin_ui::{Controls, Drawn, PresetBar, Section, Selector, editor};
use sub_core::{Patch, SubOctave, limits, phantom};

use crate::params::{EnvelopeParams, LfoTargetParam, SubParams};
use crate::presets::LIBRARY;
use crate::speaker_check::SpeakerCheck;

/// Editor size in logical pixels.
pub const SIZE: (u32, u32) = (1250, 726);

/// Every knob gets a slot this wide, so knob columns line up across rows and sections.
const SLOT: f32 = 50.0;
/// A section's frame and margins, both sides.
const FRAME: f32 = 2.0 * (SPACING + 1.0);
/// Outer heights of the rows, frames included. The lower rows hold two rows of controls.
const SOURCE_HEIGHT: f32 = 128.0;
const ROW_HEIGHT: f32 = 176.0;
/// Outer widths of the sections that do not fill the rest of their row.
const DRIVE_WIDTH: f32 = FRAME + slots(1) + SPACING + 134.0;
const ENVELOPE_WIDTH: f32 = FRAME + slots(4);
const AMP_WIDTH: f32 = FRAME + slots(5);
const EQ_WIDTH: f32 = FRAME + slots(3);
const VOICE_WIDTH: f32 = FRAME + slots(4);
/// The filters' caption column, which also holds the low-pass's slope.
const SIDE: f32 = 104.0;
/// Drop-down widths: the LFO wave and the route targets.
const WAVE_COMBO: f32 = 84.0;
const TARGET_COMBO: f32 = 100.0;
/// The column beside a depth knob that says what the depth means.
const READOUT_WIDTH: f32 = 70.0;
/// The waveform preview's height under its caption.
const WAVE_HEIGHT: f32 = 66.0;
/// The sample rate the previews are worked out for.
const PREVIEW_RATE: f32 = 48_000.0;
/// The filter response is drawn for C2.
const RESPONSE_KEY: f32 = 36.0;
/// The Phantom chart shows E1.
const PHANTOM_NOTE_HZ: f32 = 41.2;

/// The width of `n` knob slots side by side.
const fn slots(n: usize) -> f32 {
    n as f32 * SLOT + (n - 1) as f32 * SPACING
}

/// The width inside a section `width` wide.
const fn inner(width: f32) -> f32 {
    width - FRAME
}

pub fn create(params: Arc<SubParams>) -> Option<Box<dyn Editor>> {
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
pub fn draw(ctx: &egui::Context, params: &SubParams, setter: &ParamSetter) -> Drawn {
    draw_with(ctx, params, setter, &mut PresetBar::factory_only(&LIBRARY))
}

pub fn draw_with(
    ctx: &egui::Context,
    params: &SubParams,
    setter: &ParamSetter,
    bar: &mut PresetBar,
) -> Drawn {
    params.speaker_check.editor_frame();
    let controls = Controls::new(setter, SLOT);
    let patch = params.patch();
    let rect = egui::CentralPanel::default()
        .show(ctx, |ui| {
            let flow = "Source ▶ Drive ▶ Filters ▶ Amp + Phantom ▶ EQ";
            editor::header(ui, "Tumeric Sub", flow, bar, params, setter);
            ui.horizontal_top(|ui| {
                let source = ui.available_width() - DRIVE_WIDTH - SPACING;
                source_section(ui, &controls, params, &patch, source);
                drive_section(ui, &controls, params, ui.available_width());
            });
            ui.horizontal_top(|ui| {
                let filters = ui.available_width() - ENVELOPE_WIDTH - AMP_WIDTH - 2.0 * SPACING;
                filter_section(ui, &controls, params, &patch, filters);
                filter_envelope_section(ui, &controls, params, ENVELOPE_WIDTH);
                amp_section(ui, &controls, params, ui.available_width());
            });
            ui.horizontal_top(|ui| {
                let half = (ui.available_width() - SPACING) / 2.0;
                lfo_section(ui, &controls, params, &patch, 0, half);
                lfo_section(ui, &controls, params, &patch, 1, ui.available_width());
            });
            ui.horizontal_top(|ui| {
                eq_section(ui, &controls, params, EQ_WIDTH);
                let phantom = ui.available_width() - VOICE_WIDTH - SPACING;
                phantom_section(ui, &controls, params, phantom);
                voice_section(ui, &controls, params, ui.available_width());
            });
            ui.min_rect()
        })
        .inner;
    controls.finish(rect)
}

/// A drop-down list `width` wide.
fn dropdown(
    controls: &Controls,
    ui: &mut Ui,
    param: &impl Param,
    label: &str,
    width: f32,
    hint: &str,
) -> Response {
    controls.bind(param);
    ui.scope(|ui| {
        ui.spacing_mut().combo_width = width;
        ui.add(
            Selector::new(param, controls.setter)
                .label(label)
                .dropdown(),
        )
    })
    .inner
    .on_hover_text(hint)
}

fn section(title: &str, width: f32, height: f32) -> Section<'_> {
    Section::new(title).min_size(vec2(width, height))
}

/// The waves' levels, their shape, and the waveform they make.
fn source_section(ui: &mut Ui, controls: &Controls, params: &SubParams, patch: &Patch, width: f32) {
    let source = &params.source;
    section("Source", width, SOURCE_HEIGHT).show(ui, |ui| {
        ui.set_max_width(inner(width));
        ui.horizontal_top(|ui| {
            controls.knob(ui, &source.sine, "Sine", SINE_HINT);
            controls.knob(ui, &source.triangle, "Triangle", TRIANGLE_HINT);
            controls.knob(ui, &source.saw, "Saw", SAW_HINT);
            controls.knob(ui, &source.square, "Square", SQUARE_HINT);
            controls.knob(ui, &source.noise, "Noise", NOISE_HINT);
            controls.knob(ui, &source.sub, "Sub", SUB_HINT);
            divider(ui);
            dimmed(ui, source.sine.value() == 0.0, |ui| {
                controls.knob(ui, &source.harmonics, "Harmonics", HARMONICS_HINT);
            });
            dimmed(ui, source.square.value() == 0.0, |ui| {
                controls.knob(ui, &source.pulse_width, "Width", WIDTH_HINT);
            });
            controls.knob(ui, &source.detune, "Detune", DETUNE_HINT);
            dimmed(ui, source.sub.value() == 0.0, |ui| {
                controls
                    .selector(ui, &source.sub_octave, "Sub octave", false)
                    .on_hover_text(SUB_OCTAVE_HINT);
            });
            divider(ui);
            waveform_preview(ui, patch);
        });
    });
}

/// Two cycles of the waves' mix without the noise, or four when the sub plays two octaves
/// down, so its own cycle shows whole.
fn waveform_preview(ui: &mut Ui, patch: &Patch) {
    let source = &patch.source;
    let long = source.sub > 0.0 && source.sub_octave == SubOctave::Two;
    let (cycles, caption) = if long {
        (4, "Four cycles: the sub is two octaves down")
    } else {
        (2, "Two cycles of the wave, without the noise")
    };
    let size = vec2(ui.available_width(), WAVE_HEIGHT);
    let points = (2.0 * size.x).max(2.0) as usize;
    let wave = sub_core::waveform(source, cycles, points);
    // Loud mixes shrink to fit; quiet ones stay small.
    let peak = wave
        .iter()
        .fold(1.0f32, |peak, sample| peak.max(sample.abs()));
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        ui.label(RichText::new(caption).small().color(palette::TEXT_DIM));
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(3), palette::WELL);
        let area = rect.shrink(4.0);
        painter.hline(
            area.x_range(),
            area.center().y,
            Stroke::new(1.0_f32, palette::PANEL),
        );
        let last = (wave.len() - 1).max(1) as f32;
        let line = wave
            .iter()
            .enumerate()
            .map(|(i, sample)| {
                pos2(
                    area.left() + area.width() * i as f32 / last,
                    area.center().y - sample / peak * area.height() / 2.0,
                )
            })
            .collect();
        painter.line(line, Stroke::new(1.5_f32, palette::ACCENT));
    });
}

fn drive_section(ui: &mut Ui, controls: &Controls, params: &SubParams, width: f32) {
    let drive = &params.drive;
    section("Drive", width, SOURCE_HEIGHT).show(ui, |ui| {
        ui.set_max_width(inner(width));
        ui.horizontal_top(|ui| {
            controls.knob(ui, &drive.amount, "Amount", DRIVE_HINT);
            dimmed(ui, drive.amount.value() == 0.0, |ui| {
                controls
                    .selector(ui, &drive.curve, "Curve", false)
                    .on_hover_text(CURVE_HINT);
            });
        });
    });
}

/// The high-pass and the low-pass, and their response together.
fn filter_section(ui: &mut Ui, controls: &Controls, params: &SubParams, patch: &Patch, width: f32) {
    let (high, low) = (&params.high_pass, &params.low_pass);
    section("Filters", width, ROW_HEIGHT).show(ui, |ui| {
        ui.set_max_width(inner(width));
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.horizontal_top(|ui| {
                    side(ui, |ui| {
                        ui.label("High-pass").on_hover_text(HIGH_PASS_HINT);
                        let slope = RichText::new("12 dB").small().color(palette::TEXT_DIM);
                        ui.label(slope);
                    });
                    controls.knob(ui, &high.cutoff, "Cutoff", HP_CUTOFF_HINT);
                    controls.knob(ui, &high.resonance, "Resonance", HP_RESONANCE_HINT);
                });
                ui.horizontal_top(|ui| {
                    side(ui, |ui| {
                        ui.label("Low-pass");
                        controls
                            .selector(ui, &low.slope, "", false)
                            .on_hover_text(SLOPE_HINT);
                    });
                    controls.knob(ui, &low.cutoff, "Cutoff", LP_CUTOFF_HINT);
                    controls.knob(ui, &low.resonance, "Resonance", LP_RESONANCE_HINT);
                    controls.knob(ui, &low.key_tracking, "Key", KEY_HINT);
                    controls.knob(ui, &low.envelope_amount, "Env", ENV_HINT);
                    dimmed(ui, low.envelope_amount.value() == 0.0, |ui| {
                        controls.knob(ui, &low.velocity, "Velocity", LP_VELOCITY_HINT);
                    });
                });
            });
            ui.add_space(SPACING);
            response_preview(ui, patch);
        });
    });
}

/// The filters' response at C2, from 20 Hz to 20 kHz on a log axis.
fn response_preview(ui: &mut Ui, patch: &Patch) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        ui.label(
            RichText::new("Response at C2")
                .small()
                .color(palette::TEXT_DIM),
        );
        let height = 2.0 * knob_height(ui) + SPACING - caption_height(ui);
        let size = vec2(ui.available_width(), height);
        response_curve(ui, size, |hz| {
            sub_core::filter_response_db(patch, RESPONSE_KEY, hz, PREVIEW_RATE)
        });
    });
}

fn filter_envelope_section(ui: &mut Ui, controls: &Controls, params: &SubParams, width: f32) {
    let low = &params.low_pass;
    let unused = low.envelope_amount.value() == 0.0;
    section("Filter envelope", width, ROW_HEIGHT).show(ui, |ui| {
        ui.set_max_width(inner(width));
        dimmed(ui, unused, |ui| {
            ui.horizontal_top(|ui| adsr(ui, controls, &low.envelope));
            envelope_preview(ui, inner(width), &low.envelope);
        });
    });
}

fn amp_section(ui: &mut Ui, controls: &Controls, params: &SubParams, width: f32) {
    let amp = &params.amp;
    section("Amp", width, ROW_HEIGHT).show(ui, |ui| {
        ui.set_max_width(inner(width));
        ui.horizontal_top(|ui| {
            adsr(ui, controls, &amp.envelope);
            controls.knob(ui, &amp.velocity, "Velocity", AMP_VELOCITY_HINT);
        });
        envelope_preview(ui, inner(width), &amp.envelope);
    });
}

fn adsr(ui: &mut Ui, controls: &Controls, envelope: &EnvelopeParams) {
    controls.knob(ui, &envelope.attack, "Attack", ATTACK_HINT);
    controls.knob(ui, &envelope.decay, "Decay", DECAY_HINT);
    controls.knob(ui, &envelope.sustain, "Sustain", SUSTAIN_HINT);
    controls.knob(ui, &envelope.release, "Release", RELEASE_HINT);
}

/// The wave, the rate, and two routes, each a target and a depth.
fn lfo_section(
    ui: &mut Ui,
    controls: &Controls,
    params: &SubParams,
    patch: &Patch,
    index: usize,
    width: f32,
) {
    let lfo = params.lfo(index);
    let idle = !patch.lfos[index].is_routed();
    section(["LFO 1", "LFO 2"][index], width, ROW_HEIGHT).show(ui, |ui| {
        ui.set_max_width(inner(width));
        dimmed(ui, idle, |ui| {
            ui.horizontal_top(|ui| {
                dropdown(controls, ui, &lfo.wave, "Wave", WAVE_COMBO, WAVE_HINT);
                if lfo.sync.value() {
                    controls.knob(ui, &lfo.division, "Division", DIVISION_HINT);
                } else {
                    controls.knob(ui, &lfo.rate, "Rate", RATE_HINT);
                }
                ui.vertical(|ui| {
                    ui.add_space(4.0);
                    controls.toggle(ui, &lfo.sync, "Sync", SYNC_HINT);
                    controls.toggle(ui, &lfo.key_sync, "Key sync", KEY_SYNC_HINT);
                });
                controls.knob(ui, &lfo.fade, "Fade", FADE_HINT);
            });
        });
        ui.horizontal_top(|ui| {
            for (slot, (target, depth)) in lfo.routes().into_iter().enumerate() {
                if slot > 0 {
                    ui.add_space(SPACING);
                }
                route(ui, controls, ["Target A", "Target B"][slot], target, depth);
            }
        });
    });
}

fn route(
    ui: &mut Ui,
    controls: &Controls,
    label: &str,
    target: &EnumParam<LfoTargetParam>,
    depth: &FloatParam,
) {
    let off = target.value() == LfoTargetParam::Off;
    dropdown(controls, ui, target, label, TARGET_COMBO, TARGET_HINT);
    dimmed(ui, off, |ui| {
        controls.knob(ui, depth, "Depth", DEPTH_HINT);
        fixed_width(ui, READOUT_WIDTH, Align::Min, |ui| {
            // Level with the knob's cap.
            let small = ui.text_style_height(&TextStyle::Small);
            let body = ui.text_style_height(&TextStyle::Body);
            ui.add_space(small + 3.0 + (KNOB_DIAMETER - body) / 2.0);
            let text = depth_readout(target.value(), depth.value());
            ui.label(RichText::new(text).color(palette::TEXT_DIM))
                .on_hover_text(READOUT_HINT);
        });
    });
}

/// What a depth means in its target's unit: "±60 ct", "±1.20 oct", "to 40 %".
fn depth_readout(target: LfoTargetParam, depth: f32) -> String {
    let amount = depth.abs();
    let percent = |fraction: f32| format!("±{:.0} %", round_to(fraction * 100.0, 0));
    match target {
        LfoTargetParam::Off => String::new(),
        LfoTargetParam::Pitch => {
            let semitones = amount * limits::LFO_PITCH_SEMITONES;
            if round_to(semitones, 2) < 1.0 {
                format!("±{:.0} ct", round_to(semitones * 100.0, 0))
            } else {
                format!("±{:.1} st", round_to(semitones, 1))
            }
        }
        LfoTargetParam::Cutoff => format!(
            "±{:.2} oct",
            round_to(amount * limits::LFO_CUTOFF_OCTAVES, 2)
        ),
        // At the LFO's peak the level is full, at its trough down by the depth.
        LfoTargetParam::Level => format!("to {:.0} %", round_to((1.0 - amount) * 100.0, 0)),
        LfoTargetParam::Pan => percent(amount),
        LfoTargetParam::PulseWidth => percent(amount * limits::LFO_PULSE_WIDTH),
        LfoTargetParam::Harmonics | LfoTargetParam::Noise => percent(amount),
    }
}

/// Gains on top, their frequencies underneath.
fn eq_section(ui: &mut Ui, controls: &Controls, params: &SubParams, width: f32) {
    let eq = &params.eq;
    section("EQ", width, ROW_HEIGHT).show(ui, |ui| {
        ui.set_max_width(inner(width));
        ui.horizontal_top(|ui| {
            controls.knob(ui, &eq.low_db, "Low", EQ_LOW_HINT);
            controls.knob(ui, &eq.mid_db, "Mid", EQ_MID_HINT);
            controls.knob(ui, &eq.high_db, "High", EQ_HIGH_HINT);
        });
        ui.horizontal_top(|ui| {
            for (gain, hz, label, hint) in [
                (&eq.low_db, &eq.low_hz, "Low Hz", EQ_LOW_HZ_HINT),
                (&eq.mid_db, &eq.mid_hz, "Mid Hz", EQ_MID_HZ_HINT),
                (&eq.high_db, &eq.high_hz, "High Hz", EQ_HIGH_HZ_HINT),
            ] {
                dimmed(ui, gain.value() == 0.0, |ui| {
                    controls.knob(ui, hz, label, hint);
                });
            }
        });
    });
}

/// The amount, the speaker, the speaker check, and the harmonics Phantom adds to E1.
fn phantom_section(ui: &mut Ui, controls: &Controls, params: &SubParams, width: f32) {
    let phantom = &params.phantom;
    let off = phantom.amount.value() == 0.0;
    let checking = params.speaker_check.is_on();
    section("Phantom", width, ROW_HEIGHT).show(ui, |ui| {
        ui.set_max_width(inner(width));
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.horizontal_top(|ui| {
                    controls.knob(ui, &phantom.amount, "Amount", PHANTOM_HINT);
                    // The speaker check listens through the speaker even with Phantom off.
                    dimmed(ui, off && !checking, |ui| {
                        controls.knob(ui, &phantom.speaker_hz, "Speaker", SPEAKER_HINT);
                    });
                });
                ui.add_space(4.0);
                ui.add(FlagToggle::new(&params.speaker_check, "Speaker check"))
                    .on_hover_text(SPEAKER_CHECK_HINT);
            });
            ui.add_space(SPACING);
            dimmed(ui, off, |ui| {
                phantom_preview(ui, phantom.speaker_hz.value())
            });
        });
    });
}

/// Which notes Phantom lifts, and the harmonics it adds to E1 as bars on a log-frequency axis
/// from 25 Hz to 2.5 kHz, with the band the speaker plays shaded.
fn phantom_preview(ui: &mut Ui, speaker_hz: f32) {
    const LOW_HZ: f32 = 25.0;
    const DECADES: f32 = 2.0;
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        let caption = RichText::new(lift_text(speaker_hz))
            .small()
            .color(palette::TEXT_DIM);
        ui.label(caption);
        let height = 2.0 * knob_height(ui) + SPACING - caption_height(ui);
        let size = vec2(ui.available_width(), height);
        let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
        response.on_hover_text(PHANTOM_CHART_HINT);
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(3), palette::WELL);
        let area = rect.shrink(4.0);
        let x_of = |hz: f32| area.left() + area.width() * (hz / LOW_HZ).log10() / DECADES;
        let font = TextStyle::Small.resolve(ui.style());

        // What the speaker plays, a shade lighter than what it loses.
        let speaker_x = x_of(speaker_hz);
        let band = Rect::from_x_y_ranges(speaker_x..=rect.right(), rect.y_range());
        let corners = CornerRadius {
            ne: 3,
            se: 3,
            ..CornerRadius::ZERO
        };
        painter.rect_filled(band, corners, palette::BACKGROUND);
        painter.vline(
            speaker_x,
            rect.y_range(),
            Stroke::new(1.0_f32, palette::PANEL_EDGE),
        );
        painter.rect_stroke(
            rect,
            CornerRadius::same(3),
            Stroke::new(1.0_f32, palette::PANEL_EDGE),
            egui::StrokeKind::Inside,
        );
        for hz in [100.0, 1_000.0] {
            painter.vline(
                x_of(hz),
                (area.bottom() - 3.0)..=area.bottom(),
                Stroke::new(1.0_f32, palette::PANEL_EDGE),
            );
        }
        painter.text(
            pos2(speaker_x + 4.0, area.top()),
            Align2::LEFT_TOP,
            format!("Speaker from {speaker_hz:.0} Hz"),
            font.clone(),
            palette::TEXT_DIM,
        );

        // The note, which the speaker loses, and the harmonics that carry it instead.
        let note_x = x_of(PHANTOM_NOTE_HZ);
        painter.line_segment(
            [pos2(note_x, area.bottom()), pos2(note_x, area.top() + 14.0)],
            Stroke::new(2.0_f32, palette::OFF),
        );
        painter.text(
            pos2(note_x + 4.0, area.top()),
            Align2::LEFT_TOP,
            "E1 and what Phantom adds",
            font,
            palette::TEXT_DIM,
        );
        let weights = phantom::weights(PHANTOM_NOTE_HZ, speaker_hz, PREVIEW_RATE);
        let loudest = weights.iter().copied().fold(1e-6, f32::max);
        let tallest = area.height() - 14.0;
        for (n, &weight) in weights.iter().enumerate().skip(2) {
            if weight <= 0.0 {
                continue;
            }
            let x = x_of(n as f32 * PHANTOM_NOTE_HZ);
            let y = area.bottom() - weight / loudest * tallest;
            painter.line_segment(
                [pos2(x, area.bottom()), pos2(x, y)],
                Stroke::new(2.0_f32, palette::ACCENT),
            );
        }
    });
}

/// "Full lift from F#2 down, half at F#3, none from F#4 up": Phantom gives back what the
/// speaker takes, nearly all of the fundamental's energy an octave below its frequency, half at
/// it, and nothing from twice it up.
fn lift_text(speaker_hz: f32) -> String {
    let full = key_of(speaker_hz / 2.0).round() as i32;
    let half = key_of(speaker_hz).round() as i32;
    let none = (key_of(2.0 * speaker_hz) - 1e-3).ceil() as i32;
    format!(
        "Full lift from {} down, half at {}, none from {} up",
        note_name(full),
        note_name(half),
        note_name(none)
    )
}

fn voice_section(ui: &mut Ui, controls: &Controls, params: &SubParams, width: f32) {
    let voice = &params.voice;
    section("Voice", width, ROW_HEIGHT).show(ui, |ui| {
        ui.set_max_width(inner(width));
        controls
            .selector(ui, &voice.mode, "Mode", false)
            .on_hover_text(MODE_HINT);
        ui.horizontal_top(|ui| {
            dimmed(ui, voice.mode.value() == VoiceModeParam::Poly, |ui| {
                controls.knob(ui, &voice.glide, "Glide", GLIDE_HINT);
            });
            controls.knob(ui, &voice.octave, "Octave", OCTAVE_HINT);
            controls.knob(ui, &voice.bend_range, "Bend", BEND_HINT);
            controls.knob(ui, &params.output.level, "Level", LEVEL_HINT);
        });
    });
}

/// An on/off switch painted like plugin_ui's `Toggle`, bound to the speaker check, which is not a
/// parameter: no automation, nothing saved.
struct FlagToggle<'a> {
    flag: &'a SpeakerCheck,
    label: &'a str,
}

impl<'a> FlagToggle<'a> {
    fn new(flag: &'a SpeakerCheck, label: &'a str) -> Self {
        Self { flag, label }
    }
}

impl Widget for FlagToggle<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        const TRACK: Vec2 = vec2(26.0, 14.0);
        const LABEL_GAP: f32 = 5.0;
        let font = TextStyle::Body.resolve(ui.style());
        let galley = ui
            .painter()
            .layout_no_wrap(self.label.to_owned(), font, palette::TEXT);
        let size = vec2(
            TRACK.x + LABEL_GAP + galley.size().x,
            galley.size().y.max(TRACK.y),
        );
        let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
        if response.clicked() {
            self.flag.set(!self.flag.is_on());
            response.mark_changed();
        }
        if ui.is_rect_visible(rect) {
            let on = self.flag.is_on();
            let painter = ui.painter();
            let track =
                Rect::from_min_size(pos2(rect.left(), rect.center().y - TRACK.y / 2.0), TRACK);
            let edge = if response.hovered() {
                palette::ACCENT_BRIGHT
            } else {
                palette::CONTROL_EDGE
            };
            painter.rect(
                track,
                TRACK.y / 2.0,
                palette::WELL,
                Stroke::new(1.0_f32, edge),
                egui::StrokeKind::Inside,
            );
            let thumb_x = if on {
                track.right() - TRACK.y / 2.0
            } else {
                track.left() + TRACK.y / 2.0
            };
            let thumb = if on { palette::ACCENT } else { palette::OFF };
            painter.circle_filled(pos2(thumb_x, track.center().y), TRACK.y / 2.0 - 3.0, thumb);
            let text = if on { palette::TEXT } else { palette::TEXT_DIM };
            let anchor = Align2::LEFT_CENTER.anchor_size(
                pos2(track.right() + LABEL_GAP, rect.center().y),
                galley.size(),
            );
            painter.galley(anchor.min, galley, text);
        }
        response
    }
}

/// The outline of an envelope with these times and sustain. Times are drawn on a log scale so
/// 2 ms and 5 s both read.
fn envelope_preview(ui: &mut Ui, width: f32, envelope: &EnvelopeParams) {
    let height = knob_height(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(3), palette::WELL);

    let area = rect.shrink(4.0);
    let span = |ms: f32| (1.0 + ms).log10() / 4.0; // 10 s is one unit
    let [attack, decay, release] =
        [&envelope.attack, &envelope.decay, &envelope.release].map(|param| span(param.value()));
    let sustain = envelope.sustain.value();
    let segments = [attack, decay, 0.6, release];
    let scale = area.width() / segments.iter().sum::<f32>().max(1.6);
    let point = |x: f32, level: f32| {
        pos2(
            area.left() + x * scale,
            area.bottom() - level * area.height(),
        )
    };

    let mut points = vec![point(0.0, 0.0)];
    let mut x = segments[0];
    points.push(point(x, 1.0));
    points.extend(exponential(1.0, sustain, x, segments[1]).map(|(x, y)| point(x, y)));
    x += segments[1] + segments[2];
    points.push(point(x, sustain));
    points.extend(exponential(sustain, 0.0, x, segments[3]).map(|(x, y)| point(x, y)));
    painter.line(points, Stroke::new(1.5_f32, palette::ACCENT));
}

/// A response from +24 dB down to -48 dB, 20 Hz to 20 kHz on a log axis, over grid lines at
/// 100 Hz, 1 kHz, 10 kHz and 0 dB.
fn response_curve(ui: &mut Ui, size: Vec2, response_db: impl Fn(f32) -> f32) {
    const TOP_DB: f32 = 24.0;
    const SPAN_DB: f32 = 72.0;
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(3), palette::WELL);
    let area = rect.shrink(4.0);
    for hz in [100.0, 1_000.0, 10_000.0] {
        let x = area.left() + area.width() * (hz / 20.0f32).log10() / 3.0;
        painter.vline(x, area.y_range(), Stroke::new(1.0_f32, palette::PANEL));
    }
    let y_of = |db: f32| area.top() + (TOP_DB - db) / SPAN_DB * area.height();
    painter.hline(
        area.x_range(),
        y_of(0.0),
        Stroke::new(1.0_f32, palette::PANEL_EDGE),
    );
    let points = (0..=96)
        .map(|i| {
            let u = i as f32 / 96.0;
            let db = response_db(20.0 * 1000f32.powf(u)).clamp(TOP_DB - SPAN_DB, TOP_DB);
            pos2(area.left() + u * area.width(), y_of(db))
        })
        .collect();
    painter.line(points, Stroke::new(1.5_f32, palette::ACCENT));
}

/// A thin vertical rule between groups of controls, as tall as a knob.
fn divider(ui: &mut Ui) {
    let height = knob_height(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(1.0, height), Sense::hover());
    ui.painter().vline(
        rect.center().x,
        rect.y_range(),
        Stroke::new(1.0_f32, palette::PANEL_EDGE),
    );
}

/// The filters' caption column.
fn side(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    fixed_width(ui, SIDE, Align::Min, |ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        ui.add_space(4.0);
        add(ui)
    });
}

/// A small caption and the gap under it.
fn caption_height(ui: &Ui) -> f32 {
    ui.text_style_height(&TextStyle::Small) + 3.0
}

/// The MIDI key, fractional, of a frequency.
fn key_of(hz: f32) -> f32 {
    69.0 + 12.0 * (hz / 440.0).log2()
}

/// "G3", "F#2".
fn note_name(key: i32) -> String {
    // egui's default fonts have no ♯ or ♭.
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    format!(
        "{}{}",
        NAMES[key.rem_euclid(12) as usize],
        key.div_euclid(12) - 1
    )
}

const SINE_HINT: &str = "A sine: the fundamental alone, or with overtones from Harmonics";
const TRIANGLE_HINT: &str = "A triangle: soft odd harmonics";
const SAW_HINT: &str = "A saw: every harmonic, bright and full";
const SQUARE_HINT: &str = "A square, or a narrower pulse with Width: hollow odd harmonics";
const NOISE_HINT: &str = "Soft pink noise, for breath and texture";
const SUB_HINT: &str = "A sine one or two octaves below the note, in the centre";
const HARMONICS_HINT: &str = "The sine's overtones: from a pure sine to brighter than a saw, \
                              at the same loudness";
const WIDTH_HINT: &str = "The square's pulse width: 50 % is a square, narrower is thinner and \
                          more nasal";
const DETUNE_HINT: &str = "Plays the waves twice, this many cents apart and spread in stereo; 0 \
                           plays one. The sub and the noise stay single";
const SUB_OCTAVE_HINT: &str = "How far below the note the sub plays";
const DRIVE_HINT: &str = "Saturation for each voice, before the filters; 0 is clean";
const CURVE_HINT: &str = "Soft: smooth, odd harmonics. Warm: even harmonics, like a tube. \
                          Fold: folds the wave back on itself, for textures";
const HIGH_PASS_HINT: &str = "A resonant 12 dB high-pass before the low-pass";
const HP_CUTOFF_HINT: &str = "The high-pass cutoff: at 10 Hz it only blocks rumble and DC";
const HP_RESONANCE_HINT: &str = "A peak at the high-pass cutoff";
const SLOPE_HINT: &str = "How steeply the low-pass falls: 12 dB per octave is gentle, 24 dB \
                          darker and rounder";
const LP_CUTOFF_HINT: &str = "The low-pass cutoff at C4, before key tracking, the envelope and \
                              the LFOs";
const LP_RESONANCE_HINT: &str = "A peak at the low-pass cutoff, up to close to self-oscillation";
const KEY_HINT: &str = "How far the cutoff follows the note: at 100 % an octave for every \
                        octave away from C4";
const ENV_HINT: &str = "How far the filter envelope moves the cutoff at its peak, in octaves; \
                        negative closes it";
const LP_VELOCITY_HINT: &str = "How much velocity scales the envelope's depth; 0 ignores \
                                velocity";
const ATTACK_HINT: &str = "Time to rise to the peak";
const DECAY_HINT: &str = "Time to fall to the sustain level";
const SUSTAIN_HINT: &str = "The level held while the key is down";
const RELEASE_HINT: &str = "Time to fade out after the key goes up";
const AMP_VELOCITY_HINT: &str = "How much velocity sets the level: at 100 % half velocity is \
                                 half as loud; 0 ignores velocity";
const WAVE_HINT: &str = "Sine, triangle, a falling saw, square, random steps, or Drift: a \
                         smooth random wander";
const RATE_HINT: &str = "Cycles per second";
const DIVISION_HINT: &str = "Cycle length at the host tempo";
const SYNC_HINT: &str = "Follow the host tempo";
const KEY_SYNC_HINT: &str = "On: every note runs its own LFO from the start of its cycle. Off: \
                             all notes share one free-running LFO";
const FADE_HINT: &str = "After a note starts, the depth fades in over this time: it mostly \
                         waits, then grows";
const TARGET_HINT: &str = "What this route moves: pitch, the low-pass cutoff, the level, pan, \
                           the square's pulse width, the sine's harmonics or the noise";
const DEPTH_HINT: &str = "How far the route moves its target either way; negative turns the \
                          LFO upside down";
const READOUT_HINT: &str = "What the depth means in the target's own unit";
const EQ_LOW_HINT: &str = "Low shelf: boost or cut below Low Hz";
const EQ_LOW_HZ_HINT: &str = "Where the low shelf starts";
const EQ_MID_HINT: &str = "A gentle bell around Mid Hz";
const EQ_MID_HZ_HINT: &str = "The bell's centre";
const EQ_HIGH_HINT: &str = "High shelf: boost or cut above High Hz";
const EQ_HIGH_HZ_HINT: &str = "Where the high shelf starts";
const PHANTOM_HINT: &str = "Keeps low notes heard on small speakers: adds each note's harmonics \
                            where the speaker plays, carrying the energy the speaker takes from \
                            the fundamental. At 100 % it gives all of it back";
const SPEAKER_HINT: &str = "The lowest frequency of the smallest speaker you aim at: about \
                            150-250 Hz for a laptop, higher for a phone. Notes below twice it \
                            are lifted, the lower the more";
const PHANTOM_CHART_HINT: &str = "The harmonics Phantom adds to E1 (41 Hz), on a log axis from \
                                  25 Hz to 2.5 kHz: small speakers cannot play the note itself, \
                                  only the shaded band";
const SPEAKER_CHECK_HINT: &str = "Listen through a small speaker: cuts everything below Speaker. \
                                  For checking only; never saved";
const MODE_HINT: &str = "Mono and Legato play one note at a time, the newest held key; Legato \
                         glides without restarting the envelopes";
const GLIDE_HINT: &str = "Mono and Legato: time to slide from one note to the next";
const OCTAVE_HINT: &str = "Moves the whole keyboard up or down by octaves";
const BEND_HINT: &str = "How far the pitch wheel bends, either way";
const LEVEL_HINT: &str = "The instrument's output level";

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use nih_plug::prelude::{ParamPtr, Params};
    use plugin_ui::testing::Headless;
    use sub_core::{DriveCurve, LfoRoute, LfoTarget, VoiceMode};

    use super::*;

    /// The layouts to look at: the init patch, everything switched on, and the other modes.
    fn layouts() -> Vec<(&'static str, SubParams)> {
        let mut busy = Patch::default();
        let source = &mut busy.source;
        (source.sine, source.triangle, source.square) = (0.8, 0.5, 0.6);
        (source.noise, source.sub) = (0.2, 0.7);
        source.sub_octave = SubOctave::Two;
        source.pulse_width = 0.25;
        source.detune_cents = 12.0;
        busy.drive.amount = 0.5;
        busy.drive.curve = DriveCurve::Fold;
        busy.high_pass.cutoff_hz = 60.0;
        busy.high_pass.resonance = 0.5;
        busy.low_pass.envelope_octaves = 3.0;
        busy.low_pass.velocity = 0.5;
        busy.low_pass.resonance = 0.8;
        busy.lfos[0].routes = [
            LfoRoute {
                target: LfoTarget::Pitch,
                depth: 0.05,
            },
            LfoRoute {
                target: LfoTarget::Cutoff,
                depth: -0.3,
            },
        ];
        busy.lfos[1].sync = true;
        busy.lfos[1].routes = [
            LfoRoute {
                target: LfoTarget::Level,
                depth: 0.6,
            },
            LfoRoute {
                target: LfoTarget::PulseWidth,
                depth: -0.2,
            },
        ];
        busy.eq.low_db = 3.0;
        busy.eq.mid_db = -2.0;
        busy.eq.high_db = 1.5;
        busy.phantom.amount = 0.8;
        busy.voice.mode = VoiceMode::Legato;
        busy.voice.glide = 0.08;

        let mut synced = Patch::default();
        synced.source.saw = 0.0;
        synced.lfos[0].sync = true;
        synced.lfos[0].routes = [
            LfoRoute {
                target: LfoTarget::Pan,
                depth: 0.5,
            },
            LfoRoute {
                target: LfoTarget::Harmonics,
                depth: 0.25,
            },
        ];
        synced.lfos[1].routes[1] = LfoRoute {
            target: LfoTarget::Noise,
            depth: -1.0,
        };
        synced.phantom.speaker_hz = limits::SPEAKER_HZ.max;
        synced.voice.mode = VoiceMode::Mono;
        let checking = SubParams::with_defaults(&synced);
        checking.speaker_check.set(true);

        vec![
            ("default", SubParams::default()),
            ("busy", SubParams::with_defaults(&busy)),
            ("synced", checking),
        ]
    }

    /// A parameter's position in the map, comparable across parameter instances.
    fn index_of(params: &SubParams, ptr: ParamPtr) -> usize {
        params
            .param_map()
            .iter()
            .position(|(_, candidate, _)| *candidate == ptr)
            .expect("a control bound to an unknown parameter")
    }

    /// Every layout, and every factory preset showing its name, fills the window with one
    /// control per parameter it shows, and together they show every parameter.
    #[test]
    fn contents_fit_the_window_with_one_control_per_parameter() {
        let window = Rect::from_min_size(egui::Pos2::ZERO, vec2(SIZE.0 as f32, SIZE.1 as f32));
        let margin = SPACING;
        let layouts = layouts()
            .into_iter()
            .map(|(name, params)| (name.to_owned(), params));
        let presets = crate::presets::factory().into_iter().map(|preset| {
            let params = SubParams::with_defaults(&crate::presets::patch(&preset));
            params.preset.set(&preset.name, "");
            let stem = preset.name.to_lowercase().replace(' ', "-");
            (format!("preset-{stem}"), params)
        });
        let mut seen = HashSet::new();
        for (name, params) in layouts.chain(presets) {
            let mut editor = Headless::new(SIZE.0, SIZE.1);
            let (mut used, mut bound) = (Rect::NOTHING, Vec::new());
            let image = editor.render(|ctx, setter| {
                let drawn = draw(ctx, &params, setter);
                (used, bound) = (drawn.rect, drawn.bound);
            });
            if let Ok(directory) = std::env::var("SUB_SYNTH_SNAPSHOTS") {
                image
                    .write_ppm(format!("{directory}/sub-editor-{name}.ppm"))
                    .unwrap();
            }
            let unique: HashSet<usize> = bound.iter().map(|ptr| index_of(&params, *ptr)).collect();
            assert_eq!(
                unique.len(),
                bound.len(),
                "{name}: a parameter has two controls"
            );
            seen.extend(unique);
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
        // An LFO's Rate and Division share one knob slot, so each layout shows one of them.
        let ids = SubParams::default().param_map();
        let missing: Vec<&str> = (0..ids.len())
            .filter(|index| !seen.contains(index))
            .map(|index| ids[index].0.as_str())
            .collect();
        assert!(missing.is_empty(), "no control for {missing:?}");
    }
}

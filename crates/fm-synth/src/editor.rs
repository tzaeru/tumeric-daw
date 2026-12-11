//! The editor: the preset bar, one row per chain (`| Chain | Carrier 1 ◀ A1 ◀ B1 |`) with the
//! mixer beside both rows, and a voice row underneath (voice mode, pitch envelope, LFO and the
//! voice filter, two rows of controls each). Each carrier and each A has a small input box
//! under it that picks its sources (either chain), combines two of them and sets the depths.
//! Curves run from every source to each box that takes it; modulation flows right to left.

use std::sync::Arc;

use fm_core::{InputMode, Reach};
use nih_plug::prelude::{BoolParam, Editor, Enum, EnumParam, ParamSetter};
use plugin_ui::controls::{dimmed, dimmed_if, fixed_width, knob_height};
use plugin_ui::egui::{
    self, Align, Color32, CornerRadius, Frame, Layout, Pos2, Rect, RichText, Sense, Shape, Stroke,
    Ui, Vec2, epaint::CubicBezierShape, pos2, vec2,
};
use plugin_ui::theme::{DIMMED_OPACITY, SPACING, palette};
use plugin_ui::{Controls, Drawn, PresetBar, editor, envelope};

use crate::params::{
    FilterParams, FmParams, InputMixParams, OperatorParams, PitchModeParam, VoiceModeParam,
};
use crate::presets;

pub use fm_params::EDITOR_SIZE as SIZE;

/// Every knob gets a slot this wide, so knob columns line up across rows and sections.
const SLOT: f32 = 48.0;
/// Width of the selector / caption column on the left of each operator row.
const SIDE: f32 = 92.0;
/// Space for the routing curves between operator columns, on top of the usual gaps.
const ROUTE_GAP: f32 = 56.0;
/// Outer sizes, frame included (see plugin-ui's grid recipe). Operator rows hold the side
/// column and five knob slots.
const OPERATOR: Vec2 = vec2(
    2.0 * (SPACING + 1.0) + SIDE + SPACING + 5.0 * SLOT + 4.0 * SPACING,
    246.0,
);
const INPUT: Vec2 = vec2(OPERATOR.x, 110.0);
const ROW_HEIGHT: f32 = OPERATOR.y + SPACING + INPUT.y;
const STRIP: Vec2 = vec2(104.0, ROW_HEIGHT);
const MIXER_WIDTH: f32 = 4.0 * SLOT + 3.0 * SPACING + 2.0 * (SPACING + 1.0);
const EQ_CURVE_HEIGHT: f32 = 56.0;
/// The voice row's sections: a title and two rows of knobs.
const VOICE_HEIGHT: f32 = 170.0;

const CHAINS: [&str; 2] = ["Chain 1", "Chain 2"];
const CARRIERS: [&str; 2] = ["Carrier 1", "Carrier 2"];
const AS: [&str; 2] = ["A1", "A2"];
const BS: [&str; 2] = ["B1", "B2"];

/// Inner width of a section of the given outer width.
const fn inner(outer: f32) -> f32 {
    outer - 2.0 * (SPACING + 1.0)
}

pub fn create(params: Arc<FmParams>) -> Option<Box<dyn Editor>> {
    editor::create(
        params.editor_state.egui_state(),
        PresetBar::new(&presets::LIBRARY),
        move |ctx, setter, bar| {
            draw_with(ctx, &params, setter, bar);
        },
    )
}

/// Draws the editor with the factory presets only, touching no files.
pub fn draw(ctx: &egui::Context, params: &FmParams, setter: &ParamSetter) -> Drawn {
    draw_with(
        ctx,
        params,
        setter,
        &mut PresetBar::factory_only(&presets::LIBRARY),
    )
}

pub fn draw_with(
    ctx: &egui::Context,
    params: &FmParams,
    setter: &ParamSetter,
    bar: &mut PresetBar,
) -> Drawn {
    let controls = Controls::new(setter, SLOT);
    let reach = params.patch().routing().reach();
    let rect = egui::CentralPanel::default()
        .show(ctx, |ui| {
            let flow = "Modulation flows right to left: B ▶ A ▶ Carrier ▶ Filter ▶ Mixer";
            editor::header(ui, "Tumeric FM", flow, bar, params, setter);
            ui.horizontal_top(|ui| {
                let rows = ui
                    .vertical(|ui| [0, 1].map(|i| chain_row(ui, &controls, params, i, &reach)))
                    .inner;
                routes(ui, params, &reach, &rows);
                mixer(ui, &controls, params, rows.map(|row| row.rect));
            });
            voice_row(ui, &controls, params);
            ui.min_rect()
        })
        .inner;
    controls.finish(rect)
}

/// Where a chain row's parts landed, for the routing curves and the mixer.
#[derive(Clone, Copy)]
struct RowLayout {
    rect: Rect,
    carrier_input: Rect,
    a: Rect,
    a_input: Rect,
    b: Rect,
}

/// One chain: its strip, then Carrier, A and B with the carrier's and A's input boxes.
fn chain_row(
    ui: &mut Ui,
    controls: &Controls,
    params: &FmParams,
    index: usize,
    reach: &Reach,
) -> RowLayout {
    let chain = params.chain(index);
    let row = ui.horizontal_top(|ui| {
        controls
            .section(CHAINS[index], Some(&chain.enabled))
            .min_size(STRIP)
            .show(ui, |ui| {
                let width = inner(STRIP.x);
                let transpose = "Shifts all three operators of this chain in semitones";
                controls.knob_in(ui, width, &chain.transpose, "Transpose", transpose);
                let fine = "Shifts all three operators of this chain in cents";
                controls.knob_in(ui, width, &chain.fine_tune, "Fine", fine);
                let note = format!(
                    "Off silences Carrier {}; its A and B still run if the other chain \
                     takes them.",
                    index + 1
                );
                fixed_width(ui, width, Align::Min, |ui| {
                    let text = RichText::new(note).small().color(palette::TEXT_DIM);
                    ui.add(egui::Label::new(text).wrap());
                });
            });

        let carrier_input = params.carrier_input(index);
        let (_, carrier_box) = column(ui, !reach.carriers[index], |ui| {
            let section = operator_section(ui, controls, CARRIERS[index], None, &chain.carrier);
            let input = input_box(
                ui,
                controls,
                carrier_input.sources(),
                AS,
                &carrier_input.mode,
                &carrier_input.mix,
                CARRIERS[index],
                true,
            );
            (section, input)
        });
        route_gap(ui);

        let a_input = params.a_input(index);
        let a_on = chain.mod_a.enabled.value();
        let a_unused = a_on && !reach.a[index];
        let (a, a_box) = column(ui, a_unused, |ui| {
            let section = operator_section(
                ui,
                controls,
                AS[index],
                Some(&chain.mod_a.enabled),
                &chain.mod_a.operator,
            );
            let input = input_box(
                ui,
                controls,
                a_input.sources(),
                BS,
                &a_input.mode,
                &a_input.mix,
                AS[index],
                a_on,
            );
            (section, input)
        });
        route_gap(ui);

        let b_unused = chain.mod_b.enabled.value() && !reach.b[index];
        let b = column(ui, b_unused, |ui| {
            let section = operator_section(
                ui,
                controls,
                BS[index],
                Some(&chain.mod_b.enabled),
                &chain.mod_b.operator,
            );
            b_note(ui, index);
            section
        });
        RowLayout {
            rect: Rect::NOTHING,
            carrier_input: carrier_box,
            a,
            a_input: a_box,
            b,
        }
    });
    RowLayout {
        rect: row.response.rect,
        ..row.inner
    }
}

/// An operator column, dimmed as a whole when it contributes nothing.
fn column<R>(ui: &mut Ui, unused: bool, add: impl FnOnce(&mut Ui) -> R) -> R {
    dimmed(ui, unused, |ui| ui.vertical(add).inner)
}

/// An operator's own controls: oscillator, pitch and envelope rows.
fn operator_section(
    ui: &mut Ui,
    controls: &Controls,
    title: &'static str,
    switch: Option<&BoolParam>,
    operator: &OperatorParams,
) -> Rect {
    controls
        .section(title, switch)
        .min_size(OPERATOR)
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                side(ui, |ui| {
                    ui.spacing_mut().combo_width = SIDE;
                    controls.selector(ui, &operator.waveform, "Wave", true);
                });
                controls.knob(ui, &operator.shape, "Shape", SHAPE_HINT);
                controls.knob(ui, &operator.feedback, "Feedback", FEEDBACK_HINT);
                controls.knob(ui, &operator.level, "Level", "Output level");
                controls.knob(ui, &operator.velocity, "Velocity", VELOCITY_HINT);
                controls.knob(ui, &operator.key_level, "Key Lvl", KEY_LEVEL_HINT);
            });

            let fixed = operator.pitch_mode.value() == PitchModeParam::Fixed;
            ui.horizontal_top(|ui| {
                side(ui, |ui| {
                    controls.selector(ui, &operator.pitch_mode, "Pitch", false);
                });
                dimmed_if(ui, fixed, |ui| {
                    let ratio = "Multiple of the note frequency";
                    controls.knob(ui, &operator.coarse, "Ratio", ratio);
                    controls.knob(ui, &operator.fine, "Fine", "Added to the ratio");
                });
                dimmed_if(ui, !fixed, |ui| {
                    controls.knob(ui, &operator.fixed_hz, "Fixed", "Frequency in fixed mode");
                });
                controls.knob(ui, &operator.detune, "Detune", "In both modes");
            });

            ui.horizontal_top(|ui| {
                side(ui, |ui| {
                    let times = [&operator.attack, &operator.decay, &operator.release];
                    envelope::preview(ui, SIDE, times, operator.sustain.value());
                });
                controls.knob(ui, &operator.attack, "Attack", "Linear rise to full level");
                let decay = "Falls 60 dB toward sustain in this time";
                controls.knob(ui, &operator.decay, "Decay", decay);
                let sustain = "Level while the key is held";
                controls.knob(ui, &operator.sustain, "Sustain", sustain);
                let release = "Falls to silence in this time";
                controls.knob(ui, &operator.release, "Release", release);
                controls.knob(ui, &operator.key_rate, "Key Rate", KEY_RATE_HINT);
            });
        })
        .response
        .rect
}

/// What drives `target`: source chips and the combining mode on one line, the mode's knob and
/// the four depths on the next.
#[allow(clippy::too_many_arguments)]
fn input_box(
    ui: &mut Ui,
    controls: &Controls,
    sources: [&BoolParam; 2],
    names: [&str; 2],
    mode: &EnumParam<impl Enum + Into<InputMode> + PartialEq + 'static>,
    mix: &InputMixParams,
    target: &str,
    depths_used: bool,
) -> Rect {
    let connected = sources.map(|source| source.value());
    let count = connected.iter().filter(|&&on| on).count();
    let series = mode.value().into() != InputMode::Parallel;
    input_frame()
        .show(ui, |ui| {
            ui.set_min_size(INPUT - Vec2::splat(2.0 * (SPACING + 1.0)));
            if count == 0 {
                ui.multiply_opacity(DIMMED_OPACITY);
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new("Input").color(palette::TITLE));
                for (source, name) in sources.into_iter().zip(names) {
                    let hint = format!("{name} drives {target}");
                    controls.chip(ui, source, name, 14.0, &hint);
                }
                ui.add_space(SPACING);
                dimmed_if(ui, count < 2, |ui| {
                    controls
                        .selector(ui, mode, "", false)
                        .on_hover_text(MODE_HINT);
                });
            });
            ui.horizontal_top(|ui| {
                dimmed_if(ui, count < 2, |ui| {
                    if series {
                        controls.knob(ui, &mix.stack, "Stack", STACK_HINT);
                    } else {
                        controls.knob(ui, &mix.balance, "Balance", BALANCE_HINT);
                    }
                });
                dimmed_if(ui, !depths_used, |ui| {
                    let phase = format!("Moves {target}'s phase: modulation index in radians");
                    let frequency =
                        format!("Scales {target}'s frequency: 1 swings it from 0 to double");
                    let amplitude = format!("Scales {target}'s level: 100 % is full AM");
                    let shape = format!("Moves {target}'s shape");
                    controls.knob(ui, &mix.phase_depth, "Phase", &phase);
                    controls.knob(ui, &mix.frequency_depth, "Freq", &frequency);
                    controls.knob(ui, &mix.amplitude_depth, "Amp", &amplitude);
                    controls.knob(ui, &mix.shape_depth, "Shape", &shape);
                });
            });
        })
        .response
        .rect
}

fn input_frame() -> Frame {
    Frame::new()
        .fill(palette::BACKGROUND)
        .stroke(Stroke::new(1.0_f32, palette::PANEL_EDGE))
        .corner_radius(4)
        .inner_margin(SPACING as i8)
}

/// B has no input box; its lower panel says where its output is chosen.
fn b_note(ui: &mut Ui, index: usize) {
    input_frame().show(ui, |ui| {
        let size = INPUT - Vec2::splat(2.0 * (SPACING + 1.0));
        ui.set_min_size(size);
        ui.set_max_width(size.x);
        ui.label(RichText::new("Output").color(palette::TITLE));
        let note = format!(
            "B{n} has no input. Choose where it goes with the B{n} buttons in the A1 and A2 \
             input boxes.",
            n = index + 1
        );
        ui.add(egui::Label::new(RichText::new(note).small().color(palette::TEXT_DIM)).wrap());
    });
}

/// A fixed-width column on the left of an operator row, for a selector or caption.
fn side(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    fixed_width(ui, SIDE, Align::Min, add);
}

fn route_gap(ui: &mut Ui) {
    ui.allocate_exact_size(vec2(ROUTE_GAP, ROW_HEIGHT), Sense::hover());
}

/// Curves from each source's operator panel to every input box that takes it. Active routes
/// are bright; connected routes that carry nothing heard are dim.
fn routes(ui: &Ui, params: &FmParams, reach: &Reach, rows: &[RowLayout; 2]) {
    let mut curves = Vec::new();
    for to in 0..2 {
        for from in 0..2 {
            if params.a_input(to).sources()[from].value() {
                let start = output_point(rows[from].b, to);
                let end = input_point(rows[to].a_input, from);
                curves.push((start, end, reach.into_a[to][from]));
            }
            if params.carrier_input(to).sources()[from].value() {
                let start = output_point(rows[from].a, to);
                let end = input_point(rows[to].carrier_input, from);
                curves.push((start, end, reach.into_carrier[to][from]));
            }
        }
    }
    // Dim routes underneath, active ones on top.
    curves.sort_by_key(|&(_, _, active)| active);
    for (start, end, active) in curves {
        route(ui, start, end, active);
    }
}

/// A source's outlet on the left edge of its operator panel, nudged per destination row.
fn output_point(source: Rect, to: usize) -> Pos2 {
    pos2(source.left(), source.center().y + (to as f32 - 0.5) * 16.0)
}

/// An input box's inlet on its right edge, nudged per source so two curves stay apart.
fn input_point(input: Rect, from: usize) -> Pos2 {
    pos2(input.right(), input.center().y + (from as f32 - 0.5) * 16.0)
}

fn route(ui: &Ui, start: Pos2, end: Pos2, active: bool) {
    let colour = if active {
        palette::ACCENT
    } else {
        palette::PANEL_EDGE
    };
    let stroke = Stroke::new(2.0_f32, colour);
    let pull = vec2((start.x - end.x) * 0.6, 0.0);
    let head = 7.0;
    let tip = end;
    let end = end + vec2(head, 0.0);
    ui.painter().add(CubicBezierShape::from_points_stroke(
        [start, start - pull, end + pull, end],
        false,
        Color32::TRANSPARENT,
        stroke,
    ));
    ui.painter().add(Shape::convex_polygon(
        vec![
            tip,
            tip + vec2(head, -head * 0.6),
            tip + vec2(head, head * 0.6),
        ],
        colour,
        Stroke::NONE,
    ));
}

/// Voice mode and glide, the pitch envelope, the LFO and the voice filter side by side under
/// the chains, each in two rows.
fn voice_row(ui: &mut Ui, controls: &Controls, params: &FmParams) {
    let (voice, envelope, lfo) = (&params.voice, &params.pitch_envelope, &params.lfo);
    ui.horizontal_top(|ui| {
        let size = vec2(0.0, VOICE_HEIGHT);
        controls
            .section("Voice", None)
            .min_size(size)
            .show(ui, |ui| {
                controls
                    .selector(ui, &voice.mode, "Mode", false)
                    .on_hover_text(VOICE_MODE_HINT);
                let poly = voice.mode.value() == VoiceModeParam::Poly;
                dimmed_if(ui, poly, |ui| {
                    controls.knob(ui, &voice.glide, "Glide", GLIDE_HINT)
                });
            });
        controls
            .section("Pitch Envelope", None)
            .min_size(size)
            .show(ui, |ui| {
                let unused = envelope.amount.value() == 0.0;
                ui.horizontal_top(|ui| {
                    let amount = "Semitones at the peak; ratio-mode operators follow";
                    controls.knob(ui, &envelope.amount, "Amount", amount);
                    dimmed_if(ui, unused, |ui| {
                        controls.selector(ui, &envelope.chains, "Chains", false);
                    });
                });
                dimmed_if(ui, unused, |ui| {
                    ui.horizontal_top(|ui| {
                        controls.knob(ui, &envelope.attack, "Attack", "Rise to the full amount");
                        let decay = "Fall back to the note's pitch in this time";
                        controls.knob(ui, &envelope.decay, "Decay", decay);
                    });
                });
            });
        controls.section("LFO", None).min_size(size).show(ui, |ui| {
            ui.horizontal_top(|ui| {
                controls.selector(ui, &lfo.waveform, "Wave", false);
                if lfo.sync.value() {
                    controls.knob(ui, &lfo.division, "Sync", "Cycle length at the host tempo");
                } else {
                    controls.knob(ui, &lfo.rate, "Rate", "Cycles per second");
                }
                ui.vertical(|ui| {
                    ui.add_space(4.0);
                    controls.toggle(ui, &lfo.sync, "Sync", "Follow the host tempo");
                    let retrigger = "Restart for each note; off: one LFO shared by all notes";
                    controls.toggle(ui, &lfo.retrigger, "Retrig", retrigger);
                });
                controls.selector(ui, &lfo.chains, "Chains", false);
            });
            ui.horizontal_top(|ui| {
                controls.knob(ui, &lfo.delay, "Delay", "Wait after the note starts");
                controls.knob(ui, &lfo.fade, "Fade", "Then fade in over this time");
                controls.knob(ui, &lfo.pitch, "Pitch", "Vibrato depth in cents");
                controls.knob(ui, &lfo.amplitude, "Amp", "Tremolo: how far the level dips");
                let index = "Swings every input box's depths: a brightness wobble";
                controls.knob(ui, &lfo.index, "Index", index);
            });
        });
        let fill = vec2(ui.available_width(), VOICE_HEIGHT);
        filter_section(ui, controls, &params.filter, fill);
    });
}

/// The mixer column beside both chain rows: one channel strip per chain, aligned with its row.
fn mixer(ui: &mut Ui, controls: &Controls, params: &FmParams, rows: [Rect; 2]) {
    let height = rows[1].bottom() - rows[0].top();
    controls
        .section("Mixer", None)
        .min_size(vec2(MIXER_WIDTH, height))
        .show(ui, |ui| {
            let first_top = ui.cursor().top();
            channel(ui, controls, params, 0);
            ui.add_space((first_top + rows[1].top() - rows[0].top() - ui.cursor().top()).max(0.0));
            channel(ui, controls, params, 1);

            let master_top = rows[1].bottom() - SPACING - 1.0 - knob_height(ui);
            ui.add_space((master_top - ui.cursor().top()).max(0.0));
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(
                    vec2(2.0 * SLOT + SPACING, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.label(RichText::new("Master").color(palette::TITLE));
                    },
                );
                ui.add_space(SLOT + SPACING);
                let gain = "After both channels are summed";
                controls.knob(ui, &params.mixer.master_gain, "Gain", gain);
            });
        });
}

/// Chain `index`'s channel strip.
fn channel(ui: &mut Ui, controls: &Controls, params: &FmParams, index: usize) {
    let channel = [&params.mixer.chain1, &params.mixer.chain2][index];
    dimmed(ui, !params.chain(index).enabled.value(), |ui| {
        ui.label(RichText::new(CHAINS[index]).color(palette::TITLE));
        ui.horizontal_top(|ui| {
            controls.knob(ui, &channel.level, "Level", "");
            controls.knob(ui, &channel.pan, "Pan", "Constant power");
        });
        ui.horizontal_top(|ui| {
            controls.knob(ui, &channel.low, "Low", "Shelf at 250 Hz");
            controls.knob(ui, &channel.mid, "Mid", "Peak at the mid frequency");
            controls.knob(ui, &channel.mid_hz, "Mid Freq", "");
            controls.knob(ui, &channel.high, "High", "Shelf at 4 kHz");
        });
        let eq = channel.patch().eq;
        let size = vec2(4.0 * SLOT + 3.0 * SPACING, EQ_CURVE_HEIGHT);
        let span = fm_core::limits::EQ_GAIN_DB.max;
        response_curve(ui, size, span, 2.0 * span, |hz| {
            eq.response_db(hz, CURVE_RATE)
        });
    });
}

/// The voice filter, filling the rest of the voice row: type, slope, cutoff, resonance and key
/// tracking on top, the envelope's depth, velocity and times underneath, and the response
/// beside both rows.
fn filter_section(ui: &mut Ui, controls: &Controls, filter: &FilterParams, size: Vec2) {
    controls
        .section("Filter", Some(&filter.enabled))
        .min_size(size)
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                let rows = ui.vertical(|ui| {
                    ui.horizontal_top(|ui| {
                        controls
                            .selector(ui, &filter.kind, "Type", false)
                            .on_hover_text(FILTER_TYPE_HINT);
                        controls
                            .selector(ui, &filter.slope, "Slope", false)
                            .on_hover_text("Steepness past the cutoff, per octave");
                        controls.knob(ui, &filter.cutoff, "Cutoff", CUTOFF_HINT);
                        let resonance = "A peak at the cutoff; full is close to ringing on its own";
                        controls.knob(ui, &filter.resonance, "Res", resonance);
                        controls.knob(ui, &filter.key_tracking, "Key", KEY_TRACKING_HINT);
                    });
                    let enveloped = filter.envelope_amount.value() != 0.0;
                    ui.horizontal_top(|ui| {
                        let amount = "Octaves the envelope moves the cutoff at its peak";
                        controls.knob(ui, &filter.envelope_amount, "Env", amount);
                        dimmed_if(ui, !enveloped, |ui| {
                            let velocity = "Soft notes move the cutoff less";
                            controls.knob(ui, &filter.velocity, "Velocity", velocity);
                            side(ui, |ui| {
                                let times = [&filter.attack, &filter.decay, &filter.release];
                                envelope::preview(ui, SIDE, times, filter.sustain.value());
                            });
                            controls.knob(ui, &filter.attack, "Attack", "Linear rise to the peak");
                            let decay = "Falls toward the sustain in this time";
                            controls.knob(ui, &filter.decay, "Decay", decay);
                            let sustain = "Envelope level while the key is held";
                            controls.knob(ui, &filter.sustain, "Sustain", sustain);
                            let release = "Falls back to the cutoff in this time";
                            controls.knob(ui, &filter.release, "Release", release);
                        });
                    });
                });
                let height = rows.response.rect.height();
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    let caption = "Response at C4, before the envelope";
                    ui.label(RichText::new(caption).small().color(palette::TEXT_DIM));
                    let size = vec2(ui.available_width(), height - ui.min_rect().height() - 3.0);
                    let patch = filter.patch();
                    // From +24 dB down to -48 dB.
                    response_curve(ui, size, 24.0, 72.0, |hz| patch.response_db(hz, CURVE_RATE));
                });
            });
        });
}

/// The sample rate the EQ and filter curves are drawn for.
const CURVE_RATE: f32 = 48_000.0;

/// A response in dB from 20 Hz to 20 kHz on a log axis, from `top_db` down `span_db`, over grid
/// lines at 100 Hz, 1 kHz, 10 kHz and 0 dB.
fn response_curve(
    ui: &mut Ui,
    size: Vec2,
    top_db: f32,
    span_db: f32,
    response_db: impl Fn(f32) -> f32,
) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(3), palette::WELL);
    let area = rect.shrink(4.0);
    for hz in [100.0, 1_000.0, 10_000.0] {
        let x = area.left() + area.width() * (hz / 20.0f32).log10() / 3.0;
        painter.vline(x, area.y_range(), Stroke::new(1.0_f32, palette::PANEL));
    }
    let y_of = |db: f32| area.top() + (top_db - db) / span_db * area.height();
    painter.hline(
        area.x_range(),
        y_of(0.0),
        Stroke::new(1.0_f32, palette::PANEL_EDGE),
    );
    let points = (0..=64)
        .map(|i| {
            let u = i as f32 / 64.0;
            let db = response_db(20.0 * 1000f32.powf(u)).clamp(top_db - span_db, top_db);
            pos2(area.left() + u * area.width(), y_of(db))
        })
        .collect();
    painter.line(points, Stroke::new(1.5_f32, palette::ACCENT));
}

const SHAPE_HINT: &str = "Sine: phase distortion. Triangle: skew to a ramp. Saw: hard sync \
                          up to 8×. Square: pulse width. Noise: slower hold clock.";
const FEEDBACK_HINT: &str = "Modulates its own phase: about 1 turns a sine into a saw";
const VELOCITY_HINT: &str = "How much velocity scales the level";
const VOICE_MODE_HINT: &str = "Mono and Legato play one note at a time, the newest held key; \
                               Legato glides without restarting the envelopes";
const GLIDE_HINT: &str = "Mono and Legato: time to slide from one note to the next";
const KEY_LEVEL_HINT: &str = "Level change in dB per octave away from C4: positive is louder \
                              up high";
const KEY_RATE_HINT: &str = "Faster envelopes for higher notes (and slower for lower), around C4";
const MODE_HINT: &str = "With two sources: add them (+), or stack them, the first \
                         phase-modulating the second (→)";
const BALANCE_HINT: &str = "Centre: both sources at full weight. Toward an end: the other \
                            source fades out";
const STACK_HINT: &str = "How deeply the first source phase-modulates the second (index)";
const FILTER_TYPE_HINT: &str = "Low-pass keeps the lows, high-pass the highs, band-pass the \
                                frequencies around the cutoff";
const CUTOFF_HINT: &str = "At C4, before key tracking and the envelope";
const KEY_TRACKING_HINT: &str = "Full: the cutoff moves an octave with every octave of the note \
                                 away from C4";

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use fm_core::Patch;
    use nih_plug::prelude::{ParamPtr, Params};
    use plugin_ui::testing::Headless;

    use super::*;
    use crate::presets::PresetPatch;

    /// Every source connected, chain 2 on, B's on.
    fn cross_routed(mode: InputMode) -> Patch {
        let mut patch = Patch::default();
        for chain in &mut patch.chains {
            chain.enabled = true;
            chain.mod_b.enabled = true;
            for input in [&mut chain.carrier_input, &mut chain.mod_a_input] {
                input.sources = [true, true];
            }
            chain.carrier_input.mode = mode;
        }
        patch
    }

    /// Mono with glide, a pitch envelope, and a tempo-synced LFO doing everything.
    fn voice_features() -> Patch {
        let mut patch = Patch::default();
        let voice = &mut patch.voice;
        voice.mode = fm_core::VoiceMode::Legato;
        voice.glide = 0.06;
        voice.pitch_envelope.amount = 12.0;
        voice.pitch_envelope.decay = 0.05;
        voice.lfo.sync = true;
        voice.lfo.pitch_cents = 25.0;
        voice.lfo.amplitude = 0.3;
        voice.lfo.index = 0.5;
        voice.lfo.delay = 0.3;
        patch.chains[0].carrier.key_level = -0.5;
        patch.chains[0].carrier.key_rate = 0.4;
        patch
    }

    /// The layouts to look at: default routing, full cross routing in parallel, series on
    /// both carriers, the voice features in use, and the filter on with its envelope.
    fn layouts() -> [(&'static str, Patch); 5] {
        let mut series = cross_routed(InputMode::FirstIntoSecond);
        series.chains[1].carrier_input.mode = InputMode::SecondIntoFirst;
        let mut filtered = Patch::default();
        filtered.filter.enabled = true;
        filtered.filter.resonance = 0.6;
        filtered.filter.envelope_octaves = 3.0;
        filtered.filter.slope = fm_core::FilterSlope::Db24;
        [
            ("default", Patch::default()),
            ("parallel", cross_routed(InputMode::Parallel)),
            ("series", series),
            ("voice", voice_features()),
            ("filter", filtered),
        ]
    }

    /// A parameter's position in the map, comparable across parameter instances.
    fn index_of(params: &FmParams, ptr: ParamPtr) -> usize {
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
        let mut a_series = cross_routed(InputMode::Parallel);
        for chain in &mut a_series.chains {
            chain.mod_a_input.mode = InputMode::SecondIntoFirst;
        }
        let layouts = layouts()
            .into_iter()
            .chain([("A series", a_series)])
            .map(|(name, patch)| (name.to_owned(), FmParams::with_defaults(&patch)));
        let presets = presets::factory().into_iter().map(|preset| {
            let params = FmParams::with_defaults(&preset.patch());
            params.preset.set(&preset.name, "");
            let stem = preset.name.to_lowercase().replace(' ', "-");
            (format!("preset-{stem}"), params)
        });
        let window = Rect::from_min_size(Pos2::ZERO, vec2(SIZE.0 as f32, SIZE.1 as f32));
        let margin = SPACING;
        let mut seen = HashSet::new();
        for (name, params) in layouts.chain(presets) {
            let mut editor = Headless::new(SIZE.0, SIZE.1);
            let (mut used, mut bound) = (Rect::NOTHING, Vec::new());
            let image = editor.render(|ctx, setter| {
                let drawn = draw(ctx, &params, setter);
                (used, bound) = (drawn.rect, drawn.bound);
            });
            if let Ok(directory) = std::env::var("FM_SYNTH_SNAPSHOTS") {
                image
                    .write_ppm(format!("{directory}/fm-editor-{name}.ppm"))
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
        // Balance and Stack share one knob slot, as do LFO Rate and Division, so each layout
        // shows one of each pair.
        let ids = FmParams::default().param_map();
        assert_eq!(ids.len(), 184);
        let missing: Vec<&str> = (0..ids.len())
            .filter(|index| !seen.contains(index))
            .map(|index| ids[index].0.as_str())
            .collect();
        assert!(missing.is_empty(), "no control for {missing:?}");
    }
}

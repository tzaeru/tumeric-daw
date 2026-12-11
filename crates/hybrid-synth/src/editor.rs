//! The editor: the preset bar, one row per chain (`| Chain | Osc [box] ◀ Mod ▶ [box] Filter |`)
//! and a voice row underneath (voice mode, pitch envelope, LFO, harmony and output). Each Osc
//! and each filter has an input box beside it that picks the Mods driving it; curves run from
//! every Mod to each box that takes it, leftwards into the Oscs and rightwards into the
//! filters. A Mod's stack sources are chips in its own section.
//!
//! Two helpers set several parameters at once and are not parameters themselves: the Chord
//! list in the Harmony section (Osc 2's and Osc 3's intervals above Osc 1) and each Mod's
//! Harmony list (the Osc's and Mod's ratios, by what they sound like).

use std::sync::Arc;

use hybrid_core::Patch;
use hybrid_core::harmony::{Chord, FmHarmony, fm_partials, ratio_name, split_semitones};
use hybrid_core::limits::{self, CHAINS};
use nih_plug::prelude::{BoolParam, Editor, Param, ParamSetter};
use plugin_ui::controls::{dimmed, dimmed_if, fixed_width, knob_height};
use plugin_ui::egui::{
    self, Align, Color32, CornerRadius, Frame, Pos2, Rect, Response, RichText, Sense, Shape,
    Stroke, Ui, Vec2, epaint::CubicBezierShape, pos2, vec2,
};
use plugin_ui::theme::{DIMMED_OPACITY, SPACING, palette};
use plugin_ui::{Controls, Drawn, PresetBar, Section, editor, envelope};

use crate::params::{
    ChainParams, CutoffModeParam, FilterParams, HybridParams, IntervalParam, OperatorParams,
};
use crate::presets;
use fm_params::params::{PitchModeParam, VoiceModeParam};

/// Editor size in logical pixels.
pub const SIZE: (u32, u32) = (1714, 990);

/// Every knob gets a slot this wide, so knob columns line up across rows and sections.
const SLOT: f32 = 48.0;
const CHIP_PADDING: f32 = 12.0;
/// Width of the selector / caption column on the left of each section row.
const SIDE: f32 = 92.0;
/// Space for the routing curves either side of the Mods, on top of the usual gaps.
const ROUTE_GAP: f32 = 24.0;
/// A section's frame and margins, both sides.
const FRAME: f32 = 2.0 * (SPACING + 1.0);
/// Outer sizes, frame included (see plugin-ui's grid recipe). Every chain row is one section
/// high: a title and three rows of knobs.
const ROW_HEIGHT: f32 = 246.0;
const OSC: Vec2 = vec2(FRAME + SIDE + SPACING + slots(5), ROW_HEIGHT);
const MOD: Vec2 = vec2(FRAME + SIDE + SPACING + slots(6), ROW_HEIGHT);
const FILTER: Vec2 = OSC;
const INPUT: Vec2 = vec2(FRAME + slots(2), ROW_HEIGHT);
const STRIP: Vec2 = vec2(FRAME + slots(2), ROW_HEIGHT);
/// The voice row's sections: a title and two rows of knobs.
const VOICE_HEIGHT: f32 = 170.0;

const CHAINS_NAMES: [&str; CHAINS] = ["Chain 1", "Chain 2", "Chain 3"];
const OSCS: [&str; CHAINS] = ["Osc 1", "Osc 2", "Osc 3"];
const MODS: [&str; CHAINS] = ["Mod 1", "Mod 2", "Mod 3"];
const FILTERS: [&str; CHAINS] = ["Filter 1", "Filter 2", "Filter 3"];
const CHIPS: [&str; CHAINS] = ["M1", "M2", "M3"];

/// The width of `n` knob slots side by side.
const fn slots(n: usize) -> f32 {
    n as f32 * SLOT + (n - 1) as f32 * SPACING
}

/// Inner width of a section of the given outer width.
const fn inner(outer: f32) -> f32 {
    outer - FRAME
}

pub fn create(params: Arc<HybridParams>) -> Option<Box<dyn Editor>> {
    editor::create(
        params.editor_state.egui_state(),
        PresetBar::new(&presets::LIBRARY),
        move |ctx, setter, bar| {
            draw_with(ctx, &params, setter, bar);
        },
    )
}

/// Draws the editor with the factory presets only, touching no files.
pub fn draw(ctx: &egui::Context, params: &HybridParams, setter: &ParamSetter) -> Drawn {
    draw_with(
        ctx,
        params,
        setter,
        &mut PresetBar::factory_only(&presets::LIBRARY),
    )
}

pub fn draw_with(
    ctx: &egui::Context,
    params: &HybridParams,
    setter: &ParamSetter,
    bar: &mut PresetBar,
) -> Drawn {
    let controls = Controls::new(setter, SLOT);
    let patch = params.patch();
    let state = State {
        filters_in_use: patch.filters_in_use(),
        mods_in_use: patch.mods_in_use(),
        patch,
    };
    let rect = egui::CentralPanel::default()
        .show(ctx, |ui| {
            let flow = "Mods drive the Oscs on their left and the filters on their right; each \
                        Osc plays through the filter its chain picks";
            editor::header(ui, "Tumeric Hybrid", flow, bar, params, setter);
            let rows = ui
                .vertical(|ui| std::array::from_fn(|i| chain_row(ui, &controls, params, &state, i)))
                .inner;
            routes(ui, &state, &rows);
            voice_row(ui, &controls, params, &state);
            ui.min_rect()
        })
        .inner;
    controls.finish(rect)
}

/// What the routing makes heard, worked out once per frame.
struct State {
    patch: Patch,
    filters_in_use: [bool; CHAINS],
    mods_in_use: [bool; CHAINS],
}

/// One complete gesture, so hosts record it as automation.
fn set<P: Param>(setter: &ParamSetter, param: &P, value: P::Plain) {
    setter.begin_set_parameter(param);
    setter.set_parameter(param, value);
    setter.end_set_parameter(param);
}

/// Where a chain row's parts landed, for the routing curves.
#[derive(Clone, Copy)]
struct RowLayout {
    osc_input: Rect,
    modulator: Rect,
    filter_input: Rect,
}

/// One chain: its strip, the Osc with its input box, the Mod, and the filter with its box.
fn chain_row(
    ui: &mut Ui,
    controls: &Controls,
    params: &HybridParams,
    state: &State,
    index: usize,
) -> RowLayout {
    let chain = params.chain(index);
    ui.horizontal_top(|ui| {
        strip(ui, controls, chain, index);

        let heard = chain.enabled.value();
        osc_section(ui, controls, chain, index, heard);
        let osc_input = dimmed(ui, !heard, |ui| {
            let sources = chain.osc.sources();
            let target = OSCS[index];
            input_box(ui, controls, state, sources, target, |ui, depths_used| {
                dimmed_if(ui, !depths_used, |ui| {
                    let phase = format!("Moves {target}'s phase: modulation index in radians");
                    controls.knob(ui, &chain.osc.phase_depth, "Phase", &phase);
                    let frequency =
                        format!("Scales {target}'s frequency: 1 swings it from 0 to double");
                    controls.knob(ui, &chain.osc.frequency_depth, "Freq", &frequency);
                });
                dimmed_if(ui, !depths_used, |ui| {
                    let amplitude = format!("Scales {target}'s level: 100 % is full AM");
                    controls.knob(ui, &chain.osc.amplitude_depth, "Amp", &amplitude);
                    let shape = format!("Moves {target}'s shape");
                    controls.knob(ui, &chain.osc.shape_depth, "Shape", &shape);
                });
                ui.label("");
            })
        });
        route_gap(ui);

        let mod_on = chain.modulator.enabled.value();
        let unused = mod_on && !state.mods_in_use[index];
        let modulator = dimmed(ui, unused, |ui| {
            mod_section(ui, controls, params, chain, index)
        });
        route_gap(ui);

        let filter = params.filter(index);
        let filter_unused = !state.filters_in_use[index];
        let filter_input = dimmed(ui, filter_unused, |ui| {
            let sources = filter.sources();
            let target = FILTERS[index];
            input_box(ui, controls, state, sources, target, |ui, depths_used| {
                dimmed_if(ui, !depths_used, |ui| {
                    let cutoff = format!(
                        "Octaves {target}'s cutoff moves per unit of its Mods: at audio rate, \
                         filter FM"
                    );
                    controls.knob(ui, &filter.cutoff_depth, "Cutoff", &cutoff);
                    let resonance = format!("Moves {target}'s resonance");
                    controls.knob(ui, &filter.resonance_depth, "Res", &resonance);
                });
                filter_caption(ui, state, index);
            })
        });
        dimmed(ui, filter_unused, |ui| {
            filter_section(ui, controls, filter, index)
        });

        RowLayout {
            osc_input,
            modulator,
            filter_input,
        }
    })
    .inner
}

/// The chain's switch, pitch and filter route.
fn strip(ui: &mut Ui, controls: &Controls, chain: &ChainParams, index: usize) {
    controls
        .section(CHAINS_NAMES[index], Some(&chain.enabled))
        .min_size(STRIP)
        .show(ui, |ui| {
            ui.spacing_mut().combo_width = inner(STRIP.x);
            controls
                .selector(ui, &chain.interval, "Interval", true)
                .on_hover_text("The chain's pitch above the note, within the octave");
            ui.horizontal_top(|ui| {
                let octave = "Octaves up or down: both the Osc and the Mod follow";
                controls.knob(ui, &chain.octave, "Octave", octave);
                controls.knob(ui, &chain.fine, "Fine", "Fine tune in cents");
            });
            controls
                .selector(ui, &chain.route, "Filter", false)
                .on_hover_text("The filter this chain's Osc plays through, or Dry for none");
        });
}

/// The chain's Osc: oscillator, pitch and unison, envelope.
fn osc_section(ui: &mut Ui, controls: &Controls, chain: &ChainParams, index: usize, heard: bool) {
    let osc = &chain.osc;
    let operator = &osc.operator;
    let unison = osc.unison.value() > 1;
    dimmed(ui, !heard, |ui| {
        controls
            .section(OSCS[index], None)
            .min_size(OSC)
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    side(ui, |ui| {
                        ui.spacing_mut().combo_width = SIDE;
                        controls.selector(ui, &operator.waveform, "Wave", true);
                    });
                    controls.knob(ui, &operator.shape, "Shape", SHAPE_HINT);
                    controls.knob(ui, &operator.feedback, "Feedback", FEEDBACK_HINT);
                    controls.knob(ui, &operator.level, "Level", "The chain's level");
                    controls.knob(ui, &operator.velocity, "Velocity", VELOCITY_HINT);
                    controls.knob(ui, &chain.pan, "Pan", "Constant power");
                });
                ui.horizontal_top(|ui| {
                    pitch(ui, controls, operator);
                    let voices = "Copies of the oscillator, detuned and spread in stereo";
                    controls.knob(ui, &osc.unison, "Unison", voices);
                    dimmed_if(ui, !unison, |ui| {
                        let spread = "Cents from the lowest copy to the highest";
                        controls.knob(ui, &osc.spread, "Spread", spread);
                    });
                });
                ui.horizontal_top(|ui| {
                    envelope(ui, controls, operator);
                    dimmed_if(ui, !unison, |ui| {
                        let width = "Spreads the copies from left (lowest) to right (highest)";
                        controls.knob(ui, &osc.width, "Width", width);
                    });
                });
            });
    });
}

/// Ratio or fixed pitch, fine and detune: a selector and three slots.
fn pitch(ui: &mut Ui, controls: &Controls, operator: &OperatorParams) {
    side(ui, |ui| {
        controls.selector(ui, &operator.pitch_mode, "Pitch", false);
    });
    let fixed = operator.pitch_mode.value() == PitchModeParam::Fixed;
    if fixed {
        controls.knob(ui, &operator.fixed_hz, "Fixed", "Frequency in fixed mode");
    } else {
        let ratio = ratio_hint(operator.ratio());
        controls.knob(ui, &operator.coarse, "Ratio", &ratio);
    }
    dimmed_if(ui, fixed, |ui| {
        controls.knob(ui, &operator.fine, "Fine", "Added to the ratio");
    });
    controls.knob(ui, &operator.detune, "Detune", "In both modes");
}

fn ratio_hint(ratio: f32) -> String {
    match ratio_name(ratio) {
        Some(name) => format!("Multiple of the chain's pitch: {ratio} is {name}"),
        None => "Multiple of the chain's pitch".into(),
    }
}

/// The envelope preview and its four times.
fn envelope(ui: &mut Ui, controls: &Controls, operator: &OperatorParams) {
    side(ui, |ui| {
        let times = [&operator.attack, &operator.decay, &operator.release];
        envelope::preview(ui, SIDE, times, operator.sustain.value());
    });
    controls.knob(ui, &operator.attack, "Attack", "Linear rise to full level");
    let decay = "Falls 60 dB toward sustain in this time";
    controls.knob(ui, &operator.decay, "Decay", decay);
    controls.knob(
        ui,
        &operator.sustain,
        "Sustain",
        "Level while the key is held",
    );
    controls.knob(
        ui,
        &operator.release,
        "Release",
        "Falls to silence in this time",
    );
}

/// The chain's Mod: oscillator and stack, pitch and the harmony helper, envelope and what the
/// ratios give.
fn mod_section(
    ui: &mut Ui,
    controls: &Controls,
    params: &HybridParams,
    chain: &ChainParams,
    index: usize,
) -> Rect {
    let modulator = &chain.modulator;
    let operator = &modulator.operator;
    controls
        .section(MODS[index], Some(&modulator.enabled))
        .min_size(MOD)
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                side(ui, |ui| {
                    ui.spacing_mut().combo_width = SIDE;
                    controls.selector(ui, &operator.waveform, "Wave", true);
                });
                controls.knob(ui, &operator.shape, "Shape", SHAPE_HINT);
                controls.knob(ui, &operator.feedback, "Feedback", FEEDBACK_HINT);
                let level = "Output level: how deep it drives the boxes that take it";
                controls.knob(ui, &operator.level, "Level", level);
                let velocity = "How much velocity scales the level: brighter when played harder";
                controls.knob(ui, &operator.velocity, "Velocity", velocity);
                let sources = params.stacks.sources(index);
                let stacked = sources.iter().flatten().any(|source| source.value());
                fixed_width(ui, SLOT, Align::Center, |ui| {
                    ui.spacing_mut().item_spacing = vec2(4.0, 3.0);
                    ui.label(RichText::new("Stack").small().color(palette::TEXT_DIM));
                    for (from, source) in sources.iter().enumerate() {
                        if let Some(source) = source {
                            let hint = format!("{} phase-modulates {}", MODS[from], MODS[index]);
                            controls.chip(ui, source, CHIPS[from], CHIP_PADDING, &hint);
                        }
                    }
                });
                dimmed_if(ui, !stacked, |ui| {
                    controls.knob(ui, &modulator.stack, "Depth", STACK_HINT);
                });
            });
            ui.horizontal_top(|ui| {
                pitch(ui, controls, operator);
                fm_harmony(ui, controls, chain, index);
            });
            ui.horizontal_top(|ui| {
                envelope(ui, controls, operator);
                fixed_width(ui, slots(2), Align::Min, |ui| {
                    let text = RichText::new(harmonics_text(chain))
                        .small()
                        .color(palette::TEXT_DIM);
                    ui.add(egui::Label::new(text).wrap())
                        .on_hover_text(HARMONICS_HINT);
                });
            });
        })
        .response
        .rect
}

/// What the chain's Osc and Mod ratios make, ignoring detune.
fn harmonics_text(chain: &ChainParams) -> String {
    if is_fixed(&chain.osc.operator) || is_fixed(&chain.modulator.operator) {
        return "Fixed pitch: harmonic on one note only".into();
    }
    let (osc, modulator) = (chain.osc.operator.ratio(), chain.modulator.operator.ratio());
    format!(
        "{osc} : {modulator} ratio\n{}",
        fm_partials(osc, modulator).describe()
    )
}

fn is_fixed(operator: &OperatorParams) -> bool {
    operator.pitch_mode.value() == PitchModeParam::Fixed
}

/// The FM harmony list: sets the Osc's and the Mod's ratios by what they sound like.
fn fm_harmony(ui: &mut Ui, controls: &Controls, chain: &ChainParams, index: usize) {
    let fixed = is_fixed(&chain.osc.operator) || is_fixed(&chain.modulator.operator);
    let current = FmHarmony::of(chain.osc.operator.ratio(), chain.modulator.operator.ratio())
        .filter(|_| !fixed);
    fixed_width(ui, slots(3), Align::Min, |ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        ui.label(RichText::new("Harmony").small().color(palette::TEXT_DIM));
        let selected = match current {
            Some(harmony) => harmony.name(),
            None if fixed => "Fixed pitch",
            None => "Custom ratios",
        };
        egui::ComboBox::from_id_salt(("fm-harmony", index))
            .selected_text(selected)
            .width(slots(3))
            .truncate()
            .show_ui(ui, |ui| {
                for harmony in FmHarmony::ALL {
                    if ui
                        .selectable_label(current == Some(harmony), harmony.name())
                        .clicked()
                    {
                        let (osc, modulator) = harmony.ratios();
                        set_ratio(controls.setter, &chain.osc.operator, osc);
                        set_ratio(controls.setter, &chain.modulator.operator, modulator);
                    }
                }
            })
            .response
            .on_hover_text(FM_HARMONY_HINT);
    });
}

/// Ratio mode at `ratio`: 0.5 is coarse 0, otherwise the whole part is coarse and the rest fine.
fn set_ratio(setter: &ParamSetter, operator: &OperatorParams, ratio: f32) {
    set(setter, &operator.pitch_mode, PitchModeParam::Ratio);
    let (coarse, fine) = if ratio < 1.0 {
        (0, 0.0)
    } else {
        (ratio.floor() as i32, ratio - ratio.floor())
    };
    set(setter, &operator.coarse, coarse);
    set(setter, &operator.fine, fine);
}

/// Which Oscs play through filter `index`, for the line under its input box.
fn filter_caption(ui: &mut Ui, state: &State, index: usize) {
    let fed: Vec<String> = state
        .patch
        .chains
        .iter()
        .enumerate()
        .filter(|(_, chain)| chain.route.filter() == Some(index))
        .map(|(i, chain)| {
            if chain.enabled {
                format!("{}", i + 1)
            } else {
                format!("({})", i + 1)
            }
        })
        .collect();
    let caption = if fed.is_empty() {
        "No Osc plays through it".to_owned()
    } else {
        format!("Filters Osc {}", fed.join(", "))
    };
    fixed_width(ui, inner(INPUT.x), Align::Min, |ui| {
        let text = RichText::new(caption).small().color(palette::TEXT_DIM);
        ui.add(egui::Label::new(text).wrap());
    });
}

/// The filter: type, slope, resonance and drive; cutoff, key tracking, envelope depth and the
/// response; the envelope.
fn filter_section(ui: &mut Ui, controls: &Controls, filter: &FilterParams, index: usize) {
    controls
        .section(FILTERS[index], Some(&filter.enabled))
        .min_size(FILTER)
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                side(ui, |ui| {
                    ui.spacing_mut().combo_width = SIDE;
                    controls
                        .selector(ui, &filter.kind, "Type", true)
                        .on_hover_text(FILTER_TYPE_HINT);
                });
                fixed_width(ui, slots(2), Align::Center, |ui| {
                    controls
                        .selector(ui, &filter.slope, "Slope", false)
                        .on_hover_text("Steepness past the cutoff, per octave");
                });
                let resonance = "A peak at the cutoff; full is close to ringing on its own";
                controls.knob(ui, &filter.resonance, "Res", resonance);
                controls.knob(ui, &filter.drive, "Drive", DRIVE_HINT);
            });
            let ratio_mode = filter.cutoff_mode.value() == CutoffModeParam::Ratio;
            ui.horizontal_top(|ui| {
                side(ui, |ui| {
                    controls
                        .selector(ui, &filter.cutoff_mode, "Cutoff", false)
                        .on_hover_text(CUTOFF_MODE_HINT);
                });
                if ratio_mode {
                    let hint = match ratio_name(filter.ratio.value()) {
                        Some(name) => format!("Times the note: {name}"),
                        None => "Times the note frequency".to_owned(),
                    };
                    controls.knob(ui, &filter.ratio, "Ratio", &hint);
                } else {
                    controls.knob(
                        ui,
                        &filter.cutoff_hz,
                        "Cutoff",
                        "At C4, before key tracking",
                    );
                }
                dimmed_if(ui, ratio_mode, |ui| {
                    controls.knob(ui, &filter.key_tracking, "Key", KEY_TRACKING_HINT);
                });
                let amount = "Octaves the envelope moves the cutoff at its peak";
                controls.knob(ui, &filter.envelope_amount, "Env", amount);
                let patch = filter.patch();
                let size = vec2(slots(2), knob_height(ui));
                response_curve(ui, size, |hz| {
                    hybrid_core::response_db(&patch, 60.0, hz, CURVE_RATE)
                })
                .on_hover_text("Response at C4, before the envelope and modulation");
            });
            let enveloped = filter.envelope_amount.value() != 0.0;
            dimmed_if(ui, !enveloped, |ui| {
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
                let velocity = "Soft notes move the cutoff less";
                controls.knob(ui, &filter.velocity, "Velocity", velocity);
            });
        });
}

/// An input box: the Mods it takes on top, then `depths`. Dimmed while it takes none.
fn input_box(
    ui: &mut Ui,
    controls: &Controls,
    state: &State,
    sources: [&BoolParam; CHAINS],
    target: &str,
    depths: impl FnOnce(&mut Ui, bool),
) -> Rect {
    let connected = sources.map(|source| source.value());
    let running = (0..CHAINS).any(|i| connected[i] && state.patch.chains[i].modulator.enabled);
    input_frame()
        .show(ui, |ui| {
            ui.set_min_size(INPUT - Vec2::splat(FRAME));
            ui.set_max_width(inner(INPUT.x));
            ui.vertical(|ui| {
                if !connected.contains(&true) {
                    ui.multiply_opacity(DIMMED_OPACITY);
                }
                ui.label(RichText::new("Input").color(palette::TITLE));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for (i, source) in sources.into_iter().enumerate() {
                        let hint = format!("{} drives {target}", MODS[i]);
                        controls.chip(ui, source, CHIPS[i], CHIP_PADDING, &hint);
                    }
                });
                depths(ui, running);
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

/// Voice mode and glide, the pitch envelope, the LFO, the harmony overview and the output,
/// side by side under the chains.
fn voice_row(ui: &mut Ui, controls: &Controls, params: &HybridParams, state: &State) {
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
                    controls.knob(ui, &envelope.attack, "Attack", "Rise to the full amount");
                    let decay = "Fall back to the note's pitch in this time";
                    controls.knob(ui, &envelope.decay, "Decay", decay);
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
                controls
                    .selector(ui, &lfo.chains, "Chains", false)
                    .on_hover_text("The chains it moves, and the filters of the same numbers");
            });
            ui.horizontal_top(|ui| {
                controls.knob(ui, &lfo.delay, "Delay", "Wait after the note starts");
                controls.knob(ui, &lfo.fade, "Fade", "Then fade in over this time");
                controls.knob(ui, &lfo.pitch, "Pitch", "Vibrato depth in cents");
                controls.knob(ui, &lfo.amplitude, "Amp", "Tremolo: how far the level dips");
                let index = "Swings the Osc input boxes' depths and the Mod stacks: an FM \
                             brightness wobble";
                controls.knob(ui, &lfo.index, "Index", index);
                let cutoff = "Swings the filters' cutoffs, in octaves";
                controls.knob(ui, &lfo.cutoff, "Cutoff", cutoff);
            });
        });
        // Wide enough for the title.
        let output_width = FRAME + SLOT + SPACING;
        let fill = vec2(ui.available_width() - output_width - SPACING, VOICE_HEIGHT);
        harmony_section(ui, params, controls.setter, state, fill);
        controls
            .section("Output", None)
            .min_size(vec2(output_width, VOICE_HEIGHT))
            .show(ui, |ui| {
                let gain = "The master level, after every voice is summed";
                controls.knob(ui, &params.output.gain, "Gain", gain);
            });
    });
}

/// The chord list, and one line per chain: its pitch above the note and what its FM gives.
fn harmony_section(
    ui: &mut Ui,
    params: &HybridParams,
    setter: &ParamSetter,
    state: &State,
    size: Vec2,
) {
    Section::new("Harmony").min_size(size).show(ui, |ui| {
        let semitones =
            |chain: &hybrid_core::ChainPatch| 12 * chain.octave + chain.interval.semitones();
        let [one, two, three] = state.patch.chains.each_ref().map(semitones);
        let current = Chord::of([two - one, three - one]);
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.label(RichText::new("Chord").small().color(palette::TEXT_DIM));
                egui::ComboBox::from_id_salt("chord")
                    .selected_text(current.map_or("Custom", Chord::name))
                    .width(slots(4))
                    .truncate()
                    .show_ui(ui, |ui| {
                        for chord in Chord::ALL {
                            if ui
                                .selectable_label(current == Some(chord), chord.name())
                                .clicked()
                            {
                                apply_chord(params, setter, chord);
                            }
                        }
                    })
                    .response
                    .on_hover_text(CHORD_HINT);
            });
            ui.add_space(SPACING);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                for (index, chain) in state.patch.chains.iter().enumerate() {
                    let line = chain_summary(index, chain);
                    let colour = if chain.enabled {
                        palette::TEXT
                    } else {
                        palette::TEXT_DIM
                    };
                    ui.label(RichText::new(line).color(colour));
                }
            });
        });
    });
}

/// "Osc 2: +1 oct, 5th (G5)  ·  FM 1:2  ·  Filter 1", with "(off)" after a chain that is off.
/// The note is where the chain plays when C4 is held.
fn chain_summary(index: usize, chain: &hybrid_core::ChainPatch) -> String {
    const NAMES: [&str; 12] = [
        "C", "C♯", "D", "E♭", "E", "F", "F♯", "G", "A♭", "A", "B♭", "B",
    ];
    let semitones = 12 * chain.octave + chain.interval.semitones();
    let note = format!(
        "{}{}",
        NAMES[semitones.rem_euclid(12) as usize],
        4 + semitones.div_euclid(12)
    );
    let pitch = match chain.octave {
        0 => format!("{} ({note})", chain.interval.name()),
        octave => format!("{octave:+} oct, {} ({note})", chain.interval.name()),
    };
    let route = match chain.route.filter() {
        Some(filter) => format!("Filter {}", filter + 1),
        None => "dry".to_owned(),
    };
    let off = if chain.enabled { "" } else { " (off)" };
    let own_mod = chain.modulator.enabled && chain.osc.sources[index];
    let fixed = |operator: &hybrid_core::OperatorPatch| {
        operator.pitch_mode == hybrid_core::PitchMode::Fixed
    };
    let fm = if !own_mod || chain.osc.depths == Default::default() {
        String::new()
    } else if fixed(&chain.osc.operator) || fixed(&chain.modulator.operator) {
        "  ·  FM, fixed pitch".to_owned()
    } else {
        let osc = chain.osc.operator.ratio();
        let modulator = chain.modulator.operator.ratio();
        format!("  ·  FM {osc}:{modulator}")
    };

    format!("{}{off}: {pitch}{fm}  ·  {route}", OSCS[index])
}

/// Osc 2 and Osc 3 to the chord's intervals above Osc 1, switched on.
fn apply_chord(params: &HybridParams, setter: &ParamSetter, chord: Chord) {
    let root = &params.chain1;
    let interval: hybrid_core::Interval = root.interval.value().into();
    let root_semitones = 12 * root.octave.value() + interval.semitones();
    let targets = chord.semitones(root_semitones, limits::OCTAVES);
    for (chain, semitones) in [&params.chain2, &params.chain3].into_iter().zip(targets) {
        let (octave, interval) = split_semitones(semitones);
        set(setter, &chain.octave, octave);
        set(setter, &chain.interval, IntervalParam::from(interval));
        set(setter, &chain.enabled, true);
    }
}

/// A fixed-width column on the left of a section row, for a selector or caption.
fn side(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    fixed_width(ui, SIDE, Align::Min, add);
}

fn route_gap(ui: &mut Ui) {
    ui.allocate_exact_size(vec2(ROUTE_GAP, ROW_HEIGHT), Sense::hover());
}

/// Curves from each Mod to every input box that takes it: out of its left edge into the Oscs'
/// boxes and out of its right edge into the filters'. Routes that carry something heard are
/// bright; connected routes that do not are dim.
fn routes(ui: &Ui, state: &State, rows: &[RowLayout; CHAINS]) {
    let mut curves = Vec::new();
    for (to, chain) in state.patch.chains.iter().enumerate() {
        for from in 0..CHAINS {
            let source = &state.patch.chains[from].modulator;
            if chain.osc.sources[from] {
                let start = outlet(rows[from].modulator, rows[from].modulator.left(), to);
                let end = inlet(rows[to].osc_input, rows[to].osc_input.right(), from);
                curves.push((start, end, source.enabled && chain.enabled));
            }
            if state.patch.filters[to].sources[from] {
                let start = outlet(rows[from].modulator, rows[from].modulator.right(), to);
                let end = inlet(rows[to].filter_input, rows[to].filter_input.left(), from);
                let heard = state.filters_in_use[to] && state.patch.filters[to].enabled;
                curves.push((start, end, source.enabled && heard));
            }
        }
    }
    // Dim routes underneath, active ones on top.
    curves.sort_by_key(|&(_, _, active)| active);
    for (start, end, active) in curves {
        route(ui, start, end, active);
    }
}

/// A Mod's outlet on one edge of its panel, nudged per destination row.
fn outlet(source: Rect, x: f32, to: usize) -> Pos2 {
    pos2(x, source.center().y + (to as f32 - 1.0) * 14.0)
}

/// An input box's inlet on one edge, nudged per source so curves stay apart.
fn inlet(input: Rect, x: f32, from: usize) -> Pos2 {
    pos2(x, input.center().y + (from as f32 - 1.0) * 14.0)
}

/// A curve from `start` to `end` with an arrowhead at `end`, pointing either way.
fn route(ui: &Ui, start: Pos2, end: Pos2, active: bool) {
    let colour = if active {
        palette::ACCENT
    } else {
        palette::PANEL_EDGE
    };
    let stroke = Stroke::new(2.0_f32, colour);
    let direction = if end.x < start.x { 1.0 } else { -1.0 };
    let head = 7.0;
    let tip = end;
    let end = end + vec2(direction * head, 0.0);
    let pull = vec2((start.x - end.x) * 0.6, 0.0);
    ui.painter().add(CubicBezierShape::from_points_stroke(
        [start, start - pull, end + pull, end],
        false,
        Color32::TRANSPARENT,
        stroke,
    ));
    ui.painter().add(Shape::convex_polygon(
        vec![
            tip,
            tip + vec2(direction * head, -head * 0.6),
            tip + vec2(direction * head, head * 0.6),
        ],
        colour,
        Stroke::NONE,
    ));
}

/// The sample rate the filter curves are drawn for.
const CURVE_RATE: f32 = 48_000.0;

/// A response from +24 dB down to -48 dB, 20 Hz to 20 kHz on a log axis, over grid lines at
/// 100 Hz, 1 kHz, 10 kHz and 0 dB.
fn response_curve(ui: &mut Ui, size: Vec2, response_db: impl Fn(f32) -> f32) -> Response {
    const TOP_DB: f32 = 24.0;
    const SPAN_DB: f32 = 72.0;
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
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
    let points = (0..=48)
        .map(|i| {
            let u = i as f32 / 48.0;
            let db = response_db(20.0 * 1000f32.powf(u)).clamp(TOP_DB - SPAN_DB, TOP_DB);
            pos2(area.left() + u * area.width(), y_of(db))
        })
        .collect();
    painter.line(points, Stroke::new(1.5_f32, palette::ACCENT));
    response
}

const SHAPE_HINT: &str = "Sine: phase distortion. Triangle: skew to a ramp. Saw: hard sync \
                          up to 8×. Square: pulse width. Noise: slower hold clock.";
const FEEDBACK_HINT: &str = "Modulates its own phase: about 1 turns a sine into a saw";
const VELOCITY_HINT: &str = "How much velocity scales the level";
const STACK_HINT: &str = "How deeply the stacked Mods phase-modulate this one (index)";
const HARMONICS_HINT: &str = "Where this chain's FM puts its partials, from the Osc's and the \
                              Mod's ratios (detune aside): whole-number ratios are harmonic";
const FM_HARMONY_HINT: &str = "Sets the Osc's and the Mod's ratios to a relation picked by its \
                               sound; the Osc's input box Phase knob sets how strong it is";
const CHORD_HINT: &str = "Puts Osc 2 and Osc 3 on a chord's intervals above Osc 1 and turns \
                          them on";
const VOICE_MODE_HINT: &str = "Mono and Legato play one note at a time, the newest held key; \
                               Legato glides without restarting the envelopes";
const GLIDE_HINT: &str = "Mono and Legato: time to slide from one note to the next";
const FILTER_TYPE_HINT: &str = "Low-pass keeps the lows, band-pass the frequencies around the \
                                cutoff, high-pass the highs, notch all but them";
const CUTOFF_MODE_HINT: &str = "Ratio: the cutoff is a multiple of the note, so it follows the \
                                keyboard exactly. Fixed: a frequency at C4, moved by Key";
const KEY_TRACKING_HINT: &str = "Fixed mode. Full: the cutoff moves an octave with every octave \
                                 of the note away from C4";
const DRIVE_HINT: &str = "Saturation before the filter: rounds a little, growls a lot";

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use hybrid_core::{CutoffMode, FilterRoute, PitchMode};
    use nih_plug::prelude::{ParamPtr, Params};
    use plugin_ui::testing::Headless;

    use super::*;

    /// Everything routed and switched on, with fixed pitches and fixed cutoffs, unison, stacks,
    /// a tempo-synced LFO and glide: the controls that share a slot show their other half.
    fn everything_on() -> Patch {
        let mut patch = Patch::default();
        for (index, chain) in patch.chains.iter_mut().enumerate() {
            chain.enabled = true;
            chain.osc.sources = [true; 3];
            chain.osc.unison.voices = 5;
            chain.osc.operator.pitch_mode = PitchMode::Fixed;
            chain.modulator.enabled = true;
            chain.modulator.operator.pitch_mode = PitchMode::Fixed;
            chain.modulator.sources = std::array::from_fn(|from| from != index);
            chain.route = [
                FilterRoute::Filter1,
                FilterRoute::Filter2,
                FilterRoute::Filter3,
            ][index];
        }
        for filter in &mut patch.filters {
            filter.sources = [true; 3];
            filter.cutoff_mode = CutoffMode::Fixed;
            filter.envelope_octaves = 2.0;
        }
        let voice = &mut patch.voice;
        voice.mode = hybrid_core::VoiceMode::Legato;
        voice.glide = 0.06;
        voice.pitch_envelope.amount = 12.0;
        voice.lfo.sync = true;
        voice.lfo.pitch_cents = 25.0;
        patch
    }

    fn layouts() -> [(&'static str, Patch); 2] {
        [
            ("default", Patch::default()),
            ("everything", everything_on()),
        ]
    }

    /// A parameter's position in the map, comparable across parameter instances.
    fn index_of(params: &HybridParams, ptr: ParamPtr) -> usize {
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
        let layouts = layouts()
            .into_iter()
            .map(|(name, patch)| (name.to_owned(), HybridParams::with_defaults(&patch)));
        let presets = presets::factory().into_iter().map(|preset| {
            let params = HybridParams::with_defaults(&presets::patch(&preset));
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
            if let Ok(directory) = std::env::var("HYBRID_SYNTH_SNAPSHOTS") {
                image
                    .write_ppm(format!("{directory}/hybrid-editor-{name}.ppm"))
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
                "{name}: gap on the right: {used:?}"
            );
            assert!(
                window.bottom() - used.bottom() < margin + 2.0,
                "{name}: gap at the bottom: {used:?}"
            );
        }
        // Ratio and Fixed share a slot on every operator, as do each filter's Ratio and Cutoff,
        // and the LFO's Rate and Division, so each layout shows one of each pair.
        let ids = HybridParams::default().param_map();
        assert_eq!(ids.len(), 223);
        let missing: Vec<&str> = (0..ids.len())
            .filter(|index| !seen.contains(index))
            .map(|index| ids[index].0.as_str())
            .collect();
        assert!(missing.is_empty(), "no control for {missing:?}");
    }
}

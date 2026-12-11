//! The editor: a header, then the two pair boxes over the four partial strips they combine,
//! and the common column on the right.
//!
//! ```text
//! | Pair 1 + 2: structure       | Pair 3 + 4: structure       | LFO     |
//! | Partial 1    | Partial 2    | Partial 3    | Partial 4    | Voice   |
//! |  Wave        |              |              |              | Master  |
//! |  Pitch       |              |              |              | Vintage |
//! |  Filter, Amp |              |              |              |         |
//! ```
//!
//! Every strip has the same four groups, one or two rows of knobs each, in six fixed slots per
//! row so that knobs line up across strips.

use std::sync::Arc;

use nih_plug::prelude::{Editor, FloatParam, ParamPtr, ParamSetter};
use plugin_ui::controls::{dimmed, dimmed_if, fixed_width};
use plugin_ui::egui::{
    self, Align, CornerRadius, Rect, RichText, Sense, Stroke, Ui, Vec2, pos2, vec2,
};
use plugin_ui::theme::{SPACING, palette};
use plugin_ui::{Controls, PresetBar, editor};

use crate::params::{
    LaParams, PartialParams, SourceParam, StructureParam, TvaParams, TvfParams, VoiceModeParam,
};
use crate::presets;

/// Editor size in logical pixels.
pub const SIZE: (u32, u32) = (1562, 710);

/// Every knob gets a slot this wide, so knob columns line up across rows and strips.
const SLOT: f32 = 48.0;
const SLOTS: f32 = 6.0;
/// Two slots: the selectors of the wave row and the envelope previews.
const DOUBLE: f32 = 2.0 * SLOT + SPACING;
const STRIP_INNER: f32 = SLOTS * SLOT + (SLOTS - 1.0) * SPACING;
/// Outer widths, frame included (see plugin-ui's grid recipe).
const STRIP_WIDTH: f32 = STRIP_INNER + 2.0 * (SPACING + 1.0);
const PAIR_WIDTH: f32 = 2.0 * STRIP_WIDTH + SPACING;
const COMMON_WIDTH: f32 = DOUBLE + 2.0 * (SPACING + 1.0);
const PAIR_HEIGHT: f32 = 74.0;
const PREVIEW_HEIGHT: f32 = 40.0;
/// Extra room between the two pairs, so the strips read as two pairs of two.
const PAIR_GAP: f32 = SPACING;

const PARTIALS: [&str; 4] = ["Partial 1", "Partial 2", "Partial 3", "Partial 4"];
const PAIRS: [&str; 2] = ["Pair 1 + 2", "Pair 3 + 4"];

pub fn create(params: Arc<LaParams>) -> Option<Box<dyn Editor>> {
    editor::create(
        params.editor_state.egui_state(),
        PresetBar::new(&presets::LIBRARY),
        move |ctx, setter, bar| {
            draw_with(ctx, &params, setter, bar);
        },
    )
}

/// What one frame drew: the area used (header included), the body under the header, and every
/// parameter a control was bound to, in order.
pub struct Drawn {
    pub rect: Rect,
    pub body: Rect,
    pub bound: Vec<ParamPtr>,
}

/// Draws the editor with the factory presets only, touching no files.
pub fn draw(ctx: &egui::Context, params: &LaParams, setter: &ParamSetter) -> Drawn {
    draw_with(
        ctx,
        params,
        setter,
        &mut PresetBar::factory_only(&presets::LIBRARY),
    )
}

pub fn draw_with(
    ctx: &egui::Context,
    params: &LaParams,
    setter: &ParamSetter,
    bar: &mut PresetBar,
) -> Drawn {
    let controls = Controls::new(setter, SLOT);
    let (rect, body) = egui::CentralPanel::default()
        .show(ctx, |ui| {
            let flow = "Four partials in two pairs: Wave ▶ Pitch ▶ Filter (TVF) ▶ Amp (TVA) ▶ pair \
                        structure ▶ Master ▶ Vintage";
            editor::header(ui, "Tumeric LA", flow, bar, params, setter);
            let body = ui.horizontal_top(|ui| {
                let partials = ui.vertical(|ui| {
                    ui.horizontal_top(|ui| {
                        for pair in 0..2 {
                            if pair == 1 {
                                ui.add_space(PAIR_GAP);
                            }
                            pair_box(ui, &controls, params, pair);
                        }
                    });
                    ui.horizontal_top(|ui| {
                        for (index, partial) in params.partials().into_iter().enumerate() {
                            if index == 2 {
                                ui.add_space(PAIR_GAP);
                            }
                            strip(ui, &controls, params, partial, index);
                        }
                    });
                });
                common_column(ui, &controls, params, partials.response.rect.bottom());
            });
            (ui.min_rect(), body.response.rect)
        })
        .inner;
    let plugin_ui::Drawn { rect, bound } = controls.finish(rect);
    Drawn { rect, body, bound }
}

/// The structure of one pair, across the two strips it combines.
fn pair_box(ui: &mut Ui, controls: &Controls, params: &LaParams, pair: usize) {
    let structure = params.structures.pairs()[pair];
    let (first, second) = (2 * pair + 1, 2 * pair + 2);
    controls
        .section(PAIRS[pair], None)
        .min_size(vec2(PAIR_WIDTH, PAIR_HEIGHT))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let hint = "How the pair's two partials combine";
                controls
                    .selector(ui, structure, "", false)
                    .on_hover_text(hint);
                ui.add_space(SPACING);
                let second_on = params.partials()[2 * pair + 1].enabled.value();
                let (what, colour) = match structure.value() {
                    StructureParam::Mix => (
                        format!("Partials {first} and {second} summed, each at its own pan."),
                        palette::TEXT,
                    ),
                    StructureParam::Ring if !second_on => (
                        format!(
                            "Partial {second} is off, so the ring has nothing to multiply: \
                             the pair is silent."
                        ),
                        palette::ACCENT_BRIGHT,
                    ),
                    StructureParam::Ring => (
                        format!(
                            "Partial {first} × Partial {second}: only the product, at the sum \
                             and difference frequencies, at Partial {first}'s pan."
                        ),
                        palette::TEXT,
                    ),
                    StructureParam::RingDry if !second_on => (
                        format!("Partial {second} is off: only Partial {first} sounds."),
                        palette::ACCENT_BRIGHT,
                    ),
                    StructureParam::RingDry => (
                        format!(
                            "Partial {first} × Partial {second}, plus Partial {first}, at \
                             Partial {first}'s pan."
                        ),
                        palette::TEXT,
                    ),
                };
                ui.label(RichText::new(what).small().color(colour));
            });
        });
}

/// One partial, top to bottom: wave, pitch, filter and amplifier.
fn strip(
    ui: &mut Ui,
    controls: &Controls,
    params: &LaParams,
    partial: &PartialParams,
    index: usize,
) {
    // In a ring structure the second partial is the modulator: its pan is not used.
    let structure = params.structures.pairs()[index / 2].value();
    let pan_unused = index % 2 == 1 && structure != StructureParam::Mix;
    controls
        .section(PARTIALS[index], Some(&partial.enabled))
        .min_size(vec2(STRIP_WIDTH, 0.0))
        .show(ui, |ui| {
            wave_group(ui, controls, partial);
            pitch_group(ui, controls, partial);
            filter_group(ui, controls, &partial.tvf);
            amp_group(ui, controls, &partial.tva, pan_unused);
        });
}

fn group(ui: &mut Ui, caption: &str, add: impl FnOnce(&mut Ui)) {
    ui.spacing_mut().item_spacing.y = 4.0;
    ui.label(
        RichText::new(caption)
            .small()
            .strong()
            .color(palette::TITLE),
    );
    ui.spacing_mut().item_spacing.y = SPACING;
    add(ui);
}

fn wave_group(ui: &mut Ui, controls: &Controls, partial: &PartialParams) {
    let wave = &partial.wave;
    let pcm = wave.source.value() == SourceParam::Pcm;
    group(ui, "Wave", |ui| {
        ui.horizontal_top(|ui| {
            fixed_width(ui, DOUBLE, Align::Min, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.spacing_mut().combo_width = DOUBLE;
                ui.add_space(4.0);
                let source = "Synth: a band-limited square or saw. PCM: one of the built-in \
                              attacks and loops";
                controls
                    .selector(ui, &wave.source, "", false)
                    .on_hover_text(source);
                if pcm {
                    let hint = "Transients play once; loops (noise, choir, buzz) repeat";
                    controls
                        .selector(ui, &wave.pcm, "", true)
                        .on_hover_text(hint);
                } else {
                    controls
                        .selector(ui, &wave.wave, "", false)
                        .on_hover_text("The synth wave");
                }
            });
            dimmed_if(ui, pcm, |ui| {
                let width = "Narrows the square's high part, or squeezes the saw's ramp";
                controls.knob(ui, &wave.pulse_width, "PW", width);
                let velocity = "Added to the pulse width at full velocity, scaled by velocity";
                controls.knob(ui, &wave.pulse_width_velocity, "PW Vel", velocity);
                let lfo = "The LFO's swing of the pulse width, either way";
                controls.knob(ui, &wave.pulse_width_lfo, "PW LFO", lfo);
            });
        });
    });
}

fn pitch_group(ui: &mut Ui, controls: &Controls, partial: &PartialParams) {
    let pitch = &partial.pitch;
    let no_envelope = pitch.envelope_depth.value() == 0.0;
    group(ui, "Pitch", |ui| {
        ui.horizontal_top(|ui| {
            controls.knob(ui, &pitch.coarse, "Coarse", "Semitones");
            controls.knob(ui, &pitch.fine, "Fine", "Cents");
            let key = "How far the pitch follows the keyboard around C4: 0 holds a fixed pitch";
            controls.knob(ui, &pitch.key_follow, "Key", key);
            let vibrato = "The LFO's swing of the pitch, in cents either way";
            controls.knob(ui, &pitch.vibrato, "Vibrato", vibrato);
        });
        ui.horizontal_top(|ui| {
            let depth = "Pitch envelope: semitones at its peak, then back to the note";
            controls.knob(ui, &pitch.envelope_depth, "Env", depth);
            dimmed_if(ui, no_envelope, |ui| {
                let attack = "Pitch envelope: rise to the peak";
                controls.knob(ui, &pitch.envelope_attack, "Env Atk", attack);
                let decay = "Pitch envelope: fall back onto the note in this time";
                controls.knob(ui, &pitch.envelope_decay, "Env Dec", decay);
                let times = [&pitch.envelope_attack, &pitch.envelope_decay];
                envelope_preview(ui, pitch_points(times));
            });
        });
    });
}

fn filter_group(ui: &mut Ui, controls: &Controls, tvf: &TvfParams) {
    let no_envelope = tvf.envelope_depth.value() == 0.0;
    group(ui, "Filter (TVF)", |ui| {
        ui.horizontal_top(|ui| {
            let cutoff = "Resonant 12 dB low-pass, at C4 with the envelope at rest";
            controls.knob(ui, &tvf.cutoff, "Cutoff", cutoff);
            controls.knob(ui, &tvf.resonance, "Res", "A peak at the cutoff");
            let key = "Octaves the cutoff moves per octave of the note from C4";
            controls.knob(ui, &tvf.key_follow, "Key", key);
            let velocity = "At 100%, velocity 0 lowers the cutoff by four octaves";
            controls.knob(ui, &tvf.velocity, "Velocity", velocity);
            let depth = "Octaves the envelope moves the cutoff at its peak";
            controls.knob(ui, &tvf.envelope_depth, "Env", depth);
        });
        dimmed_if(ui, no_envelope, |ui| {
            controls.knob(ui, &tvf.attack, "Attack", "Linear rise to the peak");
            let decay = "Fall to sustain in this time";
            controls.knob(ui, &tvf.decay, "Decay", decay);
            controls.knob(ui, &tvf.sustain, "Sustain", "Level while the key is held");
            controls.knob(ui, &tvf.release, "Release", "Fall to rest after the key");
            let times = [&tvf.attack, &tvf.decay, &tvf.release];
            let sustain = tvf.sustain.value();
            envelope_preview(ui, adsr_points(times, sustain));
        });
    });
}

fn amp_group(ui: &mut Ui, controls: &Controls, tva: &TvaParams, pan_unused: bool) {
    group(ui, "Amp (TVA)", |ui| {
        ui.horizontal_top(|ui| {
            controls.knob(ui, &tva.level, "Level", "Output level");
            let velocity = "How much velocity scales the level";
            controls.knob(ui, &tva.velocity, "Velocity", velocity);
            dimmed(ui, pan_unused, |ui| {
                let pan = if pan_unused {
                    "Unused: a ring structure sits at the first partial's pan"
                } else {
                    "Constant-power pan"
                };
                controls.knob(ui, &tva.pan, "Pan", pan);
            });
            let key = "Envelope times (amp and filter) halve per octave above C4 at 100%";
            controls.knob(ui, &tva.time_key_follow, "Time Key", key);
            envelope_preview(ui, tva_points(tva));
        });
        ui.horizontal_top(|ui| {
            controls.knob(ui, &tva.attack, "Attack", "Linear rise to full level");
            let decay1 = "Fall to the break level in this time";
            controls.knob(ui, &tva.decay1, "Decay 1", decay1);
            controls.knob(ui, &tva.break_level, "Break", "Where the first decay ends");
            let decay2 = "Then move to sustain in this time";
            controls.knob(ui, &tva.decay2, "Decay 2", decay2);
            controls.knob(ui, &tva.sustain, "Sustain", "Level while the key is held");
            controls.knob(ui, &tva.release, "Release", "Fall to silence after the key");
        });
    });
}

/// LFO, voice, master and Vintage, the last stretched down to `bottom`.
fn common_column(ui: &mut Ui, controls: &Controls, params: &LaParams, bottom: f32) {
    ui.vertical(|ui| {
        let size = vec2(COMMON_WIDTH, 0.0);
        controls.section("LFO", None).min_size(size).show(ui, |ui| {
            // Dim while no partial takes vibrato or pulse width from it.
            let used = params.partials().iter().any(|partial| {
                let synth = partial.wave.source.value() == SourceParam::Synth;
                partial.enabled.value()
                    && (partial.pitch.vibrato.value() > 0.0
                        || synth && partial.wave.pulse_width_lfo.value() > 0.0)
            });
            let lfo = &params.lfo;
            dimmed(ui, !used, |ui| {
                ui.horizontal_top(|ui| {
                    if lfo.sync.value() {
                        let division = "One cycle per division at the host tempo";
                        controls.knob(ui, &lfo.division, "Rate", division);
                    } else {
                        let rate = "One sine per note, for each partial's vibrato and pulse width";
                        controls.knob(ui, &lfo.rate, "Rate", rate);
                    }
                    let delay = "Fades in over this time after each note starts";
                    controls.knob(ui, &lfo.delay, "Delay", delay);
                });
                controls.toggle(ui, &lfo.sync, "Sync", "Follow the host tempo");
            });
        });
        controls
            .section("Voice", None)
            .min_size(size)
            .show(ui, |ui| {
                let voice = &params.voice;
                let mode = "Poly: up to 16 notes. Legato: one note; tied notes glide";
                controls
                    .selector(ui, &voice.mode, "", false)
                    .on_hover_text(mode);
                let poly = voice.mode.value() == VoiceModeParam::Poly;
                dimmed_if(ui, poly, |ui| {
                    let portamento = "Legato: time to glide to a tied note";
                    controls.knob(ui, &voice.portamento, "Porta", portamento);
                });
            });
        controls
            .section("Master", None)
            .min_size(size)
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    controls.knob(ui, &params.master.volume, "Volume", "Master volume");
                    controls.knob(ui, &params.master.tune, "Tune", "Master tune in cents");
                });
            });
        let rest = vec2(COMMON_WIDTH, bottom - ui.cursor().top());
        controls
            .section("Vintage", None)
            .min_size(rest)
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    let vintage = "The era's converter: a lower internal rate, fewer bits and an \
                               output low-pass";
                    controls.knob(ui, &params.master.vintage, "Amount", vintage);
                });
                fixed_width(ui, DOUBLE, Align::Min, |ui| {
                    let note = "At 100%: 32 kHz, 12 bits, 10 kHz low-pass";
                    let text = RichText::new(note).small().color(palette::TEXT_DIM);
                    ui.add(egui::Label::new(text).wrap());
                });
            });
    });
}

/// How wide a stage of `ms` is drawn: logarithmic, so short and long times both show.
fn span(ms: f32) -> f32 {
    (1.0 + ms).log10() / 4.0
}

/// An ADSR's shape: (x, level) points with x in the units of `span`.
fn adsr_points(times: [&FloatParam; 3], sustain: f32) -> Vec<(f32, f32)> {
    let [attack, decay, release] = times.map(|param| span(param.value()));
    let mut points = vec![(0.0, 0.0), (attack, 1.0)];
    points.extend(exponential(1.0, sustain, attack, decay));
    let held = attack + decay + 0.6;
    points.push((held, sustain));
    points.extend(exponential(sustain, 0.0, held, release));
    points
}

/// The pitch envelope's shape: a rise and a fall back to the note.
fn pitch_points(times: [&FloatParam; 2]) -> Vec<(f32, f32)> {
    let [attack, decay] = times.map(|param| span(param.value()));
    let mut points = vec![(0.0, 0.0), (attack, 1.0)];
    points.extend(exponential(1.0, 0.0, attack, decay));
    points
}

/// The TVA envelope's shape: attack, two decays, a held sustain and the release.
fn tva_points(tva: &TvaParams) -> Vec<(f32, f32)> {
    let [attack, decay1, decay2, release] =
        [&tva.attack, &tva.decay1, &tva.decay2, &tva.release].map(|param| span(param.value()));
    let (break_level, sustain) = (tva.break_level.value(), tva.sustain.value());
    let mut points = vec![(0.0, 0.0), (attack, 1.0)];
    points.extend(exponential(1.0, break_level, attack, decay1));
    let second = attack + decay1;
    points.extend(exponential(break_level, sustain, second, decay2));
    let held = second + decay2 + 0.4;
    points.push((held, sustain));
    points.extend(exponential(sustain, 0.0, held, release));
    points
}

/// A segment landing on `to` in `width`, aimed 60 dB past it like the DSP's.
fn exponential(from: f32, to: f32, start: f32, width: f32) -> impl Iterator<Item = (f32, f32)> {
    const STEPS: usize = 16;
    let overshoot = to - 0.001 * (from - to);
    (1..=STEPS).map(move |step| {
        let u = step as f32 / STEPS as f32;
        let level = overshoot + (from - overshoot) * (-(1001f32.ln()) * u).exp();
        let level = if from >= to {
            level.max(to)
        } else {
            level.min(to)
        };
        (start + u * width, level)
    })
}

/// An envelope drawn in a two-slot well.
fn envelope_preview(ui: &mut Ui, points: Vec<(f32, f32)>) {
    let height = ui.text_style_height(&egui::TextStyle::Small) + 3.0;
    fixed_width(ui, DOUBLE, Align::Min, |ui| {
        ui.add_space(height);
        let (rect, _) = ui.allocate_exact_size(vec2(DOUBLE, PREVIEW_HEIGHT), Sense::hover());
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(3), palette::WELL);
        let area = rect.shrink(4.0);
        let length = points.last().map_or(1.0, |&(x, _)| x).max(1.6);
        let scale = Vec2::new(area.width() / length, area.height());
        let line = points
            .into_iter()
            .map(|(x, level)| pos2(area.left() + x * scale.x, area.bottom() - level * scale.y))
            .collect::<Vec<_>>();
        painter.line(line, Stroke::new(1.5_f32, palette::ACCENT));
    });
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use la_core::{Patch, PcmWave, Source, Structure, VoiceMode};

    use crate::presets::PresetPatch;
    use nih_plug::prelude::Params;
    use plugin_ui::testing::Headless;

    use super::*;

    /// Every partial on, a mix of sources, both ring structures, Legato and every envelope in
    /// use.
    fn busy() -> Patch {
        let mut patch = Patch::default();
        for (index, partial) in patch.partials.iter_mut().enumerate() {
            partial.enabled = true;
            partial.pitch.envelope.depth = 12.0;
            partial.tvf.envelope_octaves = 2.0;
            if index % 2 == 1 {
                partial.wave.source = Source::Pcm;
                partial.wave.pcm = PcmWave::BellStrike;
            }
        }
        patch.structures = [Structure::Ring, Structure::RingDry];
        patch.common.mode = VoiceMode::Legato;
        patch.common.lfo_sync = true;
        patch
    }

    /// The init patch with every synth source swapped for PCM and the other way round.
    fn swapped() -> Patch {
        let mut patch = Patch::default();
        for partial in &mut patch.partials {
            partial.wave.source = match partial.wave.source {
                Source::Synth => Source::Pcm,
                Source::Pcm => Source::Synth,
            };
        }
        patch
    }

    /// Both pairs ringing with their second partial off: the pair boxes warn.
    fn silent_rings() -> Patch {
        let mut patch = busy();
        patch.partials[1].enabled = false;
        patch.partials[3].enabled = false;
        patch
    }

    fn layouts() -> [(&'static str, Patch); 4] {
        [
            ("init", Patch::default()),
            ("busy", busy()),
            ("swapped", swapped()),
            ("silent-rings", silent_rings()),
        ]
    }

    fn bound(params: &LaParams) -> Vec<ParamPtr> {
        let mut editor = Headless::new(SIZE.0, SIZE.1);
        let mut bound = Vec::new();
        editor.frame(Vec::new(), |ctx, setter| {
            bound = draw(ctx, params, setter).bound
        });
        bound
    }

    /// A parameter's position in the map, comparable across parameter instances.
    fn index_of(params: &LaParams, ptr: ParamPtr) -> usize {
        params
            .param_map()
            .iter()
            .position(|(_, candidate, _)| *candidate == ptr)
            .expect("a control bound to an unknown parameter")
    }

    fn drawn_body(params: &LaParams) -> Rect {
        let mut editor = Headless::new(SIZE.0, SIZE.1);
        let mut body = Rect::NOTHING;
        for _ in 0..3 {
            editor.frame(Vec::new(), |ctx, setter| {
                body = draw(ctx, params, setter).body
            });
        }
        body
    }

    /// Every layout binds each parameter to exactly one control, and every layout and factory
    /// preset fills the window without overflowing it.
    #[test]
    fn every_parameter_has_one_control_and_every_layout_fits_the_window() {
        let mut seen = HashSet::new();
        for (name, patch) in layouts() {
            let params = LaParams::with_defaults(&patch);
            let bound = bound(&params);
            let unique: HashSet<usize> = bound.iter().map(|ptr| index_of(&params, *ptr)).collect();
            assert_eq!(
                unique.len(),
                bound.len(),
                "{name}: a parameter has two controls"
            );
            seen.extend(unique);
        }
        // The wave selector and the PCM selector share a place, as do the LFO's free and synced
        // rates: each layout shows one.
        let ids = LaParams::default().param_map();
        assert_eq!(ids.len(), 4 * 33 + 11);
        let missing: Vec<&str> = (0..ids.len())
            .filter(|index| !seen.contains(index))
            .map(|index| ids[index].0.as_str())
            .collect();
        assert!(missing.is_empty(), "no control for {missing:?}");

        let window = Rect::from_min_size(egui::Pos2::ZERO, vec2(SIZE.0 as f32, SIZE.1 as f32));
        let layouts = layouts()
            .into_iter()
            .map(|(name, patch)| (name.to_owned(), LaParams::with_defaults(&patch)));
        // Every factory preset, with its name in the bar.
        let presets = presets::factory().into_iter().map(|preset| {
            let params = LaParams::with_defaults(&preset.patch());
            params.preset.set(&preset.name, "");
            let stem = preset.name.to_lowercase().replace(' ', "-");
            (format!("preset-{stem}"), params)
        });
        for (name, params) in layouts.chain(presets) {
            let mut editor = Headless::new(SIZE.0, SIZE.1);
            let mut used = Rect::NOTHING;
            let image = editor.render(|ctx, setter| used = draw(ctx, &params, setter).rect);
            if let Ok(directory) = std::env::var("LA_SYNTH_SNAPSHOTS") {
                image
                    .write_ppm(format!("{directory}/la-editor-{name}.ppm"))
                    .unwrap();
            }
            assert!(
                window.shrink(SPACING - 0.5).contains_rect(used),
                "{name}: {used:?} overflows {window:?}"
            );
            let body = drawn_body(&params);
            assert!(
                window.right() - body.right() < SPACING + 2.0,
                "{name}: gap on the right of {body:?}"
            );
            assert!(
                window.bottom() - body.bottom() < SPACING + 2.0,
                "{name}: gap at the bottom of {body:?}"
            );
        }
    }
}

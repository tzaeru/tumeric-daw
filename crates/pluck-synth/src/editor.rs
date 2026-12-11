//! The editor: three rows of sections following the sound, from the stroke to the output.
//!
//! ```text
//! | Excitation: knobs, the stroke's harmonics | String: knobs, each partial's decay  |
//! | Body: kind, amount, response | Sympathetic: amount, tuning | Tremolo picking      |
//! | Release                      | Pitch                       | Output               |
//! ```

use std::sync::Arc;

use nih_plug::prelude::{BoolParam, Editor, ParamSetter};
use pluck_core::sympathetic::Sympathetic;
use pluck_core::waveguide::{self, StringShape};
use pluck_core::{Excitation, body, excitation};
use plugin_ui::controls::dimmed;
use plugin_ui::egui::{
    self, Align2, CornerRadius, Painter, Rect, RichText, Sense, Stroke, TextStyle, Ui, Vec2, pos2,
    vec2,
};
use plugin_ui::theme::{SPACING, palette};
use plugin_ui::{Controls, Drawn, PresetBar, editor};

use crate::params::{ExcitationParam, PluckParams};
use crate::presets::LIBRARY;

/// Editor size in logical pixels.
pub const SIZE: (u32, u32) = (1040, 500);

/// Every knob gets a slot this wide, so knob columns line up across rows and sections.
const SLOT: f32 = 50.0;
/// Outer heights of the rows, frames included.
const TOP_HEIGHT: f32 = 172.0;
const MIDDLE_HEIGHT: f32 = 148.0;
const BOTTOM_HEIGHT: f32 = 112.0;
/// The previews' height; they fill the width their section leaves.
const PREVIEW_HEIGHT: f32 = 92.0;
/// The note the previews show.
const PREVIEW_HZ: f32 = 220.0;
const PREVIEW_RATE: f32 = 48_000.0;
/// Harmonics in the previews.
const PREVIEW_HARMONICS: usize = 24;

pub fn create(params: Arc<PluckParams>) -> Option<Box<dyn Editor>> {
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
pub fn draw(ctx: &egui::Context, params: &PluckParams, setter: &ParamSetter) -> Drawn {
    draw_with(ctx, params, setter, &mut PresetBar::factory_only(&LIBRARY))
}

pub fn draw_with(
    ctx: &egui::Context,
    params: &PluckParams,
    setter: &ParamSetter,
    bar: &mut PresetBar,
) -> Drawn {
    let controls = Controls::new(setter, SLOT);
    let rect = egui::CentralPanel::default()
        .show(ctx, |ui| {
            let flow = "Stroke ▶ Strings ▶ Body ▶ Output · the sympathetic strings ring along";
            editor::header(ui, "Tumeric Pluck", flow, bar, params, setter);
            let half = (ui.available_width() - SPACING) / 2.0;
            let third = (ui.available_width() - 2.0 * SPACING) / 3.0;
            ui.horizontal_top(|ui| {
                excitation_section(ui, &controls, params, half);
                string_section(ui, &controls, params, ui.available_width());
            });
            ui.horizontal_top(|ui| {
                body_section(ui, &controls, params, third);
                sympathetic_section(ui, &controls, params, third);
                tremolo_section(ui, &controls, params, ui.available_width());
            });
            ui.horizontal_top(|ui| {
                release_section(ui, &controls, params, third);
                pitch_section(ui, &controls, params, third);
                output_section(ui, &controls, params, ui.available_width());
            });
            ui.min_rect()
        })
        .inner;
    controls.finish(rect)
}

/// A section of outer `size` (frame included), its contents in a row.
fn section<'a>(
    controls: &Controls<'a>,
    ui: &mut Ui,
    title: &'a str,
    switch: Option<&'a BoolParam>,
    size: Vec2,
    add: impl FnOnce(&mut Ui),
) {
    controls
        .section(title, switch)
        .min_size(size)
        .show(ui, |ui| {
            // The frame takes a border and a margin either side.
            ui.set_max_width(size.x - 2.0 * (SPACING + 1.0));
            ui.horizontal_top(add);
        });
}

/// How the string is set going, and the harmonics the stroke gives a note.
fn excitation_section(ui: &mut Ui, controls: &Controls, params: &PluckParams, width: f32) {
    let excitation = &params.excitation;
    let strike = excitation.mode.value() == ExcitationParam::Strike;
    let size = vec2(width, TOP_HEIGHT);
    section(controls, ui, "Excitation", None, size, |ui| {
        ui.vertical(|ui| {
            controls
                .selector(ui, &excitation.mode, "Stroke", false)
                .on_hover_text(MODE_HINT);
            ui.horizontal_top(|ui| {
                dimmed(ui, strike, |ui| {
                    controls.knob(ui, &excitation.hardness, "Hardness", HARDNESS_HINT);
                });
                dimmed(ui, !strike, |ui| {
                    controls.knob(ui, &excitation.strike_width, "Hammer", WIDTH_HINT);
                });
                controls.knob(ui, &excitation.position, "Position", POSITION_HINT);
                controls.knob(ui, &excitation.velocity, "Velocity", VELOCITY_HINT);
            });
        });
        ui.add_space(SPACING);
        stroke_preview(ui, params);
    });
}

/// The stroke's harmonics on A3, in dB, with the plucking point's missing harmonics showing.
fn stroke_preview(ui: &mut Ui, params: &PluckParams) {
    let patch = params.patch();
    let levels = excitation::harmonics(
        &patch.excitation,
        PREVIEW_HZ,
        PREVIEW_RATE,
        PREVIEW_HARMONICS,
    );
    let reference = levels.iter().copied().fold(1e-9, f32::max);
    let what = match patch.excitation.mode {
        Excitation::Pluck => "pluck",
        Excitation::Strike => "strike",
    };
    let caption = format!("The {what}'s harmonics on A3");
    bars(ui, &caption, PREVIEW_HARMONICS, |n| {
        let db = 20.0 * (levels[n] / reference).max(1e-6).log10();
        ((db + 48.0) / 48.0).clamp(0.0, 1.0)
    });
}

/// The string, and how long each of its partials rings.
fn string_section(ui: &mut Ui, controls: &Controls, params: &PluckParams, width: f32) {
    let string = &params.string;
    let single = string.courses.value() == 1;
    let size = vec2(width, TOP_HEIGHT);
    section(controls, ui, "String", None, size, |ui| {
        ui.vertical(|ui| {
            ui.horizontal_top(|ui| {
                controls.knob(ui, &string.decay, "Decay", DECAY_HINT);
                controls.knob(ui, &string.damping, "Damping", DAMPING_HINT);
                controls.knob(ui, &string.stiffness, "Stiffness", STIFFNESS_HINT);
            });
            ui.horizontal_top(|ui| {
                controls.knob(ui, &string.courses, "Courses", COURSES_HINT);
                dimmed(ui, single, |ui| {
                    controls.knob(ui, &string.detune, "Detune", DETUNE_HINT);
                    controls.knob(ui, &string.spread, "Spread", SPREAD_HINT);
                });
            });
        });
        ui.add_space(SPACING);
        decay_preview(ui, params);
    });
}

/// Each partial's T60 on A3, placed where the stiffness puts it.
fn decay_preview(ui: &mut Ui, params: &PluckParams) {
    let patch = params.patch();
    let shape = StringShape {
        decay: patch.string.decay,
        damping: patch.string.damping,
        stiffness: patch.string.stiffness,
        release: patch.release.time,
        highest_bend: 1.0,
    };
    let partials = waveguide::partials(PREVIEW_HZ, &shape, PREVIEW_RATE, PREVIEW_HARMONICS);
    let longest = partials[0].t60.clamp(0.1, 60.0);
    let caption = format!(
        "Each partial's ring on A3: {} at the top",
        format_seconds(longest)
    );
    let size = vec2(ui.available_width(), PREVIEW_HEIGHT);
    well(ui, &caption, size, 4.0, |painter, area| {
        // Partials sit at their stretched ratios: stiffness pushes the upper ones right.
        let top = PREVIEW_HARMONICS as f32 + 1.0;
        for partial in &partials {
            let x = area.left() + area.width() * partial.ratio / top;
            if x > area.right() {
                continue;
            }
            let height = (partial.t60 / longest).clamp(0.0, 1.0);
            let y = area.bottom() - height * area.height();
            painter.line_segment(
                [pos2(x, area.bottom()), pos2(x, y)],
                Stroke::new(2.0_f32, palette::ACCENT),
            );
        }
        // The ideal harmonics, for comparison with the stretch.
        for n in 1..=PREVIEW_HARMONICS {
            let x = area.left() + area.width() * n as f32 / top;
            painter.vline(
                x,
                (area.bottom() - 3.0)..=area.bottom(),
                Stroke::new(1.0_f32, palette::PANEL_EDGE),
            );
        }
    });
}

/// The body's kind and amount, and its response.
fn body_section(ui: &mut Ui, controls: &Controls, params: &PluckParams, width: f32) {
    let body = &params.body;
    let off = body.amount.value() == 0.0;
    let size = vec2(width, MIDDLE_HEIGHT);
    section(controls, ui, "Body", None, size, |ui| {
        ui.vertical(|ui| {
            dimmed(ui, off, |ui| {
                controls
                    .selector(ui, &body.body, "Kind", false)
                    .on_hover_text(BODY_HINT);
            });
            ui.horizontal_top(|ui| {
                controls.knob(ui, &body.amount, "Amount", BODY_AMOUNT_HINT);
                dimmed(ui, off, |ui| {
                    body_preview(ui, params, vec2(ui.available_width(), 58.0));
                });
            });
        });
    });
}

/// The body's gain from 40 Hz to 8 kHz.
fn body_preview(ui: &mut Ui, params: &PluckParams, size: Vec2) {
    let kind = params.patch().body.body;
    let caption = "Response, 40 Hz – 8 kHz";
    well(ui, caption, size - vec2(0.0, 14.0), 3.0, |painter, area| {
        let (top_db, span_db) = (12.0, 24.0);
        let y_of = |db: f32| area.top() + (top_db - db) / span_db * area.height();
        painter.hline(
            area.x_range(),
            y_of(0.0),
            Stroke::new(1.0_f32, palette::PANEL_EDGE),
        );
        let points = (0..=80)
            .map(|i| {
                let u = i as f32 / 80.0;
                let hz = 40.0 * 200f32.powf(u);
                let db = body::response_db(kind, hz).clamp(top_db - span_db, top_db);
                pos2(area.left() + u * area.width(), y_of(db))
            })
            .collect();
        painter.line(points, Stroke::new(1.5_f32, palette::ACCENT));
    });
}

/// The open strings: how loud, and how they are tuned.
fn sympathetic_section(ui: &mut Ui, controls: &Controls, params: &PluckParams, width: f32) {
    let sympathetic = &params.sympathetic;
    let off = sympathetic.amount.value() == 0.0;
    let size = vec2(width, MIDDLE_HEIGHT);
    section(controls, ui, "Sympathetic strings", None, size, |ui| {
        controls.knob(ui, &sympathetic.amount, "Amount", SYMPATHETIC_HINT);
        dimmed(ui, off, |ui| {
            ui.vertical(|ui| {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().combo_width = 56.0;
                    controls
                        .selector(ui, &sympathetic.root, "Root", true)
                        .on_hover_text(ROOT_HINT);
                    ui.spacing_mut().combo_width = 100.0;
                    controls
                        .selector(ui, &sympathetic.set, "Set", true)
                        .on_hover_text(SET_HINT);
                });
                let patch = params.patch().sympathetic;
                let names: Vec<String> = Sympathetic::frequencies(&patch).map(note_name).collect();
                let text = format!("Tuned to {}", names.join(" "));
                ui.add(
                    egui::Label::new(RichText::new(text).small().color(palette::TEXT_DIM)).wrap(),
                );
            });
        });
    });
}

/// Damper or let ring.
fn release_section(ui: &mut Ui, controls: &Controls, params: &PluckParams, width: f32) {
    let release = &params.release;
    let ringing = release.let_ring.value();
    let size = vec2(width, BOTTOM_HEIGHT);
    section(controls, ui, "Release", None, size, |ui| {
        dimmed(ui, ringing, |ui| {
            controls.knob(ui, &release.time, "Damper", RELEASE_HINT);
        });
        ui.vertical(|ui| {
            ui.add_space(16.0);
            controls.toggle(ui, &release.let_ring, "Let ring", LET_RING_HINT);
        });
    });
}

/// Plucking held notes again and again.
fn tremolo_section(ui: &mut Ui, controls: &Controls, params: &PluckParams, width: f32) {
    let tremolo = &params.tremolo;
    let (switch, size) = (Some(&tremolo.enabled), vec2(width, MIDDLE_HEIGHT));
    section(controls, ui, "Tremolo picking", switch, size, |ui| {
        if tremolo.sync.value() {
            controls.knob(ui, &tremolo.division, "Stroke", DIVISION_HINT);
        } else {
            controls.knob(ui, &tremolo.rate, "Rate", RATE_HINT);
        }
        ui.vertical(|ui| {
            ui.add_space(16.0);
            controls.toggle(ui, &tremolo.sync, "Sync", SYNC_HINT);
        });
        controls.knob(ui, &tremolo.humanize, "Humanize", HUMANIZE_HINT);
    });
}

fn pitch_section(ui: &mut Ui, controls: &Controls, params: &PluckParams, width: f32) {
    let (pitch, vibrato) = (&params.pitch, &params.vibrato);
    let still = vibrato.depth.value() == 0.0;
    let size = vec2(width, BOTTOM_HEIGHT);
    section(controls, ui, "Pitch", None, size, |ui| {
        controls.knob(ui, &pitch.bend_range, "Bend", BEND_HINT);
        controls.knob(ui, &vibrato.depth, "Vibrato", VIBRATO_HINT);
        dimmed(ui, still, |ui| {
            controls.knob(ui, &vibrato.rate, "Rate", "Vibrato cycles per second");
            controls.knob(ui, &vibrato.delay, "Delay", VIBRATO_DELAY_HINT);
        });
    });
}

fn output_section(ui: &mut Ui, controls: &Controls, params: &PluckParams, width: f32) {
    let output = &params.output;
    let size = vec2(width, BOTTOM_HEIGHT);
    section(controls, ui, "Output", None, size, |ui| {
        controls.knob(ui, &output.level, "Level", "The instrument's output level");
        controls.knob(ui, &output.width, "Width", WIDTH_OUT_HINT);
    });
}

/// A captioned well of vertical bars, one per harmonic, `height(n)` 0..1 for harmonic n + 1.
fn bars(ui: &mut Ui, caption: &str, count: usize, height: impl Fn(usize) -> f32) {
    let size = vec2(ui.available_width(), PREVIEW_HEIGHT);
    let font = TextStyle::Small.resolve(ui.style());
    well(ui, caption, size, 4.0, |painter, area| {
        let step = area.width() / (count as f32 + 1.0);
        for n in 0..count {
            let x = area.left() + step * (n + 1) as f32;
            let y = area.bottom() - height(n) * area.height();
            painter.line_segment(
                [pos2(x, area.bottom()), pos2(x, y)],
                Stroke::new(2.0_f32, palette::ACCENT),
            );
        }
        painter.text(
            area.right_top(),
            Align2::RIGHT_TOP,
            "0 to −48 dB",
            font,
            palette::TEXT_DIM,
        );
    });
}

/// A well `size` big under a small caption; `draw` paints it, `margin` inside its edge.
fn well(ui: &mut Ui, caption: &str, size: Vec2, margin: f32, draw: impl FnOnce(&Painter, Rect)) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        ui.label(RichText::new(caption).small().color(palette::TEXT_DIM));
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(3), palette::WELL);
        draw(painter, rect.shrink(margin));
    });
}

/// "G3", "D♯4": the nearest equal-tempered note.
fn note_name(hz: f32) -> String {
    const NAMES: [&str; 12] = [
        "C", "C♯", "D", "E♭", "E", "F", "F♯", "G", "A♭", "A", "B♭", "B",
    ];
    let key = (69.0 + 12.0 * (hz / 440.0).log2()).round() as i32;
    format!("{}{}", NAMES[key.rem_euclid(12) as usize], key / 12 - 1)
}

fn format_seconds(seconds: f32) -> String {
    if seconds < 1.0 {
        format!("{:.0} ms", seconds * 1000.0)
    } else {
        format!("{seconds:.1} s")
    }
}

const MODE_HINT: &str = "Pluck: a finger or plectrum pulls the string and lets go. Strike: a \
                         hammer hits it, as on a dulcimer";
const HARDNESS_HINT: &str = "Pluck: from a soft fingertip (dark) to a hard plectrum (bright)";
const WIDTH_HINT: &str = "Strike: how long the hammer touches the string. Shorter is a harder, \
                          brighter hammer";
const POSITION_HINT: &str = "Where the string is plucked or struck, from the bridge. At 1/n of the \
                             string the n-th harmonic is missing: 20 % takes out the 5th";
const VELOCITY_HINT: &str = "How much velocity sets the level and the brightness; 0 plays every \
                             note alike";
const DECAY_HINT: &str = "How long the fundamental rings, to -60 dB: the same on every key";
const DAMPING_HINT: &str = "How much faster the higher partials die than the fundamental";
const STIFFNESS_HINT: &str = "Inharmonicity B: stretches the partials upwards like a stiff steel \
                              string's. 0 is a perfectly flexible string";
const COURSES_HINT: &str = "Strings per note: single, a lute's or mandolin's double course, a \
                            dulcimer's triple";
const DETUNE_HINT: &str = "Cents between the strings of a course: they beat against each other";
const SPREAD_HINT: &str = "Pans the strings of a course apart";
const BODY_HINT: &str = "Lute: round back, warm low mids. Harp: an open soundboard. Box: a \
                         dulcimer's or kantele's bright box. Bass: a low air mode";
const BODY_AMOUNT_HINT: &str = "The body against the bare string";
const SYMPATHETIC_HINT: &str = "Open strings that are never played, ringing along with the notes \
                                that share their pitches. 0 switches them off";
const ROOT_HINT: &str = "The lowest open string, from C3 to B3";
const SET_HINT: &str = "How the open strings are tuned upwards from the root";
const RELEASE_HINT: &str = "How fast the damper mutes the string after the key goes up, to -60 \
                            dB, the highs first";
const LET_RING_HINT: &str = "No damper: notes ring out at their own decay, as on a harp, kantele \
                             or dulcimer";
const DIVISION_HINT: &str = "Time between strokes at the host tempo";
const RATE_HINT: &str = "Strokes per second";
const SYNC_HINT: &str = "Follow the host tempo";
const HUMANIZE_HINT: &str = "Random variation in each stroke's timing and level. Strokes \
                             alternate down and up either way";
const BEND_HINT: &str = "How far the pitch wheel bends, either way";
const VIBRATO_HINT: &str = "Vibrato depth either way; 0 is off";
const VIBRATO_DELAY_HINT: &str = "Wait after the note starts; the vibrato then fades in";
const WIDTH_OUT_HINT: &str = "Stereo width: 0 is mono, 100 % as played";

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use nih_plug::prelude::{ParamPtr, Params};
    use pluck_core::{Body, Patch, SympatheticSet};
    use plugin_ui::testing::Headless;

    use super::*;

    /// The layouts to look at: the init patch, everything switched on, and the other modes.
    fn layouts() -> Vec<(&'static str, Patch)> {
        let mut busy = Patch::default();
        busy.excitation.mode = Excitation::Strike;
        busy.string.courses = 3;
        busy.string.stiffness = 1e-3;
        busy.tremolo.enabled = true;
        busy.body.body = Body::Bass;
        busy.body.amount = 1.0;
        busy.sympathetic.amount = 1.0;
        busy.sympathetic.set = SympatheticSet::Pentatonic;
        busy.pitch.vibrato_cents = 20.0;
        let mut synced = Patch::default();
        synced.tremolo.enabled = true;
        synced.tremolo.sync = true;
        synced.release.let_ring = true;
        vec![
            ("default", Patch::default()),
            ("busy", busy),
            ("synced", synced),
        ]
    }

    fn bound(params: &PluckParams) -> Vec<ParamPtr> {
        let mut editor = Headless::new(SIZE.0, SIZE.1);
        let mut bound = Vec::new();
        editor.frame(Vec::new(), |ctx, setter| {
            bound = draw(ctx, params, setter).bound
        });
        bound
    }

    /// A parameter's position in the map, comparable across parameter instances.
    fn index_of(params: &PluckParams, ptr: ParamPtr) -> usize {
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
            let params = PluckParams::with_defaults(&patch);
            let bound = bound(&params);
            let unique: HashSet<usize> = bound.iter().map(|ptr| index_of(&params, *ptr)).collect();
            assert_eq!(
                unique.len(),
                bound.len(),
                "{name}: a parameter has two controls"
            );
            seen.extend(unique);
        }
        // Tremolo Rate and Division share one knob slot, so each layout shows one of them.
        let ids = PluckParams::default().param_map();
        let missing: Vec<&str> = (0..ids.len())
            .filter(|index| !seen.contains(index))
            .map(|index| ids[index].0.as_str())
            .collect();
        assert!(missing.is_empty(), "no control for {missing:?}");

        let window = Rect::from_min_size(egui::Pos2::ZERO, vec2(SIZE.0 as f32, SIZE.1 as f32));
        let margin = SPACING;
        let layouts = layouts()
            .into_iter()
            .map(|(name, patch)| (name.to_owned(), PluckParams::with_defaults(&patch)));
        // Every factory preset, its name in the preset bar.
        let presets = crate::presets::factory().into_iter().map(|preset| {
            let params = PluckParams::with_defaults(&crate::presets::patch(&preset));
            params.preset.set(&preset.name, "");
            let stem = preset.name.to_lowercase().replace(' ', "-");
            (format!("preset-{stem}"), params)
        });
        for (name, params) in layouts.chain(presets) {
            let mut editor = Headless::new(SIZE.0, SIZE.1);
            let mut used = Rect::NOTHING;
            let image = editor.render(|ctx, setter| used = draw(ctx, &params, setter).rect);
            if let Ok(directory) = std::env::var("PLUCK_SYNTH_SNAPSHOTS") {
                image
                    .write_ppm(format!("{directory}/pluck-editor-{name}.ppm"))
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

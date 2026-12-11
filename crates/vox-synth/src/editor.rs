//! The editor: what is said on top, who says it below.
//!
//! ```text
//! | Say: the word, its spelling, how it is said    | the word laid out in time      |
//! | Character: gender, depth, age, mood            | Voice: the folds and the nose  |
//! | Pitch: in tune, bend, vibrato                  | Output                         |
//! ```

use std::sync::Arc;

use nih_plug::prelude::{BoolParam, Editor, ParamSetter};
use plugin_ui::controls::{dimmed, fixed_width};
use plugin_ui::egui::{
    self, Align, Align2, Color32, CornerRadius, FontId, Id, Mesh, Painter, Pos2, Rect, RichText,
    Sense, Stroke, TextEdit, TextStyle, Ui, Vec2, pos2, vec2,
};
use plugin_ui::format::format_milliseconds;
use plugin_ui::theme::{SPACING, palette};
use plugin_ui::{Controls, Drawn, PresetBar, editor};
use vox_core::performer::{Frame, Performer};
use vox_core::phone::Phone;
use vox_core::score::{Drive, Score};
use vox_core::{Mood, Timbre, Utterance, Word, key_hz, limits};

use crate::params::{MoodParam, VoxParams, WordParam};
use crate::presets::LIBRARY;

/// Editor size in logical pixels.
pub const SIZE: (u32, u32) = (1000, 540);

/// Every knob gets a slot this wide, so knob columns line up across rows and sections.
const SLOT: f32 = 64.0;
/// Outer heights of the rows, frames included.
const SAY_HEIGHT: f32 = 236.0;
const ROW_HEIGHT: f32 = 120.0;
/// The preview's well, under its line of text.
const PREVIEW_HEIGHT: f32 = 168.0;
/// The Say section's controls, left of the preview.
const SAY_CONTROLS: f32 = 5.0 * SLOT + 80.0;
const WORD_LIST_WIDTH: f32 = 132.0;
const MOOD_LIST_WIDTH: f32 = 112.0;
/// The spelling is the one thing typed here: a size larger than the rest.
const SPELLING_FONT: f32 = 16.0;
/// The preview follows the word in steps of this many milliseconds...
const STEP_MS: f32 = 2.0;
/// ...over at least this long, so that lengths compare from word to word.
const SHORTEST_SPAN_MS: f32 = 1000.0;
/// The preview's labels, left of its bands.
const LABELS_WIDTH: f32 = 50.0;
/// The melody's band spans this many semitones either way of the speaking pitch.
const MELODY_SEMITONES: f32 = 12.0;
/// The mouth's band: the first two formants up to this.
const FORMANT_TOP_HZ: f32 = 3000.0;
/// The drive levels' band tops out here.
const LEVEL_TOP: f32 = 1.2;

const VOICE_COLOUR: Color32 = palette::ACCENT;
const BREATH_COLOUR: Color32 = palette::OFF;
const HISS_COLOUR: Color32 = palette::TEXT;
const MELODY_COLOUR: Color32 = palette::HIGHLIGHT;
const FORMANT_COLOUR: Color32 = palette::TEXT_DIM;

pub fn create(params: Arc<VoxParams>) -> Option<Box<dyn Editor>> {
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
pub fn draw(ctx: &egui::Context, params: &VoxParams, setter: &ParamSetter) -> Drawn {
    draw_with(ctx, params, setter, &mut PresetBar::factory_only(&LIBRARY))
}

pub fn draw_with(
    ctx: &egui::Context,
    params: &VoxParams,
    setter: &ParamSetter,
    bar: &mut PresetBar,
) -> Drawn {
    let controls = Controls::new(setter, SLOT);
    let rect = egui::CentralPanel::default()
        .show(ctx, |ui| {
            let flow =
                "Folds ▶ Mouth ▶ Output · the word moves the mouth, the character colours it";
            editor::header(ui, "Tumeric Vox", flow, bar, params, setter);
            let half = (ui.available_width() - SPACING) / 2.0;
            say_section(ui, &controls, params, ui.available_width());
            ui.horizontal_top(|ui| {
                character_section(ui, &controls, params, half);
                voice_section(ui, &controls, params, ui.available_width());
            });
            ui.horizontal_top(|ui| {
                pitch_section(ui, &controls, params, half);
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
    size: Vec2,
    add: impl FnOnce(&mut Ui),
) {
    controls.section(title, None).min_size(size).show(ui, |ui| {
        // The frame takes a border and a margin either side.
        ui.set_max_width(size.x - 2.0 * (SPACING + 1.0));
        ui.horizontal_top(add);
    });
}

/// A switch lined up with the knobs beside it.
fn toggle(ui: &mut Ui, controls: &Controls, param: &BoolParam, label: &str, hint: &str) {
    ui.vertical(|ui| {
        ui.add_space(18.0);
        controls.toggle(ui, param, label, hint);
    });
}

/// A small label above a control, as the knobs and lists have.
fn caption(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).small().color(palette::TEXT_DIM));
}

/// The word, its spelling, how it is said, and the word laid out in time.
fn say_section(ui: &mut Ui, controls: &Controls, params: &VoxParams, width: f32) {
    let speech = &params.speech;
    let in_tune = params.pitch.in_tune.value();
    let size = vec2(width, SAY_HEIGHT);
    section(controls, ui, "Say", size, |ui| {
        fixed_width(ui, SAY_CONTROLS, Align::Min, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().combo_width = WORD_LIST_WIDTH;
                controls
                    .selector(ui, &speech.word, "Word", true)
                    .on_hover_text(WORD_HINT);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    caption(ui, "Spelling");
                    spelling(ui, controls, params, ui.available_width());
                });
            });
            ui.add_space(SPACING);
            ui.horizontal_top(|ui| {
                controls.knob(ui, &speech.speed, "Speed", SPEED_HINT);
                dimmed(ui, in_tune, |ui| {
                    controls.knob(ui, &speech.expression, "Expression", EXPRESSION_HINT);
                    controls.knob(ui, &speech.inflection, "Inflection", INFLECTION_HINT);
                });
                controls.knob(ui, &speech.clarity, "Clarity", CLARITY_HINT);
                controls.knob(ui, &speech.variation, "Variation", VARIATION_HINT);
                toggle(ui, controls, &speech.hold, "Hold", HOLD_HINT);
            });
            ui.add_space(SPACING);
            ui.spacing_mut().item_spacing.y = 4.0;
            for line in NOTATION {
                ui.label(RichText::new(line).color(palette::TEXT_DIM));
            }
        });
        ui.add_space(SPACING);
        word_preview(ui, params);
    });
}

/// The spelling of the current word. Typing in it says the typed text instead: it becomes the
/// custom word and the word switches to Custom.
fn spelling(ui: &mut Ui, controls: &Controls, params: &VoxParams, width: f32) {
    let id = spelling_id();
    // While the box has focus it shows what is typed, even before the host has switched the
    // word to Custom.
    let draft = id.with("draft");
    let word = params.speech.word.value().0;
    let mut text = ui
        .data(|data| data.get_temp::<String>(draft))
        .unwrap_or_else(|| match word.notation() {
            Some(notation) => notation.to_owned(),
            None => params.custom_word.text(),
        });
    let response = ui.add(
        TextEdit::singleline(&mut text)
            .id(id)
            .font(FontId::proportional(SPELLING_FONT))
            .hint_text("type a word")
            .desired_width(width),
    );
    if response.changed() {
        params.custom_word.set_text(&text);
        if word != Word::Custom {
            let param = &params.speech.word;
            controls.setter.begin_set_parameter(param);
            controls
                .setter
                .set_parameter(param, WordParam(Word::Custom));
            controls.setter.end_set_parameter(param);
        }
    }
    if response.has_focus() {
        ui.data_mut(|data| data.insert_temp(draft, text));
    } else {
        ui.data_mut(|data| data.remove::<String>(draft));
    }
    response.on_hover_text(SPELLING_HINT);
}

fn spelling_id() -> Id {
    Id::new("vox-spelling")
}

/// What a note says now, laid out as the synth lays it out: the sounds, the melody, the
/// first two formants and the levels, over time.
fn word_preview(ui: &mut Ui, params: &VoxParams) {
    let patch = params.patch().sanitized();
    let timbre = patch.timbre();
    let utterance = match patch.speech.word {
        Word::Custom => params.custom_word.current().1,
        word => word.utterance(),
    };
    let starts = Score::sound_starts(&utterance, &timbre);
    let sounds = utterance.segments().len();
    let length = starts[sounds];
    let span = (length + 200.0).max(SHORTEST_SPAN_MS);
    let frames = perform(Score::compile(&utterance, &timbre), span);

    let in_tune = patch.pitch.in_tune;
    let middle_c = if in_tune { 0.0 } else { timbre.pitch };
    let hz = limits::FUNDAMENTAL_HZ.clamp(key_hz(60.0 + middle_c));
    let whisper = timbre.whisper();
    let length = format_milliseconds(length);
    let summary = if utterance.is_empty() {
        "Nothing to say: pick a word or type one".to_owned()
    } else if whisper > 0.99 {
        format!("Whispers, with no pitch · lasts {length}")
    } else {
        let how = if in_tune { "Sings" } else { "Speaks" };
        format!("{how} at {hz:.0} Hz on middle C · lasts {length}")
    };

    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        ui.label(RichText::new(summary).color(palette::TEXT));
        let size = vec2(ui.available_width(), PREVIEW_HEIGHT);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(3), palette::WELL);
        let inside = rect.shrink(6.0);
        let area = inside.with_min_x(inside.left() + LABELS_WIDTH);
        let x_of = |ms: f32| area.left() + area.width() * ms / span;
        let bands = Bands::of(area, ui);
        draw_labels(ui, painter, &bands, inside.left());
        draw_ticks(painter, &bands, span, x_of);
        let columns: Vec<(f32, &Frame)> = frames
            .iter()
            .enumerate()
            .map(|(i, frame)| (x_of(i as f32 * STEP_MS), frame))
            .collect();
        // What the folds would voice is whispered instead: breath through the same mouth.
        let heard: Vec<(f32, Drive)> = columns
            .iter()
            .map(|&(x, frame)| {
                let mut drive = frame.drive;
                drive.breath += whisper * drive.voice;
                drive.voice *= 1.0 - whisper;
                (x, drive)
            })
            .collect();
        draw_melody(painter, bands.melody, &columns, &heard, in_tune);
        draw_formants(painter, bands.mouth, &columns, &timbre);
        draw_levels(painter, bands.levels, &heard);
        draw_sounds(ui, painter, bands.sounds, &utterance, &starts, x_of);
    });
}

/// Where each part of the preview goes, top to bottom.
struct Bands {
    melody: Rect,
    mouth: Rect,
    levels: Rect,
    sounds: Rect,
}

impl Bands {
    fn of(area: Rect, ui: &Ui) -> Self {
        let letters = ui.text_style_height(&TextStyle::Body) + 2.0;
        let rest = area.height() - letters - 2.0 * SPACING;
        let mut top = area.top();
        let mut band = |share: f32| {
            let rect = Rect::from_x_y_ranges(area.x_range(), top..=top + share * rest);
            top = rect.bottom() + SPACING;
            rect
        };
        let melody = band(0.38);
        let mouth = band(0.24);
        let levels = band(0.38);
        let sounds = Rect::from_x_y_ranges(area.x_range(), levels.bottom()..=area.bottom());
        Self {
            melody,
            mouth,
            levels,
            sounds,
        }
    }
}

/// The voice at every step over `span` milliseconds, the key released at once.
fn perform(score: Score, span: f32) -> Vec<Frame> {
    let mut performer = Performer::new();
    performer.start(score, false);
    let steps = (span / STEP_MS).ceil() as usize;
    (0..steps).map(|_| performer.advance(STEP_MS)).collect()
}

/// What each band shows, in its colours, left of it.
fn draw_labels(ui: &Ui, painter: &Painter, bands: &Bands, left: f32) {
    let font = TextStyle::Small.resolve(ui.style());
    let label = |y: f32, text: &str, colour: Color32| {
        let at = pos2(left, y);
        painter.text(at, Align2::LEFT_CENTER, text, font.clone(), colour);
    };
    label(bands.melody.center().y, "melody", MELODY_COLOUR);
    label(bands.mouth.center().y, "mouth", FORMANT_COLOUR);
    let line = ui.text_style_height(&TextStyle::Small);
    let middle = bands.levels.center().y;
    label(middle - line, "voice", VOICE_COLOUR);
    label(middle, "breath", BREATH_COLOUR);
    label(middle + line, "hiss", HISS_COLOUR);
    label(bands.sounds.center().y, "sounds", palette::TEXT_DIM);
}

/// A faint line every 100 ms, stronger every half second.
fn draw_ticks(painter: &Painter, bands: &Bands, span: f32, x_of: impl Fn(f32) -> f32) {
    let y = bands.melody.top()..=bands.levels.bottom();
    for tick in 1..=(span / 100.0) as usize {
        let colour = if tick % 5 == 0 {
            palette::PANEL_EDGE
        } else {
            palette::PANEL
        };
        painter.vline(
            x_of(tick as f32 * 100.0),
            y.clone(),
            Stroke::new(1.0_f32, colour),
        );
    }
}

/// The pitch around the speaking pitch, bright where the voice sounds (`heard`). In tune there
/// is no melody: every key sings its own pitch.
fn draw_melody(
    painter: &Painter,
    band: Rect,
    columns: &[(f32, &Frame)],
    heard: &[(f32, Drive)],
    in_tune: bool,
) {
    let y_of = |semitones: f32| {
        let share = (semitones / MELODY_SEMITONES).clamp(-1.0, 1.0);
        band.center().y - share * band.height() / 2.0
    };
    painter.hline(
        band.x_range(),
        y_of(0.0),
        Stroke::new(1.0_f32, palette::PANEL_EDGE),
    );
    let point = |&(x, frame): &(f32, &Frame)| {
        let semitones = if in_tune { 0.0 } else { frame.pitch };
        pos2(x, y_of(semitones))
    };
    let faint = Stroke::new(1.0_f32, MELODY_COLOUR.gamma_multiply(0.35));
    painter.line(columns.iter().map(point).collect(), faint);
    let voiced = heard.iter().map(|(_, drive)| drive.voice > 0.05);
    let points = columns.iter().map(point).zip(voiced);
    draw_runs(painter, points, Stroke::new(2.5_f32, MELODY_COLOUR));
}

/// The first two formants in this voice's mouth, where something sounds.
fn draw_formants(painter: &Painter, band: Rect, columns: &[(f32, &Frame)], timbre: &Timbre) {
    let y_of = |hz: f32| band.bottom() - (hz / FORMANT_TOP_HZ).clamp(0.0, 1.0) * band.height();
    painter.hline(
        band.x_range(),
        band.bottom(),
        Stroke::new(1.0_f32, palette::PANEL),
    );
    let sounding = |frame: &Frame| {
        let drive = &frame.drive;
        drive.voice + drive.breath + drive.hiss > 0.05
    };
    // As the voice scales them: a jaw lifts the first, a smile the rest.
    for (formant, lift) in [(0, timbre.jaw), (1, timbre.smile)] {
        let point = |&(x, frame): &(f32, &Frame)| {
            let hz = frame.shape.formants[formant] * timbre.size * (1.0 + lift);
            pos2(x, y_of(hz))
        };
        let points = columns
            .iter()
            .map(|column| (point(column), sounding(column.1)));
        draw_runs(painter, points, Stroke::new(2.0_f32, FORMANT_COLOUR));
    }
}

/// A line through the points, broken where they are not shown.
fn draw_runs(painter: &Painter, points: impl Iterator<Item = (Pos2, bool)>, stroke: Stroke) {
    let mut run = Vec::new();
    for (point, shown) in points {
        if shown {
            run.push(point);
        } else if !run.is_empty() {
            painter.line(std::mem::take(&mut run), stroke);
        }
    }
    if !run.is_empty() {
        painter.line(run, stroke);
    }
}

/// The voice, the breath and the hiss, as filled areas.
fn draw_levels(painter: &Painter, band: Rect, heard: &[(f32, Drive)]) {
    let y_of = |level: f32| band.bottom() - (level / LEVEL_TOP).clamp(0.0, 1.0) * band.height();
    // Breath, hiss and voice, the voice on top.
    let level = |drive: &Drive, layer: usize| [drive.breath, drive.hiss, drive.voice][layer];
    let colours = [
        BREATH_COLOUR.gamma_multiply(0.8),
        HISS_COLOUR.gamma_multiply(0.6),
        VOICE_COLOUR.gamma_multiply(0.85),
    ];
    for (layer, colour) in colours.into_iter().enumerate() {
        let mut mesh = Mesh::default();
        for pair in heard.windows(2) {
            let [(x0, a), (x1, b)] = [&pair[0], &pair[1]];
            let corners = [
                pos2(*x0, band.bottom()),
                pos2(*x0, y_of(level(a, layer))),
                pos2(*x1, y_of(level(b, layer))),
                pos2(*x1, band.bottom()),
            ];
            quad(&mut mesh, corners, colour);
        }
        painter.add(mesh);
    }
    painter.hline(
        band.x_range(),
        band.bottom(),
        Stroke::new(1.0_f32, palette::PANEL_EDGE),
    );
}

fn quad(mesh: &mut Mesh, corners: [Pos2; 4], colour: Color32) {
    let first = mesh.vertices.len() as u32;
    for corner in corners {
        mesh.colored_vertex(corner, colour);
    }
    mesh.add_triangle(first, first + 1, first + 2);
    mesh.add_triangle(first, first + 2, first + 3);
}

/// Each sound's letter in the middle of its time; the stressed syllable's in the accent.
fn draw_sounds(
    ui: &Ui,
    painter: &Painter,
    band: Rect,
    utterance: &Utterance,
    starts: &[f32],
    x_of: impl Fn(f32) -> f32,
) {
    let font = TextStyle::Body.resolve(ui.style());
    for (index, segment) in utterance.segments().iter().enumerate() {
        let x = x_of((starts[index] + starts[index + 1]) / 2.0);
        let colour = if segment.syllable == utterance.stressed {
            palette::ACCENT_BRIGHT
        } else {
            palette::TEXT
        };
        painter.text(
            pos2(x, band.bottom()),
            Align2::CENTER_BOTTOM,
            letter(segment.phone),
            font.clone(),
            colour,
        );
        if index > 0 {
            let x = x_of(starts[index]);
            let y = band.top() + 2.0..=band.bottom() - 2.0;
            painter.vline(x, y, Stroke::new(1.0_f32, palette::PANEL_EDGE));
        }
    }
}

/// How the notation writes a sound.
fn letter(phone: Phone) -> &'static str {
    use Phone::*;
    match phone {
        A => "a",
        E => "e",
        I => "i",
        O => "o",
        U => "u",
        Y => "y",
        Ae => "ä",
        Oe => "ö",
        Schwa => "@",
        J => "j",
        W => "w",
        V => "v",
        L => "l",
        R => "r",
        M => "m",
        N => "n",
        Ng => "ng",
        H => "h",
        S => "s",
        Sh => "sh",
        F => "f",
        Z => "z",
        P => "p",
        T => "t",
        K => "k",
        B => "b",
        D => "d",
        G => "g",
        Stop => "'",
        Pause => "",
    }
}

/// Who speaks: the sliders that move several things at once.
fn character_section(ui: &mut Ui, controls: &Controls, params: &VoxParams, width: f32) {
    let character = &params.character;
    let neutral = character.mood.value() == MoodParam::from(Mood::Neutral);
    let size = vec2(width, ROW_HEIGHT);
    section(controls, ui, "Character", size, |ui| {
        controls.knob(ui, &character.gender, "Gender", GENDER_HINT);
        controls.knob(ui, &character.depth, "Depth", DEPTH_HINT);
        controls.knob(ui, &character.age, "Age", AGE_HINT);
        ui.add_space(SPACING);
        ui.vertical(|ui| {
            ui.spacing_mut().combo_width = MOOD_LIST_WIDTH;
            controls
                .selector(ui, &character.mood, "Mood", true)
                .on_hover_text(MOOD_HINT);
        });
        dimmed(ui, neutral, |ui| {
            controls.knob(ui, &character.amount, "Amount", AMOUNT_HINT);
        });
    });
}

/// The folds and the nose, on top of what the character makes of them.
fn voice_section(ui: &mut Ui, controls: &Controls, params: &VoxParams, width: f32) {
    let source = &params.source;
    let in_tune = params.pitch.in_tune.value();
    let size = vec2(width, ROW_HEIGHT);
    section(controls, ui, "Voice", size, |ui| {
        dimmed(ui, in_tune, |ui| {
            controls.knob(ui, &source.pitch, "Pitch", PITCH_HINT);
        });
        controls.knob(ui, &source.tension, "Tension", TENSION_HINT);
        controls.knob(ui, &source.breath, "Breath", BREATH_HINT);
        controls.knob(ui, &source.roughness, "Rough", ROUGH_HINT);
        controls.knob(ui, &source.creak, "Creak", CREAK_HINT);
        controls.knob(ui, &source.nasal, "Nasal", NASAL_HINT);
    });
}

fn pitch_section(ui: &mut Ui, controls: &Controls, params: &VoxParams, width: f32) {
    let (pitch, vibrato) = (&params.pitch, &params.vibrato);
    let still = vibrato.depth.value() == 0.0;
    let size = vec2(width, ROW_HEIGHT);
    section(controls, ui, "Pitch", size, |ui| {
        toggle(ui, controls, &pitch.in_tune, "In tune", IN_TUNE_HINT);
        ui.add_space(SPACING);
        controls.knob(ui, &pitch.bend_range, "Bend", BEND_HINT);
        controls.knob(ui, &vibrato.depth, "Vibrato", VIBRATO_HINT);
        dimmed(ui, still, |ui| {
            controls.knob(ui, &vibrato.rate, "Rate", "Vibrato cycles per second");
            controls.knob(ui, &vibrato.delay, "Delay", VIBRATO_DELAY_HINT);
        });
    });
}

fn output_section(ui: &mut Ui, controls: &Controls, params: &VoxParams, width: f32) {
    let output = &params.output;
    let size = vec2(width, ROW_HEIGHT);
    section(controls, ui, "Output", size, |ui| {
        controls.knob(ui, &output.level, "Level", "The voice's output level");
        ui.add_space(SPACING);
        toggle(ui, controls, &output.solo, "Solo", SOLO_HINT);
    });
}

/// The spelling in brief, under the Say controls; the spelling box's hint has it all.
const NOTATION: [&str; 3] = [
    "One letter per sound: moi, h@lOu (@ is \"uh\")",
    "aa is long, a Capital is stressed",
    "End with . ? ! , ~ or … for the tune",
];

const WORD_HINT: &str = "What a note says. Pick a word here, or type your own in Spelling";
const SPELLING_HINT: &str = "The word as the voice reads it: one letter per sound, as Finnish is \
                             spelled (moi, hei!, h@lOu). Type here to say your own word. @ is \
                             \"uh\", a doubled letter is long, a capital marks the stress, and \
                             the last mark sets the tune: . falls, ? rises, ! stresses, , hangs, \
                             ~ lilts, … trails off";
const SPEED_HINT: &str = "How fast the word is said; 100 % is normal";
const EXPRESSION_HINT: &str = "How far the pitch moves with the melody: 0 is a monotone, 200 % \
                               theatrical";
const INFLECTION_HINT: &str = "Ends the word lower (-) or higher (+) than its own melody";
const CLARITY_HINT: &str = "Mumbled at 0, crisp at 100 %: how fully the mouth reaches each sound";
const VARIATION_HINT: &str = "How much each note differs from the last in pitch, pace and melody";
const HOLD_HINT: &str = "A held key holds the word's main sound; the rest follows when you let go";
const GENDER_HINT: &str = "Masculine (-) to feminine (+): pitch, mouth size and breathiness \
                           move together";
const DEPTH_HINT: &str = "A small, thin voice (-) to a big, deep one (+): mostly the size of \
                          the mouth, some pitch";
const AGE_HINT: &str = "A small child (-100 %), an adult (0) or very old (+100 %): pitch, mouth \
                        size, pace, tremble and breath";
const MOOD_HINT: &str = "How the voice feels: moves pitch, melody, pace, tension, breath and \
                         roughness all at once";
const AMOUNT_HINT: &str = "How strongly the mood shows; above 100 % it is exaggerated";
const PITCH_HINT: &str = "Semitones up or down from the character's own speaking pitch";
const TENSION_HINT: &str = "Lax and soft (0) to pressed and bright (100 %)";
const BREATH_HINT: &str = "Air in the voice; near the top it becomes a whisper";
const ROUGH_HINT: &str = "A hoarse, uneven voice";
const CREAK_HINT: &str = "A creaky voice, down to a slow rattle (vocal fry)";
const NASAL_HINT: &str = "How much of the voice goes through the nose";
const IN_TUNE_HINT: &str = "Sing each key's exact pitch, with no speaking pitch and no melody: \
                            for tunes and choirs";
const BEND_HINT: &str = "How far the pitch wheel bends, either way";
const VIBRATO_HINT: &str = "Vibrato depth either way; 0 is off";
const VIBRATO_DELAY_HINT: &str = "Wait after the note starts; the vibrato then fades in";
const SOLO_HINT: &str = "One mouth: a new note cuts the one before. Off: up to six voices at \
                         once, like a choir";

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use nih_plug::prelude::{ParamPtr, Params};

    use plugin_ui::testing::Headless;
    use vox_core::Patch;

    use super::*;

    /// The layouts to look at: the init patch, everything switched on, and a custom word with
    /// nothing typed yet.
    fn layouts() -> Vec<(&'static str, VoxParams)> {
        let mut busy = Patch::default();
        busy.character.mood = Mood::Excited;
        busy.speech.word = Word::Custom;
        busy.speech.hold = true;
        busy.pitch.in_tune = true;
        busy.pitch.vibrato_cents = 30.0;
        busy.output.solo = false;
        let busy_params = VoxParams::with_defaults(&busy);
        busy_params
            .custom_word
            .set_text("No niin, mitäs tänne kuuluu? ");
        let mut empty = Patch::default();
        empty.speech.word = Word::Custom;
        vec![
            ("default", VoxParams::default()),
            ("busy", busy_params),
            ("empty", VoxParams::with_defaults(&empty)),
        ]
    }

    fn bound(params: &VoxParams) -> Vec<ParamPtr> {
        let mut editor = Headless::new(SIZE.0, SIZE.1);
        let mut bound = Vec::new();
        editor.frame(Vec::new(), |ctx, setter| {
            bound = draw(ctx, params, setter).bound
        });
        bound
    }

    /// Every layout binds each parameter to exactly one control, and every layout and factory
    /// preset fills the window without overflowing it.
    #[test]
    fn every_parameter_has_one_control_and_every_layout_fits_the_window() {
        let ids = VoxParams::default().param_map();
        for (name, params) in layouts() {
            let bound = bound(&params);
            let map = params.param_map();
            let index_of = |ptr: &ParamPtr| map.iter().position(|(_, p, _)| p == ptr).unwrap();
            let unique: HashSet<usize> = bound.iter().map(index_of).collect();
            assert_eq!(
                unique.len(),
                bound.len(),
                "{name}: a parameter has two controls"
            );
            assert_eq!(
                unique.len(),
                ids.len(),
                "{name}: a parameter has no control"
            );
        }

        let window = Rect::from_min_size(Pos2::ZERO, vec2(SIZE.0 as f32, SIZE.1 as f32));
        let margin = SPACING;
        let presets = crate::presets::factory().into_iter().map(|preset| {
            let params = VoxParams::with_defaults(&crate::presets::patch(&preset));
            params.preset.set(&preset.name, "");
            let stem = preset.name.to_lowercase().replace(' ', "-");
            (format!("preset-{stem}"), params)
        });
        let layouts = layouts().into_iter().map(|(name, p)| (name.to_owned(), p));
        for (name, params) in layouts.chain(presets) {
            let mut editor = Headless::new(SIZE.0, SIZE.1);
            let mut used = Rect::NOTHING;
            let image = editor.render(|ctx, setter| used = draw(ctx, &params, setter).rect);
            if let Ok(directory) = std::env::var("VOX_SYNTH_SNAPSHOTS") {
                image
                    .write_ppm(format!("{directory}/vox-editor-{name}.ppm"))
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

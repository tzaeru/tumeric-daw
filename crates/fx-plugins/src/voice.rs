//! Tumeric Voice: contract params onto `fx_core::voice`, and the live view of the voice's pitch
//! and where the tuning puts it.

use fx_core::voice::{
    ATTACK_MS, CENTS, FORMANT, NOTES, Notes, REACH, RELEASE_MS, SEMITONES, SMOOTH_MS, Scale,
    TuneTo, Voice, VoiceMeter, VoiceSettings,
};
use nih_plug::prelude::*;
use plugin_ui::egui::{Align2, CornerRadius, Pos2, Rect, Sense, Stroke, TextStyle, Ui, pos2, vec2};
use plugin_ui::theme::palette;

use crate::framework::live::{History, POINTS};
use crate::framework::params::{
    centred, leaning, linear, mix, percentage, semitones, signed, skewed,
};
use crate::framework::{
    Effect, EffectPlugin, Library, PresetParams, PresetState, Section, dimmed_if, knob, selector,
};

pub type VoicePlugin = EffectPlugin<VoiceEffect>;

pub struct VoiceEffect;

/// What the voice is steered toward; ids from the contract.
#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum TuneTarget {
    #[id = "sidechain"]
    #[name = "Sidechain"]
    Sidechain,
    #[id = "semitones"]
    #[name = "Semitones"]
    Semitones,
    #[id = "scale"]
    #[name = "Scale"]
    Scale,
}

impl From<TuneTarget> for TuneTo {
    fn from(target: TuneTarget) -> Self {
        match target {
            TuneTarget::Sidechain => TuneTo::Sidechain,
            TuneTarget::Semitones => TuneTo::Semitones,
            TuneTarget::Scale => TuneTo::Scale,
        }
    }
}

/// The key a scale is in, C first: a variant's index is its pitch class. Ids from the contract.
#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    #[id = "c"]
    #[name = "C"]
    C,
    #[id = "c#"]
    #[name = "C#"]
    CSharp,
    #[id = "d"]
    #[name = "D"]
    D,
    #[id = "d#"]
    #[name = "D#"]
    DSharp,
    #[id = "e"]
    #[name = "E"]
    E,
    #[id = "f"]
    #[name = "F"]
    F,
    #[id = "f#"]
    #[name = "F#"]
    FSharp,
    #[id = "g"]
    #[name = "G"]
    G,
    #[id = "g#"]
    #[name = "G#"]
    GSharp,
    #[id = "a"]
    #[name = "A"]
    A,
    #[id = "a#"]
    #[name = "A#"]
    ASharp,
    #[id = "b"]
    #[name = "B"]
    B,
}

/// The scale tuned to; ids from the contract.
#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScaleChoice {
    #[id = "major"]
    #[name = "Major"]
    Major,
    #[id = "minor"]
    #[name = "Minor"]
    Minor,
    #[id = "harmonic_minor"]
    #[name = "Harm min"]
    HarmonicMinor,
    #[id = "major_pentatonic"]
    #[name = "Maj pent"]
    MajorPentatonic,
    #[id = "minor_pentatonic"]
    #[name = "Min pent"]
    MinorPentatonic,
}

impl From<ScaleChoice> for Scale {
    fn from(scale: ScaleChoice) -> Self {
        match scale {
            ScaleChoice::Major => Scale::Major,
            ScaleChoice::Minor => Scale::Minor,
            ScaleChoice::HarmonicMinor => Scale::HarmonicMinor,
            ScaleChoice::MajorPentatonic => Scale::MajorPentatonic,
            ScaleChoice::MinorPentatonic => Scale::MinorPentatonic,
        }
    }
}

#[derive(Params)]
pub struct VoiceParams {
    /// The preset last loaded or saved, persisted as `preset-name` and `preset-file`.
    #[nested]
    pub preset: PresetState,
    #[id = "gender"]
    pub gender: FloatParam,
    #[id = "body"]
    pub body: FloatParam,
    #[id = "colour"]
    pub colour: FloatParam,
    #[id = "breath"]
    pub breath: FloatParam,
    #[id = "semitones"]
    pub semitones: FloatParam,
    #[id = "fine"]
    pub fine: FloatParam,
    #[id = "formant"]
    pub formant: FloatParam,
    #[id = "tune_to"]
    pub tune_to: EnumParam<TuneTarget>,
    #[id = "notes"]
    pub notes: IntParam,
    #[id = "key"]
    pub key: EnumParam<Key>,
    #[id = "scale"]
    pub scale: EnumParam<ScaleChoice>,
    #[id = "amount"]
    pub amount: FloatParam,
    #[id = "reach"]
    pub reach: FloatParam,
    #[id = "attack"]
    pub attack: FloatParam,
    #[id = "smooth"]
    pub smooth: FloatParam,
    #[id = "release"]
    pub release: FloatParam,
    #[id = "vocode"]
    pub vocode: FloatParam,
    #[id = "mix"]
    pub mix: FloatParam,
}

impl Default for VoiceParams {
    fn default() -> Self {
        let defaults = VoiceSettings::default();
        Self {
            preset: PresetState::default(),
            gender: leaning("Gender", "Masc", "Fem"),
            body: leaning("Body", "Thin", "Deep"),
            colour: leaning("Colour", "Dark", "Bright"),
            breath: percentage("Breath", defaults.breath),
            semitones: semitones(
                "Pitch",
                defaults.semitones,
                *SEMITONES.start(),
                *SEMITONES.end(),
            ),
            fine: signed("Fine", defaults.cents, *CENTS.start(), *CENTS.end(), " ct"),
            formant: linear(
                "Formant",
                defaults.formant,
                *FORMANT.start(),
                *FORMANT.end(),
                " st",
                1,
            ),
            tune_to: EnumParam::new("Tune to", TuneTarget::Sidechain),
            notes: IntParam::new(
                "Notes",
                defaults.notes as i32,
                IntRange::Linear {
                    min: *NOTES.start() as i32,
                    max: *NOTES.end() as i32,
                },
            ),
            key: EnumParam::new("Key", Key::C),
            scale: EnumParam::new("Scale", ScaleChoice::Major),
            amount: percentage("Amount", defaults.amount),
            reach: skewed(
                "Reach",
                defaults.reach,
                *REACH.start(),
                *REACH.end(),
                " st",
                2,
            ),
            attack: centred(
                "Attack",
                defaults.attack_ms,
                *ATTACK_MS.start(),
                *ATTACK_MS.end(),
                60.0,
                " ms",
                0,
            ),
            smooth: centred(
                "Smooth",
                defaults.smooth_ms,
                *SMOOTH_MS.start(),
                *SMOOTH_MS.end(),
                100.0,
                " ms",
                0,
            ),
            release: skewed(
                "Release",
                defaults.release_ms,
                *RELEASE_MS.start(),
                *RELEASE_MS.end(),
                " ms",
                0,
            ),
            vocode: percentage("Vocode", defaults.vocode),
            mix: mix(defaults.mix),
        }
    }
}

impl PresetParams for VoiceParams {
    fn preset_state(&self) -> &PresetState {
        &self.preset
    }
}

impl Effect for VoiceEffect {
    const NAME: &'static str = "Tumeric Voice";
    const CLAP_ID: &'static str = "tumeric-quest.fx.voice";
    const DESCRIPTION: &'static str = "Changes a voice's character and pitch, tunes it to the \
                                       notes the sidechain plays or to a key, gently or hard, \
                                       and vocodes it with the sidechain's sound";
    const FEATURES: &'static [ClapFeature] = &[
        ClapFeature::AudioEffect,
        ClapFeature::PitchShifter,
        ClapFeature::PitchCorrection,
        ClapFeature::Stereo,
    ];
    const EDITOR_SIZE: (u32, u32) = (1186, 394);
    const PRESETS: Library = Library {
        plugin: "fx-voice",
        env_var: Some("TUMERIC_FX_VOICE_PRESETS"),
        factory: &[
            include_str!("../presets/voice/more-feminine.ron"),
            include_str!("../presets/voice/more-masculine.ron"),
            include_str!("../presets/voice/deeper.ron"),
            include_str!("../presets/voice/thinner.ron"),
            include_str!("../presets/voice/darker.ron"),
            include_str!("../presets/voice/brighter.ron"),
            include_str!("../presets/voice/breathy.ron"),
            include_str!("../presets/voice/whisper.ron"),
            include_str!("../presets/voice/speech-feminine.ron"),
            include_str!("../presets/voice/speech-masculine.ron"),
            include_str!("../presets/voice/singing-octave-up.ron"),
            include_str!("../presets/voice/singing-octave-down.ron"),
            include_str!("../presets/voice/giant.ron"),
            include_str!("../presets/voice/small-creature.ron"),
            include_str!("../presets/voice/follow-gently.ron"),
            include_str!("../presets/voice/follow-closely.ron"),
            include_str!("../presets/voice/snap-to-semitones.ron"),
            include_str!("../presets/voice/sing-the-melody.ron"),
            include_str!("../presets/voice/hard-tune-in-key.ron"),
            include_str!("../presets/voice/vocoder.ron"),
            include_str!("../presets/voice/talking-synth.ron"),
        ],
    };
    const SIDECHAIN: bool = true;
    const LIVE_VIEW: bool = true;

    type Params = VoiceParams;
    type Dsp = Voice;

    fn settings(p: &VoiceParams) -> VoiceSettings {
        VoiceSettings {
            gender: p.gender.value(),
            body: p.body.value(),
            colour: p.colour.value(),
            breath: p.breath.value(),
            semitones: p.semitones.value(),
            cents: p.fine.value(),
            formant: p.formant.value(),
            tune_to: p.tune_to.value().into(),
            amount: p.amount.value(),
            reach: p.reach.value(),
            attack_ms: p.attack.value(),
            smooth_ms: p.smooth.value(),
            release_ms: p.release.value(),
            notes: p.notes.value().max(1) as u32,
            key: p.key.value().to_index() as u32,
            scale: p.scale.value().into(),
            vocode: p.vocode.value(),
            mix: p.mix.value(),
        }
    }

    fn layout(p: &VoiceParams) -> Vec<Section<'_>> {
        let to_sidechain = p.tune_to.value() == TuneTarget::Sidechain;
        let to_scale = p.tune_to.value() == TuneTarget::Scale;
        vec![
            Section::new(
                "Character",
                [
                    knob(
                        &p.gender,
                        "Gender",
                        "Right: more feminine, left: more masculine. Moves the vowels' \
                         resonances and a little of the chest and the air. The pitch stays, so \
                         a sung melody stays in key: turn Pitch for a higher or lower voice",
                    ),
                    knob(
                        &p.body,
                        "Body",
                        "Right: a deeper, fuller voice, as from a bigger chest. Left: thinner \
                         and smaller",
                    ),
                    knob(
                        &p.colour,
                        "Colour",
                        "Right: brighter, with more presence and air. Left: darker and softer",
                    ),
                    knob(
                        &p.breath,
                        "Breath",
                        "Turns the voice into breath: a little sounds airy, all of it is a \
                         whisper",
                    ),
                ],
            ),
            Section::new(
                "Shift",
                [
                    knob(
                        &p.semitones,
                        "Pitch",
                        "Moves the voice up or down in semitones, and keeps its vowels: 12 is \
                         an octave",
                    ),
                    knob(&p.fine, "Fine", "Cents on top of Pitch: 100 is a semitone"),
                    knob(
                        &p.formant,
                        "Formant",
                        "Moves the vowels' resonances and leaves the pitch: up sounds smaller, \
                         down sounds bigger. Adds to what Gender and Body do",
                    ),
                ],
            ),
            Section::new(
                "Tune",
                [
                    selector(
                        &p.tune_to,
                        "Tune to",
                        "Sidechain: steer toward the notes another track plays; choose that \
                         track as this effect's sidechain in Music Maker. Semitones: steer \
                         toward the nearest semitone. Scale: steer toward the nearest note of \
                         Key and Scale",
                    ),
                    dimmed_if(
                        !to_sidechain,
                        selector(
                            &p.notes,
                            "Notes",
                            "How many of the sidechain's notes to follow at once, the strongest \
                             first: 1 follows a melody, 3 a chord",
                        ),
                    ),
                    dimmed_if(
                        !to_scale,
                        knob(
                            &p.key,
                            "Key",
                            "The key the song is in, for Tune to Scale: the scale's first note",
                        ),
                    ),
                    dimmed_if(
                        !to_scale,
                        knob(
                            &p.scale,
                            "Scale",
                            "The scale whose notes the voice is tuned to, for Tune to Scale: \
                             major, minor, harmonic minor, or the five-note major and minor \
                             pentatonic",
                        ),
                    ),
                    knob(
                        &p.amount,
                        "Amount",
                        "How far toward the note the voice is moved: 0 is off, 100% lands on it",
                    ),
                    knob(
                        &p.reach,
                        "Reach",
                        "Notes further away than this are left alone, so leaps and slides are \
                         not pulled. 12 reaches every note, for a voice that is to sing a \
                         melody it did not sing",
                    ),
                    knob(
                        &p.attack,
                        "Attack",
                        "How long the pull takes to grow when a note starts: longer lets the \
                         start through as it was sung",
                    ),
                    knob(
                        &p.smooth,
                        "Smooth",
                        "How slowly the pull follows the voice: 0 jumps from note to note, the \
                         hard sound of pop vocal tuning; short flattens vibrato and wobble; \
                         long keeps them and moves only where the note sits",
                    ),
                    knob(
                        &p.release,
                        "Release",
                        "How long the pull takes to let go when no note is in reach",
                    ),
                ],
            ),
            Section::new(
                "Vocoder",
                [knob(
                    &p.vocode,
                    "Vocode",
                    "Puts the sidechain's sound in the voice's place, speaking with the \
                     voice's mouth: a synth that talks. 0 is the voice alone, 100% the \
                     sidechain alone. Choose the synth's track as this effect's sidechain",
                )],
            ),
            Section::new(
                "Output",
                [knob(
                    &p.mix,
                    "Mix",
                    "The changed voice against the voice as it came in",
                )],
            ),
        ]
    }

    fn probe(dsp: &mut Voice) -> [f32; 2] {
        Reading::from(dsp.meter()).packed()
    }

    fn draw_live(ui: &mut Ui, p: &VoiceParams, history: &History) {
        live_view(ui, p, history);
    }
}

/// One live-view reading: the voice's pitch after the Pitch knobs as a key number, how far the
/// tuning moves it in semitones, and the pitch classes it steers toward (one bit each).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Reading {
    pitch: Option<f32>,
    tuning: f32,
    notes: u16,
}

/// The tuning travels in thousandths of a semitone, offset to be positive.
const TUNING_STEPS: f32 = 1000.0;
const TUNING_OFFSET: i32 = 1 << 15;
/// Keeps the packed bits a normal, finite float whatever the notes and tuning.
const NORMAL: u32 = 1 << 30;

impl From<VoiceMeter> for Reading {
    fn from(meter: VoiceMeter) -> Self {
        Self {
            pitch: meter.pitch,
            tuning: meter.tuning,
            notes: meter.notes.bits(),
        }
    }
}

impl Reading {
    /// The two floats the framework's history carries: the pitch (NaN while there is none),
    /// and the tuning and notes as the bits of the second.
    fn packed(self) -> [f32; 2] {
        let steps = (self.tuning * TUNING_STEPS).round() as i32;
        let tuning = (steps + TUNING_OFFSET).clamp(0, u16::MAX as i32) as u32;
        let notes = u32::from(self.notes & Notes::ALL.bits());
        let bits = NORMAL | (notes << 16) | tuning;
        [self.pitch.unwrap_or(f32::NAN), f32::from_bits(bits)]
    }

    fn unpacked([pitch, packed]: [f32; 2]) -> Self {
        let bits = packed.to_bits();
        let steps = (bits & 0xFFFF) as i32 - TUNING_OFFSET;
        Self {
            pitch: pitch.is_finite().then_some(pitch),
            tuning: steps as f32 / TUNING_STEPS,
            notes: (bits >> 16) as u16 & Notes::ALL.bits(),
        }
    }

    fn has(self, class: usize) -> bool {
        self.notes >> (class % 12) & 1 == 1
    }

    fn as_sung(self) -> Option<f32> {
        self.pitch
    }

    fn tuned(self) -> Option<f32> {
        self.pitch.map(|pitch| pitch + self.tuning)
    }
}

/// The live view's height, and the width of the note names on the left.
const VIEW_HEIGHT: f32 = 150.0;
const GUTTER: f32 = 34.0;
/// The view spans at least an octave around the voice, and at most this many semitones.
const LEAST_SPAN: i32 = 12;
const MOST_SPAN: i32 = 30;
pub(crate) const NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];
const NO_SIGNAL: &str = "No sidechain signal: choose a sidechain track for this effect in Music \
                         Maker, or set Tune to Semitones or Scale";

/// The last seconds, newest on the right, against one line per semitone: the voice's pitch as
/// it comes in (after Pitch) and where the tuning puts it, over bands on the notes the tuning
/// steers toward.
fn live_view(ui: &mut Ui, p: &VoiceParams, history: &History) {
    let readings: Vec<Reading> = history
        .points()
        .into_iter()
        .map(Reading::unpacked)
        .collect();
    let size = vec2(ui.available_width(), VIEW_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.on_hover_text(
        "The last 2.5 seconds: the voice's pitch as it comes in (after Pitch), and where the \
         tuning puts it, against the semitones; the notes it steers toward are marked",
    );
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(3), palette::WELL);
    let small = TextStyle::Small.resolve(ui.style());

    let inner = rect.shrink(6.0);
    let area = Rect::from_min_max(pos2(inner.left() + GUTTER, inner.top()), inner.max);
    let (low, high) = key_range(&readings);
    let y_of = |key: f32| area.bottom() - (key - low as f32) / (high - low) as f32 * area.height();
    let step = area.width() / (POINTS - 1) as f32;
    let x_of = |i: usize| area.right() - (readings.len() - 1 - i) as f32 * step;

    // Bands on the notes steered toward, where they were; none while every semitone is one.
    let every = Notes::ALL.bits();
    let band = palette::SELECTION.gamma_multiply(0.45);
    for key in low..=high {
        let class = key.rem_euclid(12) as usize;
        let marked = |r: &Reading| r.notes != every && r.has(class);
        let mut i = 0;
        while i < readings.len() {
            if !marked(&readings[i]) {
                i += 1;
                continue;
            }
            let start = i;
            while i < readings.len() && marked(&readings[i]) {
                i += 1;
            }
            let top_left = pos2(x_of(start) - step / 2.0, y_of(key as f32 + 0.5));
            let bottom_right = pos2(x_of(i - 1) + step / 2.0, y_of(key as f32 - 0.5));
            painter.rect_filled(
                Rect::from_two_pos(top_left, bottom_right),
                CornerRadius::ZERO,
                band,
            );
        }
    }

    for key in low..=high {
        let colour = if key.rem_euclid(12) == 0 {
            palette::PANEL_EDGE
        } else {
            palette::PANEL
        };
        painter.hline(
            area.x_range(),
            y_of(key as f32),
            Stroke::new(1.0_f32, colour),
        );
    }

    let traces: [(KeyOf, _, f32); 2] = [
        (Reading::as_sung, palette::TEXT_DIM, 1.5),
        (Reading::tuned, palette::ACCENT, 2.0),
    ];
    for (key_of, colour, width) in traces {
        for run in runs(&readings, key_of, &x_of, &y_of) {
            painter.line(run, Stroke::new(width, colour));
        }
    }

    // Note names in the gutter: the notes steered toward now, and every C.
    let latest = readings.last().copied();
    let gutter = area.left() - 6.0;
    let mut last_label = f32::INFINITY;
    for key in low..=high {
        let y = y_of(key as f32);
        let class = key.rem_euclid(12) as usize;
        let steered = latest.is_some_and(|r| r.notes != every && r.has(class));
        if (!steered && class != 0) || last_label - y < small.size {
            continue;
        }
        let colour = if steered {
            palette::ACCENT
        } else {
            palette::TEXT_DIM
        };
        let name = format!("{}{}", NAMES[class], key.div_euclid(12) - 1);
        painter.text(
            pos2(gutter, y),
            Align2::RIGHT_CENTER,
            name,
            small.clone(),
            colour,
        );
        last_label = y;
    }
    let legend = [("tuned", palette::ACCENT), ("as sung", palette::TEXT_DIM)];
    let mut x = area.right() - 4.0;
    for (text, colour) in legend {
        let drawn = painter.text(
            pos2(x, area.top() + 2.0),
            Align2::RIGHT_TOP,
            text,
            small.clone(),
            colour,
        );
        x = drawn.left() - 10.0;
    }

    let listening = p.tune_to.value() == TuneTarget::Sidechain && p.amount.value() > 0.0;
    if listening && readings.iter().all(|r| r.notes == 0) {
        let wrap = area.width() - 24.0;
        let text = painter.layout(NO_SIGNAL.to_owned(), small, palette::TEXT, wrap);
        let backing = Rect::from_center_size(area.center(), text.size() + vec2(12.0, 8.0));
        painter.rect_filled(backing, CornerRadius::same(3), palette::WELL);
        painter.galley(backing.min + vec2(6.0, 4.0), text, palette::TEXT);
    }
}

/// The whole semitones the view spans: the voice and where it is tuned to, with a semitone to
/// spare, at least [`LEAST_SPAN`] and at most [`MOST_SPAN`] around the middle of them.
/// Around middle C while there is no voice.
fn key_range(readings: &[Reading]) -> (i32, i32) {
    let keys = readings.iter().flat_map(|r| [r.pitch, r.tuned()]).flatten();
    let (lowest, highest) = keys.fold((f32::MAX, f32::MIN), |(low, high), key| {
        (low.min(key), high.max(key))
    });
    if lowest > highest {
        return (60 - LEAST_SPAN / 2, 60 + LEAST_SPAN / 2);
    }
    let (low, high) = (lowest.floor() as i32 - 1, highest.ceil() as i32 + 1);
    let middle = (low + high).div_euclid(2);
    let span = (high - low).clamp(LEAST_SPAN, MOST_SPAN);
    (middle - span / 2, middle - span / 2 + span)
}

/// Which of a reading's keys a line follows.
type KeyOf = fn(Reading) -> Option<f32>;

/// The stretches where `key_of` has a value, as lines.
fn runs(
    readings: &[Reading],
    key_of: KeyOf,
    x_of: &dyn Fn(usize) -> f32,
    y_of: &dyn Fn(f32) -> f32,
) -> Vec<Vec<Pos2>> {
    let mut runs = vec![Vec::new()];
    for (i, &reading) in readings.iter().enumerate() {
        match key_of(reading) {
            Some(key) => runs.last_mut().unwrap().push(pos2(x_of(i), y_of(key))),
            None if runs.last().is_some_and(|run| !run.is_empty()) => runs.push(Vec::new()),
            None => {}
        }
    }
    runs.retain(|run| run.len() > 1);
    runs
}

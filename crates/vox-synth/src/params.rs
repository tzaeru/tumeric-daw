//! Plugin parameters and their mapping to `vox_core::Patch`.
//!
//! Parameter ids are stored in songs: never rename them. The tree:
//! - `ch_*`: the character (`gender`, `depth`, `age`, `mood`, `amount`).
//! - `src_*`: the source (`pitch`, `tension`, `breath`, `rough`, `creak`, `nasal`).
//! - `sp_*`: the speech (`word`, `speed`, `expr`, `infl`, `clarity`, `vary`, `hold`).
//! - `pit_*`: pitch (`tune`, `bend`).
//! - `vib_*`: vibrato (`depth`, `rate`, `delay`).
//! - `out_*`: the output (`level`, `solo`).
//!
//! The custom word's text is persisted as `custom-word`. Presets are voices: they leave the
//! word and the text alone. Times are milliseconds here and seconds in the patch. Defaults
//! come from a `Patch`, normally `Patch::default()`.

use std::sync::{Arc, LazyLock};

use nih_plug::prelude::*;
use plugin_ui::format::{self, format_hz, format_milliseconds, parse_milliseconds, round_to};
use plugin_ui::presets::{Preset, PresetParams, PresetState, Values};
use plugin_ui::{EditorState, same_variants};
use vox_core::{
    CharacterPatch, Mood, OutputPatch, Patch, PitchPatch, SourcePatch, SpeechPatch, Word, limits,
};

use crate::custom_word::CustomWord;
use crate::editor::SIZE;

#[derive(Params)]
pub struct VoxParams {
    #[persist = "editor-state"]
    pub editor_state: EditorState,
    /// The preset last loaded or saved, persisted as `preset-name` and `preset-file`.
    #[nested]
    pub preset: PresetState,
    #[persist = "custom-word"]
    pub custom_word: CustomWord,
    #[nested(id_prefix = "ch", group = "Character")]
    pub character: CharacterParams,
    #[nested(id_prefix = "src", group = "Source")]
    pub source: SourceParams,
    #[nested(id_prefix = "sp", group = "Speech")]
    pub speech: SpeechParams,
    #[nested(id_prefix = "pit", group = "Pitch")]
    pub pitch: PitchParams,
    #[nested(id_prefix = "vib", group = "Vibrato")]
    pub vibrato: VibratoParams,
    #[nested(id_prefix = "out", group = "Output")]
    pub output: OutputParams,
}

impl Default for VoxParams {
    fn default() -> Self {
        Self::with_defaults(&Patch::default())
    }
}

impl VoxParams {
    /// Parameters whose defaults are `patch`'s values.
    pub fn with_defaults(patch: &Patch) -> Self {
        Self {
            editor_state: EditorState::new(SIZE),
            preset: PresetState::default(),
            custom_word: CustomWord::default(),
            character: CharacterParams::new(&patch.character),
            source: SourceParams::new(&patch.source),
            speech: SpeechParams::new(&patch.speech),
            pitch: PitchParams::new(&patch.pitch),
            vibrato: VibratoParams::new(&patch.pitch),
            output: OutputParams::new(&patch.output),
        }
    }

    /// The synth settings the parameters make.
    pub fn patch(&self) -> Patch {
        self.patch_from(&Values::Current)
    }

    /// The synth settings `preset` makes, for rendering it without a host. The word is the
    /// default one: presets do not hold one.
    pub fn preset_patch(preset: &Preset) -> Patch {
        let params = Self::default();
        params.patch_from(&Values::of_preset(&params, preset))
    }

    fn patch_from(&self, values: &Values) -> Patch {
        let (character, source, speech) = (&self.character, &self.source, &self.speech);
        let vibrato = &self.vibrato;
        Patch {
            character: CharacterPatch {
                gender: values.float(&character.gender),
                depth: values.float(&character.depth),
                age: values.float(&character.age),
                mood: values.choice(&character.mood).into(),
                mood_amount: values.float(&character.amount),
            },
            source: SourcePatch {
                pitch: values.float(&source.pitch),
                tension: values.float(&source.tension),
                breath: values.float(&source.breath),
                roughness: values.float(&source.roughness),
                creak: values.float(&source.creak),
                nasal: values.float(&source.nasal),
            },
            speech: SpeechPatch {
                word: values.choice(&speech.word).0,
                speed: values.float(&speech.speed),
                expression: values.float(&speech.expression),
                inflection: values.float(&speech.inflection),
                clarity: values.float(&speech.clarity),
                variation: values.float(&speech.variation),
                hold: values.flag(&speech.hold),
            },
            pitch: PitchPatch {
                in_tune: values.flag(&self.pitch.in_tune),
                bend_range: values.int(&self.pitch.bend_range) as f32,
                vibrato_cents: values.float(&vibrato.depth),
                vibrato_hz: values.float(&vibrato.rate),
                vibrato_delay: values.float(&vibrato.delay) / 1000.0,
            },
            output: OutputPatch {
                level: values.float(&self.output.level),
                solo: values.flag(&self.output.solo),
            },
        }
    }
}

impl PresetParams for VoxParams {
    const NOT_IN_PRESETS: &'static [&'static str] = &["sp_word"];

    fn preset_state(&self) -> &PresetState {
        &self.preset
    }
}

#[derive(Params)]
pub struct CharacterParams {
    #[id = "gender"]
    pub gender: FloatParam,
    #[id = "depth"]
    pub depth: FloatParam,
    #[id = "age"]
    pub age: FloatParam,
    #[id = "mood"]
    pub mood: EnumParam<MoodParam>,
    #[id = "amount"]
    pub amount: FloatParam,
}

impl CharacterParams {
    fn new(init: &CharacterPatch) -> Self {
        Self {
            gender: percent("Gender", init.gender, limits::BIPOLAR),
            depth: percent("Depth", init.depth, limits::BIPOLAR),
            age: percent("Age", init.age, limits::BIPOLAR),
            mood: EnumParam::new("Mood", init.mood.into()),
            amount: percent("Mood Amount", init.mood_amount, limits::MOOD_AMOUNT),
        }
    }
}

#[derive(Params)]
pub struct SourceParams {
    #[id = "pitch"]
    pub pitch: FloatParam,
    #[id = "tension"]
    pub tension: FloatParam,
    #[id = "breath"]
    pub breath: FloatParam,
    #[id = "rough"]
    pub roughness: FloatParam,
    #[id = "creak"]
    pub creak: FloatParam,
    #[id = "nasal"]
    pub nasal: FloatParam,
}

impl SourceParams {
    fn new(init: &SourcePatch) -> Self {
        Self {
            pitch: float("Pitch", init.pitch, limits::PITCH_SEMITONES)
                .with_unit(" st")
                .with_step_size(0.1)
                .with_value_to_string(Arc::new(|st| format!("{:.1}", round_to(st, 1)))),
            tension: percent("Tension", init.tension, limits::UNIT),
            breath: percent("Breath", init.breath, limits::UNIT),
            roughness: percent("Roughness", init.roughness, limits::UNIT),
            creak: percent("Creak", init.creak, limits::UNIT),
            nasal: percent("Nasal", init.nasal, limits::UNIT),
        }
    }
}

#[derive(Params)]
pub struct SpeechParams {
    #[id = "word"]
    pub word: EnumParam<WordParam>,
    #[id = "speed"]
    pub speed: FloatParam,
    #[id = "expr"]
    pub expression: FloatParam,
    #[id = "infl"]
    pub inflection: FloatParam,
    #[id = "clarity"]
    pub clarity: FloatParam,
    #[id = "vary"]
    pub variation: FloatParam,
    #[id = "hold"]
    pub hold: BoolParam,
}

impl SpeechParams {
    fn new(init: &SpeechPatch) -> Self {
        let speed = limits::SPEED;
        Self {
            word: EnumParam::new("Word", WordParam(init.word)),
            // Normal speed near the middle of the knob.
            speed: FloatParam::new(
                "Speed",
                init.speed,
                FloatRange::Skewed {
                    min: speed.min,
                    max: speed.max,
                    factor: FloatRange::skew_factor(-0.85),
                },
            )
            .with_unit(" %")
            .with_step_size(0.01)
            .with_value_to_string(Arc::new(|value| {
                format!("{:.0}", round_to(value * 100.0, 0))
            }))
            .with_string_to_value(formatters::s2v_f32_percentage()),
            expression: percent("Expression", init.expression, limits::EXPRESSION),
            inflection: percent("Inflection", init.inflection, limits::BIPOLAR),
            clarity: percent("Clarity", init.clarity, limits::UNIT),
            variation: percent("Variation", init.variation, limits::UNIT),
            hold: BoolParam::new("Hold", init.hold),
        }
    }
}

#[derive(Params)]
pub struct PitchParams {
    #[id = "tune"]
    pub in_tune: BoolParam,
    #[id = "bend"]
    pub bend_range: IntParam,
}

impl PitchParams {
    fn new(init: &PitchPatch) -> Self {
        Self {
            in_tune: BoolParam::new("In Tune", init.in_tune),
            bend_range: IntParam::new(
                "Bend Range",
                init.bend_range.round() as i32,
                IntRange::Linear {
                    min: limits::BEND_SEMITONES.min as i32,
                    max: limits::BEND_SEMITONES.max as i32,
                },
            )
            .with_unit(" st"),
        }
    }
}

#[derive(Params)]
pub struct VibratoParams {
    #[id = "depth"]
    pub depth: FloatParam,
    #[id = "rate"]
    pub rate: FloatParam,
    #[id = "delay"]
    pub delay: FloatParam,
}

impl VibratoParams {
    fn new(init: &PitchPatch) -> Self {
        let delay = limits::VIBRATO_DELAY_SECONDS;
        Self {
            depth: float("Vibrato Depth", init.vibrato_cents, limits::VIBRATO_CENTS)
                .with_unit(" ct")
                .with_step_size(0.1)
                .with_value_to_string(formatters::v2s_f32_rounded(1)),
            rate: skewed("Vibrato Rate", init.vibrato_hz, limits::VIBRATO_HZ, -1.0)
                .with_step_size(0.01)
                .with_value_to_string(Arc::new(format_hz))
                .with_string_to_value(formatters::s2v_f32_hz_then_khz()),
            delay: skewed(
                "Vibrato Delay",
                init.vibrato_delay * 1000.0,
                limits::Range::new(delay.min * 1000.0, delay.max * 1000.0),
                -1.0,
            )
            .with_step_size(0.1)
            .with_value_to_string(Arc::new(format_milliseconds))
            .with_string_to_value(Arc::new(parse_milliseconds)),
        }
    }
}

#[derive(Params)]
pub struct OutputParams {
    #[id = "level"]
    pub level: FloatParam,
    #[id = "solo"]
    pub solo: BoolParam,
}

impl OutputParams {
    fn new(init: &OutputPatch) -> Self {
        Self {
            level: FloatParam::new(
                "Level",
                init.level,
                FloatRange::Skewed {
                    min: limits::LEVEL.min,
                    max: limits::LEVEL.max,
                    factor: FloatRange::gain_skew_factor(
                        -60.0,
                        util::gain_to_db(limits::LEVEL.max),
                    ),
                },
            )
            .with_unit(" dB")
            .with_value_to_string(format::gain_to_db(1))
            .with_string_to_value(formatters::s2v_f32_gain_to_db()),
            solo: BoolParam::new("Solo", init.solo),
        }
    }
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoodParam {
    #[id = "neutral"]
    Neutral,
    #[id = "happy"]
    Happy,
    #[id = "excited"]
    Excited,
    #[id = "curious"]
    Curious,
    #[id = "surprised"]
    Surprised,
    #[id = "bored"]
    Bored,
    #[id = "sleepy"]
    Sleepy,
    #[id = "sad"]
    Sad,
    #[id = "nervous"]
    Nervous,
    #[id = "angry"]
    Angry,
    #[id = "grumpy"]
    Grumpy,
}

same_variants!(
    MoodParam,
    Mood,
    [
        Neutral, Happy, Excited, Curious, Surprised, Bored, Sleepy, Sad, Nervous, Angry, Grumpy
    ]
);

/// What to say, as a parameter: `vox_core::Word` under a stable id, named by `Word::name()`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WordParam(pub Word);

macro_rules! word_ids {
    ($($word:ident $id:literal,)*) => {
        /// The words in the parameter's order. Songs store the position: add new words at the
        /// end.
        const WORDS: &[Word] = &[$(Word::$word,)*];
        const WORD_IDS: &[&str] = &[$($id,)*];

        impl WordParam {
            /// The word's id in presets and songs. A word the core gains has none until it is
            /// listed here, and this does not compile.
            pub fn id(self) -> &'static str {
                match self.0 {
                    $(Word::$word => $id,)*
                }
            }
        }
    };
}

word_ids! {
    Oi "oi",
    Hi "hi",
    Hey "hey",
    Hello "hello",
    Yo "yo",
    Oh "oh",
    OhAsking "oh_q",
    Ooh "ooh",
    Ah "ah",
    Aha "aha",
    Hmm "hmm",
    HmAsking "hm_q",
    Humm "humm",
    Mm "mm",
    MmHm "mm_hm",
    UhHuh "uh_huh",
    UhOh "uh_oh",
    Huh "huh",
    Eh "eh",
    Uh "uh",
    Um "um",
    Ha "ha",
    HaHa "ha_ha",
    Heh "heh",
    Wow "wow",
    Whoa "whoa",
    Yay "yay",
    Yeah "yeah",
    Nah "nah",
    Ow "ow",
    Oops "oops",
    Psst "psst",
    Shh "shh",
    Brr "brr",
    Zzz "zzz",
    Hmph "hmph",
    Moi "moi",
    Moikka "moikka",
    Terve "terve",
    NoNiin "no_niin",
    Oho "oho",
    Jaa "jaa",
    Joo "joo",
    Noh "noh",
    Oeoe "oeoe",
    Aeh "aeh",
    Hui "hui",
    Voi "voi",
    Ai "ai",
    Aijaa "aijaa",
    Niin "niin",
    Hyi "hyi",
    Hups "hups",
    Jaha "jaha",
    Mitae "mitae",
    Custom "custom",
}

impl Enum for WordParam {
    fn variants() -> &'static [&'static str] {
        static NAMES: LazyLock<Vec<&'static str>> =
            LazyLock::new(|| WORDS.iter().map(|word| word.name()).collect());
        &NAMES
    }

    fn ids() -> Option<&'static [&'static str]> {
        Some(WORD_IDS)
    }

    fn to_index(self) -> usize {
        WORDS.iter().position(|&word| word == self.0).unwrap_or(0)
    }

    fn from_index(index: usize) -> Self {
        Self(WORDS.get(index).copied().unwrap_or(WORDS[0]))
    }
}

fn float(name: &str, default: f32, range: limits::Range) -> FloatParam {
    FloatParam::new(
        name,
        default,
        FloatRange::Linear {
            min: range.min,
            max: range.max,
        },
    )
}

fn skewed(name: &str, default: f32, range: limits::Range, skew: f32) -> FloatParam {
    FloatParam::new(
        name,
        default,
        FloatRange::Skewed {
            min: range.min,
            max: range.max,
            factor: FloatRange::skew_factor(skew),
        },
    )
}

/// Shown in whole percent, rounded first so that nothing reads "-0 %".
fn percent(name: &str, default: f32, range: limits::Range) -> FloatParam {
    float(name, default, range)
        .with_unit(" %")
        .with_step_size(0.01)
        .with_value_to_string(Arc::new(|value| {
            format!("{:.0}", round_to(value * 100.0, 0))
        }))
        .with_string_to_value(formatters::s2v_f32_percentage())
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    fn ids() -> Vec<String> {
        VoxParams::default()
            .param_map()
            .into_iter()
            .map(|(id, _, _)| id)
            .collect()
    }

    /// Spelled out independently of the param structs: renaming an id breaks saved songs.
    fn expected_ids() -> Vec<String> {
        [
            "ch_gender",
            "ch_depth",
            "ch_age",
            "ch_mood",
            "ch_amount",
            "src_pitch",
            "src_tension",
            "src_breath",
            "src_rough",
            "src_creak",
            "src_nasal",
            "sp_word",
            "sp_speed",
            "sp_expr",
            "sp_infl",
            "sp_clarity",
            "sp_vary",
            "sp_hold",
            "pit_tune",
            "pit_bend",
            "vib_depth",
            "vib_rate",
            "vib_delay",
            "out_level",
            "out_solo",
        ]
        .map(String::from)
        .to_vec()
    }

    /// The ids songs and automation store are spelled out above, independently of the param
    /// structs, and their CLAP hashes never collide. Every word appears once under an id of its
    /// own and the core's name. Every value text round-trips through a host, swept densely as in
    /// the other plugins.
    #[test]
    fn parameter_ids_are_stable_and_texts_round_trip_through_a_host() {
        let ids = ids();
        assert_eq!(ids, expected_ids());
        let mut hashes: Vec<u32> = ids.iter().map(|id| song::clap_param_id(id)).collect();
        hashes.sort_unstable();
        hashes.dedup();
        assert_eq!(hashes.len(), ids.len(), "two CLAP ids collide");

        assert_eq!(
            WORDS.len(),
            Word::BUILT_IN.len() + 1,
            "the built-in words and Custom"
        );
        let once = |index: usize| !WORDS[..index].contains(&WORDS[index]);
        assert!((0..WORDS.len()).all(once), "each word once");
        assert_eq!(WORD_IDS.iter().collect::<HashSet<_>>().len(), WORDS.len());
        for (index, &word) in WORDS.iter().enumerate() {
            let param = WordParam::from_index(index);
            assert_eq!((param.0, param.to_index()), (word, index));
            assert_eq!(param.id(), WORD_IDS[index]);
            assert_eq!(WordParam::variants()[index], word.name());
        }

        let params = VoxParams::default();
        for points in [33, 100, 20_001] {
            let failures = plugin_ui::format::text_round_trip_failures(&params, points);
            assert!(failures.is_empty(), "{points} points: {failures:#?}");
        }
    }
}

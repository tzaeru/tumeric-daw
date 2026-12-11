//! Plugin parameters and their mapping to `pluck_core::Patch`.
//!
//! Parameter ids are stored in songs: never rename them. The tree:
//! - `exc_*`: the excitation (`mode`, `hard`, `pos`, `width`, `vel`).
//! - `str_*`: the string (`decay`, `damp`, `stiff`, `courses`, `detune`, `spread`).
//! - `rel_*`: the release (`ring`, `time`).
//! - `trm_*`: tremolo picking (`on`, `rate`, `sync`, `div`, `human`).
//! - `body_*`: the body (`type`, `amt`).
//! - `sym_*`: the sympathetic strings (`amt`, `root`, `set`).
//! - `pit_*`: pitch (`bend`).
//! - `vib_*`: vibrato (`depth`, `rate`, `delay`).
//! - `out_*`: the output (`level`, `width`).
//!
//! Times are milliseconds here and seconds in the patch. Defaults come from a `Patch`, normally
//! `Patch::default()`.

use std::sync::Arc;

use nih_plug::prelude::*;
use pluck_core::{
    Body, BodyPatch, Excitation, ExcitationPatch, OutputPatch, Patch, PitchPatch, ReleasePatch,
    StringPatch, SympatheticPatch, SympatheticSet, TremoloPatch, limits,
};
use plugin_ui::format::{self, format_hz, format_milliseconds, parse_milliseconds, round_to};
use plugin_ui::presets::{Preset, PresetParams, PresetState, Values};
use plugin_ui::{EditorState, same_variants};

use crate::editor::SIZE;

#[derive(Params)]
pub struct PluckParams {
    #[persist = "editor-state"]
    pub editor_state: EditorState,
    /// The preset last loaded or saved, persisted as `preset-name` and `preset-file`.
    #[nested]
    pub preset: PresetState,
    #[nested(id_prefix = "exc", group = "Excitation")]
    pub excitation: ExcitationParams,
    #[nested(id_prefix = "str", group = "String")]
    pub string: StringParams,
    #[nested(id_prefix = "rel", group = "Release")]
    pub release: ReleaseParams,
    #[nested(id_prefix = "trm", group = "Tremolo")]
    pub tremolo: TremoloParams,
    #[nested(id_prefix = "body", group = "Body")]
    pub body: BodyParams,
    #[nested(id_prefix = "sym", group = "Sympathetic")]
    pub sympathetic: SympatheticParams,
    #[nested(id_prefix = "pit", group = "Pitch")]
    pub pitch: PitchParams,
    #[nested(id_prefix = "vib", group = "Vibrato")]
    pub vibrato: VibratoParams,
    #[nested(id_prefix = "out", group = "Output")]
    pub output: OutputParams,
}

impl Default for PluckParams {
    fn default() -> Self {
        Self::with_defaults(&Patch::default())
    }
}

impl PluckParams {
    /// Parameters whose defaults are `patch`'s values.
    pub fn with_defaults(patch: &Patch) -> Self {
        Self {
            editor_state: EditorState::new(SIZE),
            preset: PresetState::default(),
            excitation: ExcitationParams::new(&patch.excitation),
            string: StringParams::new(&patch.string),
            release: ReleaseParams::new(&patch.release),
            tremolo: TremoloParams::new(&patch.tremolo),
            body: BodyParams::new(&patch.body),
            sympathetic: SympatheticParams::new(&patch.sympathetic),
            pitch: PitchParams::new(&patch.pitch),
            vibrato: VibratoParams::new(&patch.pitch),
            output: OutputParams::new(&patch.output),
        }
    }

    /// The synth settings the parameters make.
    pub fn patch(&self) -> Patch {
        self.patch_from(&Values::Current)
    }

    /// The synth settings `preset` makes, for rendering it without a host.
    pub fn preset_patch(preset: &Preset) -> Patch {
        let params = Self::default();
        params.patch_from(&Values::of_preset(&params, preset))
    }

    fn patch_from(&self, values: &Values) -> Patch {
        let (excitation, string) = (&self.excitation, &self.string);
        let (tremolo, sympathetic, vibrato) = (&self.tremolo, &self.sympathetic, &self.vibrato);
        Patch {
            excitation: ExcitationPatch {
                mode: values.choice(&excitation.mode).into(),
                hardness: values.float(&excitation.hardness),
                position: values.float(&excitation.position),
                strike_width: values.float(&excitation.strike_width) / 1000.0,
                velocity: values.float(&excitation.velocity),
            },
            string: StringPatch {
                decay: values.float(&string.decay) / 1000.0,
                damping: values.float(&string.damping),
                stiffness: values.float(&string.stiffness),
                courses: values.int(&string.courses) as usize,
                detune: values.float(&string.detune),
                spread: values.float(&string.spread),
            },
            release: ReleasePatch {
                let_ring: values.flag(&self.release.let_ring),
                time: values.float(&self.release.time) / 1000.0,
            },
            tremolo: TremoloPatch {
                enabled: values.flag(&tremolo.enabled),
                hz: values.float(&tremolo.rate),
                sync: values.flag(&tremolo.sync),
                beats: values.choice(&tremolo.division).beats(),
                humanize: values.float(&tremolo.humanize),
            },
            body: BodyPatch {
                body: values.choice(&self.body.body).into(),
                amount: values.float(&self.body.amount),
            },
            sympathetic: SympatheticPatch {
                amount: values.float(&sympathetic.amount),
                root: values.choice(&sympathetic.root).pitch_class(),
                set: values.choice(&sympathetic.set).into(),
            },
            pitch: PitchPatch {
                bend_range: values.int(&self.pitch.bend_range) as f32,
                vibrato_cents: values.float(&vibrato.depth),
                vibrato_hz: values.float(&vibrato.rate),
                vibrato_delay: values.float(&vibrato.delay) / 1000.0,
            },
            output: OutputPatch {
                level: values.float(&self.output.level),
                width: values.float(&self.output.width),
            },
        }
    }
}

impl PresetParams for PluckParams {
    fn preset_state(&self) -> &PresetState {
        &self.preset
    }
}

#[derive(Params)]
pub struct ExcitationParams {
    #[id = "mode"]
    pub mode: EnumParam<ExcitationParam>,
    #[id = "hard"]
    pub hardness: FloatParam,
    #[id = "pos"]
    pub position: FloatParam,
    #[id = "width"]
    pub strike_width: FloatParam,
    #[id = "vel"]
    pub velocity: FloatParam,
}

impl ExcitationParams {
    fn new(init: &ExcitationPatch) -> Self {
        let width = limits::STRIKE_WIDTH_SECONDS;
        Self {
            mode: EnumParam::new("Excitation", init.mode.into()),
            hardness: percent("Hardness", init.hardness, limits::HARDNESS),
            position: float("Position", init.position, limits::POSITION)
                .with_unit(" %")
                .with_step_size(0.001)
                .with_value_to_string(Arc::new(|value| {
                    format!("{:.1}", round_to(value * 100.0, 1))
                }))
                .with_string_to_value(formatters::s2v_f32_percentage()),
            strike_width: skewed(
                "Strike Width",
                init.strike_width * 1000.0,
                limits::Range::new(width.min * 1000.0, width.max * 1000.0),
                -1.0,
            )
            .with_step_size(0.01)
            .with_value_to_string(Arc::new(format_short_milliseconds))
            .with_string_to_value(Arc::new(parse_milliseconds)),
            velocity: percent("Velocity", init.velocity, limits::VELOCITY),
        }
    }
}

#[derive(Params)]
pub struct StringParams {
    #[id = "decay"]
    pub decay: FloatParam,
    #[id = "damp"]
    pub damping: FloatParam,
    #[id = "stiff"]
    pub stiffness: FloatParam,
    #[id = "courses"]
    pub courses: IntParam,
    #[id = "detune"]
    pub detune: FloatParam,
    #[id = "spread"]
    pub spread: FloatParam,
}

impl StringParams {
    fn new(init: &StringPatch) -> Self {
        Self {
            decay: time("Decay", init.decay, limits::DECAY_SECONDS, -2.0),
            damping: percent("Damping", init.damping, limits::DAMPING),
            stiffness: skewed("Stiffness", init.stiffness, limits::STIFFNESS, -1.5)
                .with_step_size(0.00001)
                .with_value_to_string(Arc::new(|b| format!("{:.5}", round_to(b, 5))))
                .with_string_to_value(Arc::new(|text| text.trim().parse().ok())),
            courses: IntParam::new(
                "Courses",
                init.courses as i32,
                IntRange::Linear {
                    min: 1,
                    max: limits::MAX_COURSES as i32,
                },
            )
            .with_value_to_string(Arc::new(|count| match count {
                1 => String::from("Single"),
                2 => String::from("Double"),
                _ => String::from("Triple"),
            }))
            .with_string_to_value(Arc::new(|text| {
                match text.trim().to_lowercase().as_str() {
                    "single" | "1" => Some(1),
                    "double" | "2" => Some(2),
                    "triple" | "3" => Some(3),
                    _ => None,
                }
            })),
            detune: float("Detune", init.detune, limits::DETUNE_CENTS)
                .with_unit(" ct")
                .with_step_size(0.1)
                .with_value_to_string(formatters::v2s_f32_rounded(1)),
            spread: percent("Spread", init.spread, limits::SPREAD),
        }
    }
}

#[derive(Params)]
pub struct ReleaseParams {
    #[id = "ring"]
    pub let_ring: BoolParam,
    #[id = "time"]
    pub time: FloatParam,
}

impl ReleaseParams {
    fn new(init: &ReleasePatch) -> Self {
        Self {
            let_ring: BoolParam::new("Let Ring", init.let_ring),
            time: time("Release", init.time, limits::RELEASE_SECONDS, -2.0),
        }
    }
}

#[derive(Params)]
pub struct TremoloParams {
    #[id = "on"]
    pub enabled: BoolParam,
    #[id = "rate"]
    pub rate: FloatParam,
    #[id = "sync"]
    pub sync: BoolParam,
    #[id = "div"]
    pub division: EnumParam<Division>,
    #[id = "human"]
    pub humanize: FloatParam,
}

impl TremoloParams {
    fn new(init: &TremoloPatch) -> Self {
        Self {
            enabled: BoolParam::new("Tremolo", init.enabled),
            rate: hz("Tremolo Rate", init.hz, limits::TREMOLO_HZ),
            sync: BoolParam::new("Tremolo Sync", init.sync),
            division: EnumParam::new("Tremolo Division", Division::nearest(init.beats)),
            humanize: percent("Humanize", init.humanize, limits::HUMANIZE),
        }
    }
}

#[derive(Params)]
pub struct BodyParams {
    #[id = "type"]
    pub body: EnumParam<BodyParam>,
    #[id = "amt"]
    pub amount: FloatParam,
}

impl BodyParams {
    fn new(init: &BodyPatch) -> Self {
        Self {
            body: EnumParam::new("Body", init.body.into()),
            amount: percent("Body Amount", init.amount, limits::BODY_AMOUNT),
        }
    }
}

#[derive(Params)]
pub struct SympatheticParams {
    #[id = "amt"]
    pub amount: FloatParam,
    #[id = "root"]
    pub root: EnumParam<RootParam>,
    #[id = "set"]
    pub set: EnumParam<SetParam>,
}

impl SympatheticParams {
    fn new(init: &SympatheticPatch) -> Self {
        Self {
            amount: percent(
                "Sympathetic Amount",
                init.amount,
                limits::SYMPATHETIC_AMOUNT,
            ),
            root: EnumParam::new("Sympathetic Root", RootParam::from_pitch_class(init.root)),
            set: EnumParam::new("Sympathetic Set", init.set.into()),
        }
    }
}

#[derive(Params)]
pub struct PitchParams {
    #[id = "bend"]
    pub bend_range: IntParam,
}

impl PitchParams {
    fn new(init: &PitchPatch) -> Self {
        Self {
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
        Self {
            depth: float("Vibrato Depth", init.vibrato_cents, limits::VIBRATO_CENTS)
                .with_unit(" ct")
                .with_step_size(0.1)
                .with_value_to_string(formatters::v2s_f32_rounded(1)),
            rate: hz("Vibrato Rate", init.vibrato_hz, limits::VIBRATO_HZ),
            delay: time(
                "Vibrato Delay",
                init.vibrato_delay,
                limits::VIBRATO_DELAY_SECONDS,
                -1.0,
            ),
        }
    }
}

#[derive(Params)]
pub struct OutputParams {
    #[id = "level"]
    pub level: FloatParam,
    #[id = "width"]
    pub width: FloatParam,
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
            width: percent("Width", init.width, limits::WIDTH),
        }
    }
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExcitationParam {
    #[id = "pluck"]
    Pluck,
    #[id = "strike"]
    Strike,
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyParam {
    #[id = "lute"]
    Lute,
    #[id = "harp"]
    Harp,
    #[id = "box"]
    Box,
    #[id = "bass"]
    Bass,
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetParam {
    #[id = "fifths"]
    Fifths,
    #[id = "major"]
    Major,
    #[id = "minor"]
    Minor,
    #[id = "penta"]
    #[name = "Pentatonic"]
    Pentatonic,
}

/// The sympathetic strings' root, a pitch class.
#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum RootParam {
    #[id = "c"]
    C,
    #[id = "cs"]
    #[name = "C♯"]
    CSharp,
    #[id = "d"]
    D,
    #[id = "eb"]
    #[name = "E♭"]
    EFlat,
    #[id = "e"]
    E,
    #[id = "f"]
    F,
    #[id = "fs"]
    #[name = "F♯"]
    FSharp,
    #[id = "g"]
    G,
    #[id = "ab"]
    #[name = "A♭"]
    AFlat,
    #[id = "a"]
    A,
    #[id = "bb"]
    #[name = "B♭"]
    BFlat,
    #[id = "b"]
    B,
}

impl RootParam {
    pub fn pitch_class(self) -> u8 {
        self.to_index() as u8
    }

    pub fn from_pitch_class(pitch_class: u8) -> Self {
        Self::from_index(pitch_class.min(11) as usize)
    }
}

/// Tempo-synced tremolo strokes, longest first.
#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Division {
    #[id = "8"]
    #[name = "1/8"]
    Eighth,
    #[id = "8t"]
    #[name = "1/8T"]
    EighthTriplet,
    #[id = "16"]
    #[name = "1/16"]
    Sixteenth,
    #[id = "16t"]
    #[name = "1/16T"]
    SixteenthTriplet,
    #[id = "32"]
    #[name = "1/32"]
    ThirtySecond,
    #[id = "32t"]
    #[name = "1/32T"]
    ThirtySecondTriplet,
    #[id = "64"]
    #[name = "1/64"]
    SixtyFourth,
}

impl Division {
    /// Beats (quarter notes) per stroke.
    pub fn beats(self) -> f32 {
        match self {
            Self::Eighth => 0.5,
            Self::EighthTriplet => 1.0 / 3.0,
            Self::Sixteenth => 0.25,
            Self::SixteenthTriplet => 1.0 / 6.0,
            Self::ThirtySecond => 0.125,
            Self::ThirtySecondTriplet => 1.0 / 12.0,
            Self::SixtyFourth => 0.0625,
        }
    }

    pub fn nearest(beats: f32) -> Self {
        (0..Self::variants().len())
            .map(Self::from_index)
            .min_by(|a, b| {
                (a.beats() - beats)
                    .abs()
                    .total_cmp(&(b.beats() - beats).abs())
            })
            .unwrap_or(Self::ThirtySecond)
    }
}

same_variants!(ExcitationParam, Excitation, [Pluck, Strike]);
same_variants!(BodyParam, Body, [Lute, Harp, Box, Bass]);
same_variants!(SetParam, SympatheticSet, [Fifths, Major, Minor, Pentatonic]);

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
        .with_value_to_string(Arc::new(|value| {
            format!("{:.0}", round_to(value * 100.0, 0))
        }))
        .with_string_to_value(formatters::s2v_f32_percentage())
}

/// A time in milliseconds over a range given in seconds.
fn time(name: &str, seconds: f32, range: limits::Range, skew: f32) -> FloatParam {
    let range = limits::Range::new(range.min * 1000.0, range.max * 1000.0);
    skewed(name, seconds * 1000.0, range, skew)
        .with_step_size(0.1)
        .with_value_to_string(Arc::new(format_milliseconds))
        .with_string_to_value(Arc::new(parse_milliseconds))
}

fn hz(name: &str, default: f32, range: limits::Range) -> FloatParam {
    skewed(name, default, range, -1.0)
        .with_step_size(0.01)
        .with_value_to_string(Arc::new(format_hz))
        .with_string_to_value(formatters::s2v_f32_hz_then_khz())
}

/// A hammer's contact time: "0.25 ms", "1.5 ms".
fn format_short_milliseconds(ms: f32) -> String {
    let hundredths = round_to(ms, 2);
    if hundredths < 1.0 {
        format!("{hundredths:.2} ms")
    } else {
        format!("{:.1} ms", round_to(ms, 1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids() -> Vec<String> {
        PluckParams::default()
            .param_map()
            .into_iter()
            .map(|(id, _, _)| id)
            .collect()
    }

    /// Spelled out independently of the param structs: renaming an id breaks saved songs.
    fn expected_ids() -> Vec<String> {
        [
            "exc_mode",
            "exc_hard",
            "exc_pos",
            "exc_width",
            "exc_vel",
            "str_decay",
            "str_damp",
            "str_stiff",
            "str_courses",
            "str_detune",
            "str_spread",
            "rel_ring",
            "rel_time",
            "trm_on",
            "trm_rate",
            "trm_sync",
            "trm_div",
            "trm_human",
            "body_type",
            "body_amt",
            "sym_amt",
            "sym_root",
            "sym_set",
            "pit_bend",
            "vib_depth",
            "vib_rate",
            "vib_delay",
            "out_level",
            "out_width",
        ]
        .map(String::from)
        .to_vec()
    }

    /// The ids songs and automation store are spelled out above, independently of the param
    /// structs, and their CLAP hashes never collide. Every value text round-trips through a
    /// host: clap-validator's `param-conversions` test samples each range at a few dozen
    /// points; this sweeps it densely, so unit or sign switches at rounding boundaries cannot
    /// hide.
    #[test]
    fn parameter_ids_are_stable_and_texts_round_trip_through_a_host() {
        let ids = ids();
        assert_eq!(ids, expected_ids());
        let mut hashes: Vec<u32> = ids.iter().map(|id| song::clap_param_id(id)).collect();
        hashes.sort_unstable();
        hashes.dedup();
        assert_eq!(hashes.len(), ids.len(), "two CLAP ids collide");

        assert_eq!(format_short_milliseconds(0.25), "0.25 ms");
        assert_eq!(format_short_milliseconds(0.999), "1.0 ms");
        assert_eq!(format_milliseconds(999.9), "1.00 s");
        assert_eq!(format_hz(12.0), "12.0 Hz");
        assert_eq!(Division::nearest(0.125), Division::ThirtySecond);
        assert_eq!(RootParam::from_pitch_class(7), RootParam::G);
        let params = PluckParams::default();
        for points in [33, 100, 20_001] {
            let failures = plugin_ui::format::text_round_trip_failures(&params, points);
            assert!(failures.is_empty(), "{points} points: {failures:#?}");
        }
    }
}

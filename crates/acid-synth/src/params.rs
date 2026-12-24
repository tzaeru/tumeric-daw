//! Plugin parameters and their mapping to `acid_core::Patch`.
//!
//! Parameter ids are stored in songs: never rename them. The tree:
//! - `wave`, `tune`, `cut`, `res`, `env`, `dec`, `acc`, `vol`: the TB-303's own controls.
//! - `sld_time`, `acc_at`: how long a slide takes, and which velocities are accents.
//! - `fol_*`: what the notes do to the filter.
//! - `m1_*`, `m2_*`: the two motions.
//! - `mut_*`: Mutate. `drv_*`: the drive.
//!
//! Defaults come from a `Patch`, normally `Patch::default()`.

use std::sync::Arc;

use acid_core::limits::{self, Range};
use acid_core::{
    DrivePatch, FilterPatch, FollowPatch, MotionPatch, MutatePatch, Patch, Shape, Waveform,
};
use nih_plug::prelude::*;
use plugin_ui::format::{format_milliseconds, hz_then_khz, parse_milliseconds, round_to};
use plugin_ui::presets::{Preset, PresetParams, PresetState, Values};
use plugin_ui::{EditorState, same_variants};

use crate::editor::SIZE;

#[derive(Params)]
pub struct AcidParams {
    #[persist = "editor-state"]
    pub editor_state: EditorState,
    /// The preset last loaded or saved, persisted as `preset-name` and `preset-file`.
    #[nested]
    pub preset: PresetState,
    #[id = "wave"]
    pub waveform: EnumParam<WaveformParam>,
    #[id = "tune"]
    pub tuning: FloatParam,
    #[id = "cut"]
    pub cutoff: FloatParam,
    #[id = "res"]
    pub resonance: FloatParam,
    #[id = "env"]
    pub env_mod: FloatParam,
    #[id = "dec"]
    pub decay: FloatParam,
    #[id = "acc"]
    pub accent: FloatParam,
    #[id = "vol"]
    pub volume: FloatParam,
    #[id = "sld_time"]
    pub slide_time: FloatParam,
    #[id = "acc_at"]
    pub accent_at: FloatParam,
    #[nested(id_prefix = "fol", group = "Follow")]
    pub follow: FollowParams,
    #[nested(id_prefix = "m1", group = "Motion 1")]
    pub motion1: MotionParams,
    #[nested(id_prefix = "m2", group = "Motion 2")]
    pub motion2: MotionParams,
    #[nested(id_prefix = "mut", group = "Mutate")]
    pub mutate: MutateParams,
    #[nested(id_prefix = "drv", group = "Drive")]
    pub drive: DriveParams,
}

impl Default for AcidParams {
    fn default() -> Self {
        Self::with_defaults(&Patch::default())
    }
}

impl AcidParams {
    /// Parameters whose defaults are `patch`'s values.
    pub fn with_defaults(patch: &Patch) -> Self {
        let filter = &patch.filter;
        Self {
            editor_state: EditorState::new(SIZE),
            preset: PresetState::default(),
            waveform: EnumParam::new("Wave", patch.waveform.into()),
            tuning: float("Tuning", patch.tuning_semitones, limits::TUNING_SEMITONES)
                .with_unit(" st")
                .with_step_size(0.01)
                .with_value_to_string(signed(2)),
            cutoff: hz("Cutoff", filter.cutoff_hz, limits::CUTOFF_HZ),
            resonance: percent("Resonance", filter.resonance),
            env_mod: percent("Env Mod", filter.env_mod),
            decay: time("Decay", filter.decay_seconds, limits::DECAY_SECONDS),
            accent: percent("Accent", patch.accent),
            volume: percent("Volume", patch.volume),
            slide_time: time("Slide Time", patch.slide_seconds, limits::SLIDE_SECONDS),
            accent_at: percent("Accent From", patch.accent_velocity),
            follow: FollowParams::new(&patch.follow),
            motion1: MotionParams::new(1, &patch.motions[0]),
            motion2: MotionParams::new(2, &patch.motions[1]),
            mutate: MutateParams::new(&patch.mutate),
            drive: DriveParams::new(&patch.drive),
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
        let (follow, mutate, drive) = (&self.follow, &self.mutate, &self.drive);
        Patch {
            waveform: values.choice(&self.waveform).into(),
            tuning_semitones: values.float(&self.tuning),
            filter: FilterPatch {
                cutoff_hz: values.float(&self.cutoff),
                resonance: values.float(&self.resonance),
                env_mod: values.float(&self.env_mod),
                decay_seconds: values.float(&self.decay) / 1000.0,
            },
            accent: values.float(&self.accent),
            accent_velocity: values.float(&self.accent_at),
            slide_seconds: values.float(&self.slide_time) / 1000.0,
            volume: values.float(&self.volume),
            follow: FollowPatch {
                cutoff: values.float(&follow.cutoff),
                resonance: values.float(&follow.resonance),
                velocity_octaves: values.float(&follow.velocity),
            },
            motions: self.motions().map(|motion| motion.patch(values)),
            mutate: MutatePatch {
                accent: values.float(&mutate.accent),
                slide: values.float(&mutate.slide),
                octave: values.float(&mutate.octave),
                bars: values.choice(&mutate.length).bars(),
                seed: values.int(&mutate.seed) as u32,
            },
            drive: DrivePatch {
                amount: values.float(&drive.amount),
                tone_hz: values.float(&drive.tone),
                accent: values.float(&drive.accent),
            },
        }
    }

    pub fn motions(&self) -> [&MotionParams; 2] {
        [&self.motion1, &self.motion2]
    }
}

impl PresetParams for AcidParams {
    fn preset_state(&self) -> &PresetState {
        &self.preset
    }
}

#[derive(Params)]
pub struct FollowParams {
    #[id = "cut"]
    pub cutoff: FloatParam,
    #[id = "res"]
    pub resonance: FloatParam,
    #[id = "vel"]
    pub velocity: FloatParam,
}

impl FollowParams {
    fn new(init: &FollowPatch) -> Self {
        Self {
            cutoff: signed_percent("Key to Cutoff", init.cutoff, limits::FOLLOW_CUTOFF),
            resonance: signed_percent("Key to Resonance", init.resonance, limits::FOLLOW_RESONANCE),
            velocity: octaves(
                "Velocity to Cutoff",
                init.velocity_octaves,
                limits::FOLLOW_VELOCITY_OCTAVES,
            ),
        }
    }
}

#[derive(Params)]
pub struct MotionParams {
    #[id = "shape"]
    pub shape: EnumParam<ShapeParam>,
    #[id = "len"]
    pub length: EnumParam<Length>,
    #[id = "cut"]
    pub cutoff: FloatParam,
    #[id = "res"]
    pub resonance: FloatParam,
    #[id = "env"]
    pub env_mod: FloatParam,
    #[id = "dec"]
    pub decay: FloatParam,
    #[id = "drv"]
    pub drive: FloatParam,
}

impl MotionParams {
    fn new(number: usize, init: &MotionPatch) -> Self {
        let name = |what: &str| format!("Motion {number} {what}");
        let depth = |what: &str, value: f32| signed_percent(name(what), value, limits::DEPTH);
        Self {
            shape: EnumParam::new(name("Shape"), init.shape.into()),
            length: EnumParam::new(name("Length"), Length::nearest(init.beats)),
            cutoff: octaves(name("Cutoff"), init.cutoff_octaves, limits::MOTION_OCTAVES),
            resonance: depth("Resonance", init.resonance),
            env_mod: depth("Env Mod", init.env_mod),
            decay: depth("Decay", init.decay),
            drive: depth("Drive", init.drive),
        }
    }

    pub fn patch(&self, values: &Values) -> MotionPatch {
        MotionPatch {
            shape: values.choice(&self.shape).into(),
            beats: values.choice(&self.length).beats(),
            cutoff_octaves: values.float(&self.cutoff),
            resonance: values.float(&self.resonance),
            env_mod: values.float(&self.env_mod),
            decay: values.float(&self.decay),
            drive: values.float(&self.drive),
        }
    }
}

#[derive(Params)]
pub struct MutateParams {
    #[id = "acc"]
    pub accent: FloatParam,
    #[id = "sld"]
    pub slide: FloatParam,
    #[id = "oct"]
    pub octave: FloatParam,
    #[id = "len"]
    pub length: EnumParam<Bars>,
    #[id = "seed"]
    pub seed: IntParam,
}

impl MutateParams {
    fn new(init: &MutatePatch) -> Self {
        Self {
            accent: percent("Mutate Accents", init.accent),
            slide: percent("Mutate Slides", init.slide),
            octave: percent("Mutate Octaves", init.octave),
            length: EnumParam::new("Mutate Length", Bars::nearest(init.bars)),
            seed: IntParam::new(
                "Mutate Dice",
                init.seed as i32,
                IntRange::Linear {
                    min: 0,
                    max: limits::MAX_SEED as i32,
                },
            ),
        }
    }
}

#[derive(Params)]
pub struct DriveParams {
    #[id = "amt"]
    pub amount: FloatParam,
    #[id = "tone"]
    pub tone: FloatParam,
    #[id = "acc"]
    pub accent: FloatParam,
}

impl DriveParams {
    fn new(init: &DrivePatch) -> Self {
        Self {
            amount: percent("Drive", init.amount),
            tone: hz("Drive Tone", init.tone_hz, limits::TONE_HZ),
            accent: percent("Accent to Drive", init.accent),
        }
    }
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaveformParam {
    #[id = "saw"]
    Saw,
    #[id = "square"]
    Square,
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapeParam {
    #[id = "tri"]
    #[name = "Up & down"]
    Triangle,
    #[id = "sine"]
    Sine,
    #[id = "up"]
    #[name = "Climb"]
    Up,
    #[id = "down"]
    #[name = "Fall"]
    Down,
    #[id = "random"]
    Random,
}

/// How long a motion's round is, longest first; a bar is four beats.
#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Length {
    #[id = "64bar"]
    #[name = "64 bars"]
    Bars64,
    #[id = "32bar"]
    #[name = "32 bars"]
    Bars32,
    #[id = "16bar"]
    #[name = "16 bars"]
    Bars16,
    #[id = "8bar"]
    #[name = "8 bars"]
    Bars8,
    #[id = "4bar"]
    #[name = "4 bars"]
    Bars4,
    #[id = "2bar"]
    #[name = "2 bars"]
    Bars2,
    #[id = "1bar"]
    #[name = "1 bar"]
    Bar,
    #[id = "2"]
    #[name = "1/2"]
    Half,
    #[id = "7_16"]
    #[name = "7/16"]
    Sixteenths7,
    #[id = "3_8"]
    #[name = "3/8"]
    Sixteenths6,
    #[id = "5_16"]
    #[name = "5/16"]
    Sixteenths5,
    #[id = "4"]
    #[name = "1/4"]
    Quarter,
    #[id = "3_16"]
    #[name = "3/16"]
    Sixteenths3,
    #[id = "8"]
    #[name = "1/8"]
    Eighth,
    #[id = "8t"]
    #[name = "1/8T"]
    EighthTriplet,
    #[id = "16"]
    #[name = "1/16"]
    Sixteenth,
}

impl Length {
    /// The length in beats (quarter notes).
    pub fn beats(self) -> f32 {
        match self {
            Self::Bars64 => 256.0,
            Self::Bars32 => 128.0,
            Self::Bars16 => 64.0,
            Self::Bars8 => 32.0,
            Self::Bars4 => 16.0,
            Self::Bars2 => 8.0,
            Self::Bar => 4.0,
            Self::Half => 2.0,
            Self::Sixteenths7 => 1.75,
            Self::Sixteenths6 => 1.5,
            Self::Sixteenths5 => 1.25,
            Self::Quarter => 1.0,
            Self::Sixteenths3 => 0.75,
            Self::Eighth => 0.5,
            Self::EighthTriplet => 1.0 / 3.0,
            Self::Sixteenth => 0.25,
        }
    }

    pub fn nearest(beats: f32) -> Self {
        nearest(|length: Self| length.beats(), beats)
    }
}

/// How many bars Mutate goes through before it repeats.
#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bars {
    #[id = "1"]
    #[name = "1 bar"]
    One,
    #[id = "2"]
    #[name = "2 bars"]
    Two,
    #[id = "4"]
    #[name = "4 bars"]
    Four,
    #[id = "8"]
    #[name = "8 bars"]
    Eight,
    #[id = "16"]
    #[name = "16 bars"]
    Sixteen,
}

impl Bars {
    pub fn bars(self) -> u32 {
        1 << self.to_index()
    }

    pub fn nearest(bars: u32) -> Self {
        nearest(|length: Self| length.bars() as f32, bars as f32)
    }
}

/// The variant whose `value` is closest to `wanted`.
fn nearest<T: Enum>(value: impl Fn(T) -> f32, wanted: f32) -> T {
    let distance = |index: usize| (value(T::from_index(index)) - wanted).abs();
    let closest = (0..T::variants().len()).min_by(|&a, &b| distance(a).total_cmp(&distance(b)));
    T::from_index(closest.unwrap_or(0))
}

same_variants!(WaveformParam, Waveform, [Saw, Square]);
same_variants!(ShapeParam, Shape, [Triangle, Sine, Up, Down, Random]);

fn float(name: impl Into<String>, default: f32, range: Range) -> FloatParam {
    FloatParam::new(
        name,
        default,
        FloatRange::Linear {
            min: range.min,
            max: range.max,
        },
    )
}

fn percent(name: &str, default: f32) -> FloatParam {
    float(name, default, limits::UNIT)
        .with_unit(" %")
        .with_value_to_string(formatters::v2s_f32_percentage(0))
        .with_string_to_value(formatters::s2v_f32_percentage())
}

/// A depth either way: "+50 %", "0 %", "-50 %".
fn signed_percent(name: impl Into<String>, default: f32, range: Range) -> FloatParam {
    let text = signed(0);
    float(name, default, range)
        .with_unit(" %")
        .with_value_to_string(Arc::new(move |value| text(value * 100.0)))
        .with_string_to_value(formatters::s2v_f32_percentage())
}

fn octaves(name: impl Into<String>, default: f32, range: Range) -> FloatParam {
    float(name, default, range)
        .with_unit(" oct")
        .with_step_size(0.01)
        .with_value_to_string(signed(2))
}

/// A number with its sign, "+1.50", and zero without one.
fn signed(digits: usize) -> Arc<dyn Fn(f32) -> String + Send + Sync> {
    Arc::new(move |value| {
        let rounded = round_to(value, digits);
        if rounded > 0.0 {
            format!("+{rounded:.digits$}")
        } else {
            format!("{rounded:.digits$}")
        }
    })
}

fn hz(name: &str, default: f32, range: Range) -> FloatParam {
    FloatParam::new(
        name,
        default,
        FloatRange::Skewed {
            min: range.min,
            max: range.max,
            factor: FloatRange::skew_factor(-1.8),
        },
    )
    .with_value_to_string(hz_then_khz(0))
    .with_string_to_value(formatters::s2v_f32_hz_then_khz())
}

/// A time in milliseconds over a range given in seconds.
fn time(name: &str, seconds: f32, range: Range) -> FloatParam {
    FloatParam::new(
        name,
        seconds * 1000.0,
        FloatRange::Skewed {
            min: range.min * 1000.0,
            max: range.max * 1000.0,
            factor: FloatRange::skew_factor(-1.5),
        },
    )
    .with_step_size(0.1)
    .with_value_to_string(Arc::new(format_milliseconds))
    .with_string_to_value(Arc::new(parse_milliseconds))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The ids songs and automation store never change and their CLAP hashes never collide,
    /// and every value text round-trips through a host. Spelled out independently of the param
    /// structs: renaming an id breaks saved songs.
    #[test]
    fn parameter_ids_are_stable_and_texts_round_trip_through_a_host() {
        let params = AcidParams::default();
        let ids: Vec<String> = params
            .param_map()
            .into_iter()
            .map(|(id, _, _)| id)
            .collect();
        let expected = "wave tune cut res env dec acc vol sld_time acc_at \
             fol_cut fol_res fol_vel \
             m1_shape m1_len m1_cut m1_res m1_env m1_dec m1_drv \
             m2_shape m2_len m2_cut m2_res m2_env m2_dec m2_drv \
             mut_acc mut_sld mut_oct mut_len mut_seed drv_amt drv_tone drv_acc";
        assert_eq!(ids, expected.split_whitespace().collect::<Vec<_>>());
        let mut hashes: Vec<u32> = ids.iter().map(|id| song::clap_param_id(id)).collect();
        hashes.sort_unstable();
        hashes.dedup();
        assert_eq!(hashes.len(), ids.len(), "two CLAP ids collide");

        assert_eq!(params.patch(), Patch::default());
        for points in [33, 100, 20_001] {
            let failures = plugin_ui::format::text_round_trip_failures(&params, points);
            assert!(failures.is_empty(), "{points} points: {failures:#?}");
        }
    }
}

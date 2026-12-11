//! Plugin parameters and their mapping to `sub_core::Patch`.
//!
//! Parameter ids are stored in songs and presets: never rename them. The tree:
//! - `src_*`: the source's levels (`sine`, `tri`, `saw`, `sqr`, `noise`, `sub`), the sine's
//!   harmonics `harm`, the pulse width `pw`, the sub octave `subo` and the detune `det`.
//! - `drv_*`: the drive (`amt`, `curve`).
//! - `hp_*`: the high-pass (`cut`, `res`).
//! - `lp_*`: the low-pass (`slope`, `cut`, `res`, `env`, `key`, `vel`) and its envelope (`atk`,
//!   `dec`, `sus`, `rel`).
//! - `amp_*`: the amp envelope (`atk`, `dec`, `sus`, `rel`) and velocity `vel`.
//! - `lfo1_*`, `lfo2_*`: the LFOs (`wave`, `rate`, `sync`, `div`, `key`, `fade`) and their two
//!   routes (`dst_a`, `amt_a`, `dst_b`, `amt_b`).
//! - `eq_*`: the EQ's gains (`low`, `mid`, `high`) and frequencies (`lowhz`, `midhz`, `highhz`).
//! - `ph_*`: Phantom (`amt`, `spk`).
//! - `vc_*`: voice handling (`mode`, `glide`, `oct`, `bend`).
//! - `out_*`: the output (`level`).
//!
//! Times are milliseconds here and seconds in the patch. Defaults come from a `Patch`, normally
//! `Patch::default()`.
//!
//! The speaker check is not a parameter: it lives in [`SubParams::speaker_check`], which nothing
//! saves, so a song or preset can never be left playing through it (see `speaker_check`).

use std::sync::Arc;

use fm_params::build::{float, gain, milliseconds, skewed, time};
use fm_params::params::{SyncDivision, VoiceModeParam};
use nih_plug::prelude::*;
use plugin_ui::format::{self, format_hz, round_to};
use plugin_ui::presets::{Preset, PresetParams, PresetState, Values};
use plugin_ui::{EditorState, same_variants};
use sub_core::limits::{self, ROUTES};
use sub_core::{
    AmpPatch, DriveCurve, DrivePatch, EnvelopePatch, EqPatch, FilterSlope, HighPassPatch, LfoPatch,
    LfoRoute, LfoTarget, LfoWave, LowPassPatch, Patch, PhantomPatch, SourcePatch, SubOctave,
    VoicePatch,
};

use crate::editor;
use crate::speaker_check::SpeakerCheck;

#[derive(Params)]
pub struct SubParams {
    #[persist = "editor-state"]
    pub editor_state: EditorState,
    /// The preset last loaded or saved, persisted as `preset-name` and `preset-file`.
    #[nested]
    pub preset: PresetState,
    #[nested(id_prefix = "src", group = "Source")]
    pub source: SourceParams,
    #[nested(id_prefix = "drv", group = "Drive")]
    pub drive: DriveParams,
    #[nested(id_prefix = "hp", group = "High-pass")]
    pub high_pass: HighPassParams,
    #[nested(id_prefix = "lp", group = "Low-pass")]
    pub low_pass: LowPassParams,
    #[nested(id_prefix = "amp", group = "Amp")]
    pub amp: AmpParams,
    #[nested(id_prefix = "lfo1", group = "LFO 1")]
    pub lfo1: LfoParams,
    #[nested(id_prefix = "lfo2", group = "LFO 2")]
    pub lfo2: LfoParams,
    #[nested(id_prefix = "eq", group = "EQ")]
    pub eq: EqParams,
    #[nested(id_prefix = "ph", group = "Phantom")]
    pub phantom: PhantomParams,
    #[nested(id_prefix = "vc", group = "Voice")]
    pub voice: VoiceParams,
    #[nested(id_prefix = "out", group = "Output")]
    pub output: OutputParams,
    /// The editor's speaker check: plays the output through a small speaker's bass roll-off.
    /// Not a parameter and never saved (the `Params` derive skips unannotated fields).
    pub speaker_check: Arc<SpeakerCheck>,
}

impl Default for SubParams {
    fn default() -> Self {
        Self::with_defaults(&Patch::default())
    }
}

impl PresetParams for SubParams {
    fn preset_state(&self) -> &PresetState {
        &self.preset
    }
}

impl SubParams {
    /// Parameters whose defaults are `patch`'s values.
    pub fn with_defaults(patch: &Patch) -> Self {
        let [lfo1, lfo2] = &patch.lfos;
        Self {
            editor_state: EditorState::new(editor::SIZE),
            preset: PresetState::default(),
            source: SourceParams::new(&patch.source),
            drive: DriveParams::new(&patch.drive),
            high_pass: HighPassParams::new(&patch.high_pass),
            low_pass: LowPassParams::new(&patch.low_pass),
            amp: AmpParams::new(&patch.amp),
            lfo1: LfoParams::new(1, lfo1),
            lfo2: LfoParams::new(2, lfo2),
            eq: EqParams::new(&patch.eq),
            phantom: PhantomParams::new(&patch.phantom),
            voice: VoiceParams::new(&patch.voice),
            output: OutputParams::new(patch.level),
            speaker_check: Arc::default(),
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

    pub fn lfo(&self, index: usize) -> &LfoParams {
        [&self.lfo1, &self.lfo2][index]
    }

    fn patch_from(&self, values: &Values) -> Patch {
        let (source, low_pass, amp) = (&self.source, &self.low_pass, &self.amp);
        let (eq, voice) = (&self.eq, &self.voice);
        Patch {
            source: SourcePatch {
                sine: values.float(&source.sine),
                triangle: values.float(&source.triangle),
                saw: values.float(&source.saw),
                square: values.float(&source.square),
                noise: values.float(&source.noise),
                sub: values.float(&source.sub),
                harmonics: values.float(&source.harmonics),
                pulse_width: values.float(&source.pulse_width),
                sub_octave: values.choice(&source.sub_octave).into(),
                detune_cents: values.float(&source.detune),
            },
            drive: DrivePatch {
                amount: values.float(&self.drive.amount),
                curve: values.choice(&self.drive.curve).into(),
            },
            high_pass: HighPassPatch {
                cutoff_hz: values.float(&self.high_pass.cutoff),
                resonance: values.float(&self.high_pass.resonance),
            },
            low_pass: LowPassPatch {
                slope: values.choice(&low_pass.slope).into(),
                cutoff_hz: values.float(&low_pass.cutoff),
                resonance: values.float(&low_pass.resonance),
                envelope_octaves: values.float(&low_pass.envelope_amount),
                key_tracking: values.float(&low_pass.key_tracking),
                velocity: values.float(&low_pass.velocity),
                envelope: low_pass.envelope.patch(values),
            },
            amp: AmpPatch {
                envelope: amp.envelope.patch(values),
                velocity: values.float(&amp.velocity),
            },
            lfos: [self.lfo1.patch(values), self.lfo2.patch(values)],
            eq: EqPatch {
                low_db: values.float(&eq.low_db),
                low_hz: values.float(&eq.low_hz),
                mid_db: values.float(&eq.mid_db),
                mid_hz: values.float(&eq.mid_hz),
                high_db: values.float(&eq.high_db),
                high_hz: values.float(&eq.high_hz),
            },
            phantom: PhantomPatch {
                amount: values.float(&self.phantom.amount),
                speaker_hz: values.float(&self.phantom.speaker_hz),
            },
            voice: VoicePatch {
                mode: values.choice(&voice.mode).into(),
                glide: values.float(&voice.glide) / 1000.0,
                octave: values.int(&voice.octave),
                bend_semitones: values.int(&voice.bend_range) as f32,
            },
            level: values.float(&self.output.level),
        }
    }
}

#[derive(Params)]
pub struct SourceParams {
    #[id = "sine"]
    pub sine: FloatParam,
    #[id = "tri"]
    pub triangle: FloatParam,
    #[id = "saw"]
    pub saw: FloatParam,
    #[id = "sqr"]
    pub square: FloatParam,
    #[id = "noise"]
    pub noise: FloatParam,
    #[id = "sub"]
    pub sub: FloatParam,
    #[id = "harm"]
    pub harmonics: FloatParam,
    #[id = "pw"]
    pub pulse_width: FloatParam,
    #[id = "subo"]
    pub sub_octave: EnumParam<SubOctaveParam>,
    #[id = "det"]
    pub detune: FloatParam,
}

impl SourceParams {
    fn new(init: &SourcePatch) -> Self {
        let level = |name: &str, value: f32| percent(name, value, limits::WAVE_LEVEL);
        Self {
            sine: level("Sine", init.sine),
            triangle: level("Triangle", init.triangle),
            saw: level("Saw", init.saw),
            square: level("Square", init.square),
            noise: level("Noise", init.noise),
            sub: level("Sub", init.sub),
            harmonics: percent("Harmonics", init.harmonics, limits::HARMONICS),
            pulse_width: percent("Pulse Width", init.pulse_width, limits::PULSE_WIDTH),
            sub_octave: EnumParam::new("Sub Octave", init.sub_octave.into()),
            detune: skewed("Detune", init.detune_cents, limits::DETUNE_CENTS, -1.5)
                .with_unit(" ct")
                .with_step_size(0.1)
                .with_value_to_string(Arc::new(|cents| format!("{:.1}", round_to(cents, 1)))),
        }
    }
}

#[derive(Params)]
pub struct DriveParams {
    #[id = "amt"]
    pub amount: FloatParam,
    #[id = "curve"]
    pub curve: EnumParam<DriveCurveParam>,
}

impl DriveParams {
    fn new(init: &DrivePatch) -> Self {
        Self {
            amount: percent("Drive", init.amount, limits::DRIVE),
            curve: EnumParam::new("Drive Curve", init.curve.into()),
        }
    }
}

#[derive(Params)]
pub struct HighPassParams {
    #[id = "cut"]
    pub cutoff: FloatParam,
    #[id = "res"]
    pub resonance: FloatParam,
}

impl HighPassParams {
    fn new(init: &HighPassPatch) -> Self {
        Self {
            cutoff: cutoff("HP Cutoff", init.cutoff_hz, limits::HIGH_PASS_HZ),
            resonance: percent("HP Resonance", init.resonance, limits::RESONANCE),
        }
    }
}

#[derive(Params)]
pub struct LowPassParams {
    #[id = "slope"]
    pub slope: EnumParam<FilterSlopeParam>,
    #[id = "cut"]
    pub cutoff: FloatParam,
    #[id = "res"]
    pub resonance: FloatParam,
    #[id = "env"]
    pub envelope_amount: FloatParam,
    #[id = "key"]
    pub key_tracking: FloatParam,
    #[id = "vel"]
    pub velocity: FloatParam,
    #[nested]
    pub envelope: EnvelopeParams,
}

impl LowPassParams {
    fn new(init: &LowPassPatch) -> Self {
        Self {
            slope: EnumParam::new("LP Slope", init.slope.into()),
            cutoff: cutoff("LP Cutoff", init.cutoff_hz, limits::LOW_PASS_HZ),
            resonance: percent("LP Resonance", init.resonance, limits::RESONANCE),
            envelope_amount: float(
                "LP Env Amount",
                init.envelope_octaves,
                limits::FILTER_ENVELOPE_OCTAVES,
            )
            .with_unit(" oct")
            .with_step_size(0.01)
            .with_value_to_string(Arc::new(|octaves| format!("{:+.2}", round_to(octaves, 2)))),
            key_tracking: percent("LP Key Tracking", init.key_tracking, limits::KEY_TRACKING),
            velocity: percent("LP Velocity", init.velocity, limits::VELOCITY),
            envelope: EnvelopeParams::new("Filter", &init.envelope),
        }
    }
}

/// An ADSR: `atk`, `dec`, `sus`, `rel`, nested without a prefix of its own.
#[derive(Params)]
pub struct EnvelopeParams {
    #[id = "atk"]
    pub attack: FloatParam,
    #[id = "dec"]
    pub decay: FloatParam,
    #[id = "sus"]
    pub sustain: FloatParam,
    #[id = "rel"]
    pub release: FloatParam,
}

impl EnvelopeParams {
    fn new(label: &str, init: &EnvelopePatch) -> Self {
        Self {
            attack: milliseconds(format!("{label} Attack"), init.attack),
            decay: milliseconds(format!("{label} Decay"), init.decay),
            sustain: percent(&format!("{label} Sustain"), init.sustain, limits::SUSTAIN),
            release: milliseconds(format!("{label} Release"), init.release),
        }
    }

    fn patch(&self, values: &Values) -> EnvelopePatch {
        EnvelopePatch {
            attack: values.float(&self.attack) / 1000.0,
            decay: values.float(&self.decay) / 1000.0,
            sustain: values.float(&self.sustain),
            release: values.float(&self.release) / 1000.0,
        }
    }
}

#[derive(Params)]
pub struct AmpParams {
    #[nested]
    pub envelope: EnvelopeParams,
    #[id = "vel"]
    pub velocity: FloatParam,
}

impl AmpParams {
    fn new(init: &AmpPatch) -> Self {
        Self {
            envelope: EnvelopeParams::new("Amp", &init.envelope),
            velocity: percent("Amp Velocity", init.velocity, limits::VELOCITY),
        }
    }
}

/// One LFO and its two routes.
#[derive(Params)]
pub struct LfoParams {
    #[id = "wave"]
    pub wave: EnumParam<LfoWaveParam>,
    #[id = "rate"]
    pub rate: FloatParam,
    #[id = "sync"]
    pub sync: BoolParam,
    #[id = "div"]
    pub division: EnumParam<SyncDivision>,
    #[id = "key"]
    pub key_sync: BoolParam,
    #[id = "fade"]
    pub fade: FloatParam,
    #[id = "dst_a"]
    pub target_a: EnumParam<LfoTargetParam>,
    #[id = "amt_a"]
    pub depth_a: FloatParam,
    #[id = "dst_b"]
    pub target_b: EnumParam<LfoTargetParam>,
    #[id = "amt_b"]
    pub depth_b: FloatParam,
}

impl LfoParams {
    fn new(number: usize, init: &LfoPatch) -> Self {
        let label = format!("LFO {number}");
        let [a, b] = init.routes;
        Self {
            wave: EnumParam::new(format!("{label} Wave"), init.wave.into()),
            rate: hz(&format!("{label} Rate"), init.rate_hz, limits::LFO_HZ, -1.5),
            sync: BoolParam::new(format!("{label} Sync"), init.sync),
            division: EnumParam::new(
                format!("{label} Division"),
                SyncDivision::nearest(init.sync_beats),
            ),
            key_sync: BoolParam::new(format!("{label} Key Sync"), init.key_sync),
            fade: time(
                format!("{label} Fade"),
                init.fade,
                limits::LFO_FADE_SECONDS,
                -2.0,
            ),
            target_a: EnumParam::new(format!("{label} Target A"), a.target.into()),
            depth_a: depth(&format!("{label} Depth A"), a.depth),
            target_b: EnumParam::new(format!("{label} Target B"), b.target.into()),
            depth_b: depth(&format!("{label} Depth B"), b.depth),
        }
    }

    /// The routes' target and depth parameters, in slot order.
    pub fn routes(&self) -> [(&EnumParam<LfoTargetParam>, &FloatParam); ROUTES] {
        [
            (&self.target_a, &self.depth_a),
            (&self.target_b, &self.depth_b),
        ]
    }

    fn patch(&self, values: &Values) -> LfoPatch {
        LfoPatch {
            wave: values.choice(&self.wave).into(),
            rate_hz: values.float(&self.rate),
            sync: values.flag(&self.sync),
            sync_beats: values.choice(&self.division).beats(),
            key_sync: values.flag(&self.key_sync),
            fade: values.float(&self.fade) / 1000.0,
            routes: self.routes().map(|(target, depth)| LfoRoute {
                target: values.choice(target).into(),
                depth: values.float(depth),
            }),
        }
    }
}

#[derive(Params)]
pub struct EqParams {
    #[id = "low"]
    pub low_db: FloatParam,
    #[id = "mid"]
    pub mid_db: FloatParam,
    #[id = "high"]
    pub high_db: FloatParam,
    #[id = "lowhz"]
    pub low_hz: FloatParam,
    #[id = "midhz"]
    pub mid_hz: FloatParam,
    #[id = "highhz"]
    pub high_hz: FloatParam,
}

impl EqParams {
    fn new(init: &EqPatch) -> Self {
        Self {
            low_db: decibels("EQ Low", init.low_db, limits::EQ_GAIN_DB),
            mid_db: decibels("EQ Mid", init.mid_db, limits::EQ_GAIN_DB),
            high_db: decibels("EQ High", init.high_db, limits::EQ_GAIN_DB),
            low_hz: hz("EQ Low Hz", init.low_hz, limits::EQ_LOW_HZ, -1.5),
            mid_hz: hz("EQ Mid Hz", init.mid_hz, limits::EQ_MID_HZ, -1.5),
            high_hz: hz("EQ High Hz", init.high_hz, limits::EQ_HIGH_HZ, -1.5),
        }
    }
}

#[derive(Params)]
pub struct PhantomParams {
    #[id = "amt"]
    pub amount: FloatParam,
    #[id = "spk"]
    pub speaker_hz: FloatParam,
}

impl PhantomParams {
    fn new(init: &PhantomPatch) -> Self {
        Self {
            amount: percent("Phantom", init.amount, limits::PHANTOM),
            speaker_hz: skewed("Speaker", init.speaker_hz, limits::SPEAKER_HZ, -1.0)
                .with_step_size(1.0)
                .with_value_to_string(format::hz_then_khz(0))
                .with_string_to_value(formatters::s2v_f32_hz_then_khz()),
        }
    }
}

/// Note handling for the whole synth.
#[derive(Params)]
pub struct VoiceParams {
    #[id = "mode"]
    pub mode: EnumParam<VoiceModeParam>,
    #[id = "glide"]
    pub glide: FloatParam,
    #[id = "oct"]
    pub octave: IntParam,
    #[id = "bend"]
    pub bend_range: IntParam,
}

impl VoiceParams {
    fn new(init: &VoicePatch) -> Self {
        Self {
            mode: EnumParam::new("Voice Mode", init.mode.into()),
            glide: time("Glide", init.glide, limits::GLIDE_SECONDS, -2.0),
            octave: IntParam::new(
                "Octave",
                init.octave,
                IntRange::Linear {
                    min: -limits::OCTAVES,
                    max: limits::OCTAVES,
                },
            )
            .with_value_to_string(Arc::new(|octave| format!("{octave:+}")))
            .with_string_to_value(Arc::new(|text| text.trim().parse().ok())),
            bend_range: IntParam::new(
                "Bend Range",
                init.bend_semitones.round() as i32,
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
pub struct OutputParams {
    #[id = "level"]
    pub level: FloatParam,
}

impl OutputParams {
    fn new(level: f32) -> Self {
        Self {
            level: gain("Level", level, limits::LEVEL),
        }
    }
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubOctaveParam {
    #[id = "1"]
    #[name = "−1 oct"]
    One,
    #[id = "2"]
    #[name = "−2 oct"]
    Two,
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriveCurveParam {
    #[id = "soft"]
    Soft,
    #[id = "warm"]
    Warm,
    #[id = "fold"]
    Fold,
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterSlopeParam {
    #[id = "12"]
    #[name = "12 dB"]
    Db12,
    #[id = "24"]
    #[name = "24 dB"]
    Db24,
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum LfoWaveParam {
    #[id = "sine"]
    Sine,
    #[id = "tri"]
    Triangle,
    #[id = "saw"]
    Saw,
    #[id = "square"]
    Square,
    #[id = "random"]
    Random,
    #[id = "drift"]
    Drift,
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum LfoTargetParam {
    #[id = "off"]
    Off,
    #[id = "pitch"]
    Pitch,
    #[id = "cutoff"]
    Cutoff,
    #[id = "level"]
    Level,
    #[id = "pan"]
    Pan,
    #[id = "pw"]
    #[name = "Pulse Width"]
    PulseWidth,
    #[id = "harm"]
    Harmonics,
    #[id = "noise"]
    Noise,
}

same_variants!(SubOctaveParam, SubOctave, [One, Two]);
same_variants!(DriveCurveParam, DriveCurve, [Soft, Warm, Fold]);
same_variants!(FilterSlopeParam, FilterSlope, [Db12, Db24]);
same_variants!(
    LfoWaveParam,
    LfoWave,
    [Sine, Triangle, Saw, Square, Random, Drift]
);
same_variants!(
    LfoTargetParam,
    LfoTarget,
    [Off, Pitch, Cutoff, Level, Pan, PulseWidth, Harmonics, Noise]
);

/// Shown in whole percent, rounded first so that nothing reads "-0 %".
fn percent(name: &str, default: f32, range: limits::Range) -> FloatParam {
    float(name, default, range)
        .with_unit(" %")
        .with_value_to_string(Arc::new(|value| {
            format!("{:.0}", round_to(value * 100.0, 0))
        }))
        .with_string_to_value(formatters::s2v_f32_percentage())
}

/// A frequency on a skewed range: "0.50 Hz", "440.0 Hz", "2.50 kHz".
fn hz(name: &str, default: f32, range: limits::Range, skew: f32) -> FloatParam {
    skewed(name, default, range, skew)
        .with_value_to_string(Arc::new(format_hz))
        .with_string_to_value(formatters::s2v_f32_hz_then_khz())
}

/// A filter cutoff: skewed so the knob's middle sits in the low hundreds of hertz.
fn cutoff(name: &str, default: f32, range: limits::Range) -> FloatParam {
    hz(name, default, range, -2.0)
}

fn decibels(name: &str, default: f32, range: limits::Range) -> FloatParam {
    float(name, default, range)
        .with_unit(" dB")
        .with_step_size(0.1)
        .with_value_to_string(Arc::new(|db| format!("{:.1}", round_to(db, 1))))
}

/// An LFO route's depth, -1..1, finer near zero: "+25 %", "−5 %", "0 %".
fn depth(name: &str, default: f32) -> FloatParam {
    FloatParam::new(
        name,
        default,
        FloatRange::SymmetricalSkewed {
            min: limits::LFO_DEPTH.min,
            max: limits::LFO_DEPTH.max,
            factor: FloatRange::skew_factor(-1.0),
            center: 0.0,
        },
    )
    .with_unit(" %")
    .with_value_to_string(Arc::new(format_signed_percent))
    .with_string_to_value(Arc::new(parse_signed_percent))
}

/// A fraction as whole signed percent with a typographic minus: "+25", "−5", "0". The sign is
/// chosen after rounding, so -0.004 reads "0".
fn format_signed_percent(fraction: f32) -> String {
    let percent = round_to(fraction * 100.0, 0);
    if percent > 0.0 {
        format!("+{percent:.0}")
    } else if percent < 0.0 {
        format!("−{:.0}", -percent)
    } else {
        String::from("0")
    }
}

/// Accepts "+25 %", "−5 %", "-5" and "0.3 %".
fn parse_signed_percent(text: &str) -> Option<f32> {
    let text = text.trim().trim_end_matches('%').trim().replace('−', "-");
    text.parse::<f32>().ok().map(|percent| percent / 100.0)
}

#[cfg(test)]
mod tests {
    use plugin_ui::format::format_milliseconds;

    use super::*;

    fn ids() -> Vec<String> {
        SubParams::default()
            .param_map()
            .into_iter()
            .map(|(id, _, _)| id)
            .collect()
    }

    /// Spelled out independently of the param structs: renaming an id breaks saved songs.
    fn expected_ids() -> Vec<String> {
        let mut ids: Vec<String> = [
            "src_sine",
            "src_tri",
            "src_saw",
            "src_sqr",
            "src_noise",
            "src_sub",
            "src_harm",
            "src_pw",
            "src_subo",
            "src_det",
            "drv_amt",
            "drv_curve",
            "hp_cut",
            "hp_res",
            "lp_slope",
            "lp_cut",
            "lp_res",
            "lp_env",
            "lp_key",
            "lp_vel",
            "lp_atk",
            "lp_dec",
            "lp_sus",
            "lp_rel",
            "amp_atk",
            "amp_dec",
            "amp_sus",
            "amp_rel",
            "amp_vel",
        ]
        .map(String::from)
        .to_vec();
        for n in 1..=2 {
            for id in [
                "wave", "rate", "sync", "div", "key", "fade", "dst_a", "amt_a", "dst_b", "amt_b",
            ] {
                ids.push(format!("lfo{n}_{id}"));
            }
        }
        ids.extend(
            [
                "eq_low",
                "eq_mid",
                "eq_high",
                "eq_lowhz",
                "eq_midhz",
                "eq_highhz",
                "ph_amt",
                "ph_spk",
                "vc_mode",
                "vc_glide",
                "vc_oct",
                "vc_bend",
                "out_level",
            ]
            .map(String::from),
        );
        ids
    }

    /// Saved songs and the importer address parameters by id, so the ids never change and
    /// their CLAP hashes never collide; every value text reads back through a host.
    #[test]
    fn parameter_ids_are_stable_and_value_texts_round_trip_through_a_host() {
        let ids = ids();
        assert_eq!(ids, expected_ids());
        let mut hashes: Vec<u32> = ids.iter().map(|id| song::clap_param_id(id)).collect();
        hashes.sort_unstable();
        hashes.dedup();
        assert_eq!(hashes.len(), ids.len(), "two CLAP ids collide");

        assert_eq!(format_signed_percent(0.25), "+25");
        assert_eq!(format_signed_percent(-0.05), "−5");
        assert_eq!(format_signed_percent(-0.004), "0");
        assert_eq!(parse_signed_percent("−5 %"), Some(-0.05));
        assert_eq!(parse_signed_percent("+25 %"), Some(0.25));
        assert_eq!(format_hz(1_000.0), "1.00 kHz");
        assert_eq!(format_milliseconds(999.9), "1.00 s");
        let params = SubParams::default();
        assert_eq!(
            params.low_pass.envelope_amount.normalized_value_to_string(
                params.low_pass.envelope_amount.preview_normalized(2.0),
                true
            ),
            "+2.00 oct"
        );
        assert_eq!(
            params
                .voice
                .octave
                .normalized_value_to_string(params.voice.octave.preview_normalized(1), true),
            "+1"
        );
        for points in [33, 100, 20_001] {
            let failures = plugin_ui::format::text_round_trip_failures(&params, points);
            assert!(failures.is_empty(), "{points} points: {failures:#?}");
        }
    }
}

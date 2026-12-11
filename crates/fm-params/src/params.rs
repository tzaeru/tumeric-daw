//! Plugin parameters and their mapping to `fm_core::Patch`.
//!
//! Parameter ids are stored in songs and presets: never rename them. The tree:
//! - `c1_*`, `c2_*`: each chain's switch, transpose and fine tune, and its operators `car`
//!   (Carrier 1/2), `ma` (A1/A2) and `mb` (B1/B2), e.g. `c2_mb_atk` is B2's attack.
//! - `in_a1_*`, `in_a2_*`, `in_c1_*`, `in_c2_*`: the input boxes of A1, A2, Carrier 1 and
//!   Carrier 2: sources (`src_b1`, `src_b2` or `src_a1`, `src_a2`), `mode`, `bal`, `stk` and
//!   the depths `pm`, `fm`, `am`, `sm`. E.g. `in_c1_pm` is Carrier 1's phase depth.
//! - `mx_*`: the mixer.
//! - `vc_*`, `pe_*`, `lfo_*`, `flt_*`: voice mode, pitch envelope, LFO and the voice filter.
//!
//! Defaults come from a `Patch`, normally `Patch::default()`.

use std::sync::Arc;

use fm_core::{
    ChainPatch, ChainSelect, ChannelPatch, EnvelopePatch, EqPatch, FilterPatch, FilterSlope,
    FilterType, InputMode, InputPatch, LfoPatch, LfoWaveform, MixerPatch, ModDepths,
    ModulatorPatch, OperatorPatch, Patch, PitchEnvelopePatch, PitchMode, VoiceMode, VoicePatch,
    Waveform, balance_weights, limits,
};
use nih_plug::prelude::*;
use plugin_ui::format::{self, format_hz, round_to};
use plugin_ui::presets::{PresetParams, PresetState};
use plugin_ui::{EditorState, same_variants};

use crate::EDITOR_SIZE;
use crate::build::{float, gain, milliseconds, parse_coarse, percent, skewed, time};

#[derive(Params)]
pub struct FmParams {
    #[persist = "editor-state"]
    pub editor_state: EditorState,
    #[nested(id_prefix = "c1", group = "Chain 1")]
    pub chain1: ChainParams,
    #[nested(id_prefix = "in_c1", group = "Carrier 1 Input")]
    pub carrier1_input: CarrierInputParams,
    #[nested(id_prefix = "in_a1", group = "A1 Input")]
    pub a1_input: AInputParams,
    #[nested(id_prefix = "c2", group = "Chain 2")]
    pub chain2: ChainParams,
    #[nested(id_prefix = "in_c2", group = "Carrier 2 Input")]
    pub carrier2_input: CarrierInputParams,
    #[nested(id_prefix = "in_a2", group = "A2 Input")]
    pub a2_input: AInputParams,
    #[nested(id_prefix = "mx", group = "Mixer")]
    pub mixer: MixerParams,
    #[nested(id_prefix = "vc", group = "Voice")]
    pub voice: VoiceParams,
    #[nested(id_prefix = "pe", group = "Pitch Envelope")]
    pub pitch_envelope: PitchEnvelopeParams,
    #[nested(id_prefix = "lfo", group = "LFO")]
    pub lfo: LfoParams,
    #[nested(id_prefix = "flt", group = "Filter")]
    pub filter: FilterParams,
    /// The preset last loaded or saved, persisted as `preset-name` and `preset-file`.
    #[nested]
    pub preset: PresetState,
}

impl Default for FmParams {
    fn default() -> Self {
        Self::with_defaults(&Patch::default())
    }
}

impl PresetParams for FmParams {
    fn preset_state(&self) -> &PresetState {
        &self.preset
    }
}

impl FmParams {
    /// Parameters whose defaults are `patch`'s values.
    pub fn with_defaults(patch: &Patch) -> Self {
        let [one, two] = &patch.chains;
        Self {
            editor_state: EditorState::new(EDITOR_SIZE),
            chain1: ChainParams::new(1, one),
            carrier1_input: CarrierInputParams::new(1, &one.carrier_input),
            a1_input: AInputParams::new(1, &one.mod_a_input),
            chain2: ChainParams::new(2, two),
            carrier2_input: CarrierInputParams::new(2, &two.carrier_input),
            a2_input: AInputParams::new(2, &two.mod_a_input),
            mixer: MixerParams::new(&patch.mixer),
            voice: VoiceParams::new(patch.voice.mode, patch.voice.glide),
            pitch_envelope: PitchEnvelopeParams::new(&patch.voice.pitch_envelope),
            lfo: LfoParams::new(&patch.voice.lfo),
            filter: FilterParams::new(&patch.filter),
            preset: PresetState::default(),
        }
    }

    pub fn patch(&self) -> Patch {
        Patch {
            chains: [
                self.chain1.patch(&self.carrier1_input, &self.a1_input),
                self.chain2.patch(&self.carrier2_input, &self.a2_input),
            ],
            mixer: self.mixer.patch(),
            filter: self.filter.patch(),
            voice: VoicePatch {
                mode: self.voice.mode.value().into(),
                glide: self.voice.glide.value() / 1000.0,
                pitch_envelope: self.pitch_envelope.patch(),
                lfo: self.lfo.patch(),
            },
        }
    }

    pub fn chain(&self, index: usize) -> &ChainParams {
        if index == 0 {
            &self.chain1
        } else {
            &self.chain2
        }
    }

    pub fn carrier_input(&self, index: usize) -> &CarrierInputParams {
        if index == 0 {
            &self.carrier1_input
        } else {
            &self.carrier2_input
        }
    }

    pub fn a_input(&self, index: usize) -> &AInputParams {
        if index == 0 {
            &self.a1_input
        } else {
            &self.a2_input
        }
    }
}

/// One row of operators: Carrier, A and B.
#[derive(Params)]
pub struct ChainParams {
    #[id = "on"]
    pub enabled: BoolParam,
    #[id = "tr"]
    pub transpose: IntParam,
    #[id = "ft"]
    pub fine_tune: FloatParam,
    #[nested(id_prefix = "car", group = "Carrier")]
    pub carrier: OperatorParams,
    #[nested(id_prefix = "ma", group = "A")]
    pub mod_a: ModulatorParams,
    #[nested(id_prefix = "mb", group = "B")]
    pub mod_b: ModulatorParams,
}

impl ChainParams {
    fn new(number: usize, init: &ChainPatch) -> Self {
        let label = format!("Chain {number}");
        let semitones = limits::TRANSPOSE_SEMITONES;
        Self {
            enabled: BoolParam::new(format!("{label} On"), init.enabled),
            transpose: IntParam::new(
                format!("{label} Transpose"),
                init.transpose_semitones,
                IntRange::Linear {
                    min: -semitones,
                    max: semitones,
                },
            )
            .with_unit(" st"),
            fine_tune: float(
                format!("{label} Fine Tune"),
                init.fine_tune_cents,
                limits::FINE_TUNE_CENTS,
            )
            .with_unit(" ct")
            .with_step_size(0.1)
            .with_value_to_string(formatters::v2s_f32_rounded(1)),
            carrier: OperatorParams::new(&format!("Carrier {number}"), &init.carrier),
            mod_a: ModulatorParams::new(&format!("A{number}"), &init.mod_a),
            mod_b: ModulatorParams::new(&format!("B{number}"), &init.mod_b),
        }
    }

    fn patch(&self, carrier_input: &CarrierInputParams, a_input: &AInputParams) -> ChainPatch {
        ChainPatch {
            enabled: self.enabled.value(),
            transpose_semitones: self.transpose.value(),
            fine_tune_cents: self.fine_tune.value(),
            carrier: self.carrier.patch(),
            carrier_input: carrier_input.patch(),
            mod_a: self.mod_a.patch(),
            mod_a_input: a_input.patch(),
            mod_b: self.mod_b.patch(),
        }
    }
}

/// A or B: an operator with an on/off switch.
#[derive(Params)]
pub struct ModulatorParams {
    #[id = "on"]
    pub enabled: BoolParam,
    #[nested]
    pub operator: OperatorParams,
}

impl ModulatorParams {
    fn new(label: &str, init: &ModulatorPatch) -> Self {
        Self {
            enabled: BoolParam::new(format!("{label} On"), init.enabled),
            operator: OperatorParams::new(label, &init.operator),
        }
    }

    fn patch(&self) -> ModulatorPatch {
        ModulatorPatch {
            enabled: self.enabled.value(),
            operator: self.operator.patch(),
        }
    }
}

/// A1's or A2's input box: B1 and/or B2.
#[derive(Params)]
pub struct AInputParams {
    #[id = "src_b1"]
    pub from_b1: BoolParam,
    #[id = "src_b2"]
    pub from_b2: BoolParam,
    #[id = "mode"]
    pub mode: EnumParam<AInputMode>,
    #[nested]
    pub mix: InputMixParams,
}

impl AInputParams {
    fn new(number: usize, init: &InputPatch) -> Self {
        let label = format!("A{number}");
        Self {
            from_b1: BoolParam::new(format!("{label} from B1"), init.sources[0]),
            from_b2: BoolParam::new(format!("{label} from B2"), init.sources[1]),
            mode: EnumParam::new(format!("{label} Input Mode"), init.mode.into()),
            mix: InputMixParams::new(&label, init),
        }
    }

    pub fn sources(&self) -> [&BoolParam; 2] {
        [&self.from_b1, &self.from_b2]
    }

    fn patch(&self) -> InputPatch {
        let sources = [self.from_b1.value(), self.from_b2.value()];
        self.mix.patch(sources, self.mode.value().into())
    }
}

/// Carrier 1's or Carrier 2's input box: A1 and/or A2.
#[derive(Params)]
pub struct CarrierInputParams {
    #[id = "src_a1"]
    pub from_a1: BoolParam,
    #[id = "src_a2"]
    pub from_a2: BoolParam,
    #[id = "mode"]
    pub mode: EnumParam<CarrierInputMode>,
    #[nested]
    pub mix: InputMixParams,
}

impl CarrierInputParams {
    fn new(number: usize, init: &InputPatch) -> Self {
        let label = format!("Carrier {number}");
        Self {
            from_a1: BoolParam::new(format!("{label} from A1"), init.sources[0]),
            from_a2: BoolParam::new(format!("{label} from A2"), init.sources[1]),
            mode: EnumParam::new(format!("{label} Input Mode"), init.mode.into()),
            mix: InputMixParams::new(&label, init),
        }
    }

    pub fn sources(&self) -> [&BoolParam; 2] {
        [&self.from_a1, &self.from_a2]
    }

    fn patch(&self) -> InputPatch {
        let sources = [self.from_a1.value(), self.from_a2.value()];
        self.mix.patch(sources, self.mode.value().into())
    }
}

/// The part of an input box shared by A's and carriers: balance, stack and depths.
#[derive(Params)]
pub struct InputMixParams {
    #[id = "bal"]
    pub balance: FloatParam,
    #[id = "stk"]
    pub stack: FloatParam,
    #[id = "pm"]
    pub phase_depth: FloatParam,
    #[id = "fm"]
    pub frequency_depth: FloatParam,
    #[id = "am"]
    pub amplitude_depth: FloatParam,
    #[id = "sm"]
    pub shape_depth: FloatParam,
}

impl InputMixParams {
    fn new(label: &str, init: &InputPatch) -> Self {
        let depths = init.depths;
        Self {
            balance: float(format!("{label} Balance"), init.balance, limits::BALANCE)
                .with_value_to_string(Arc::new(format_balance))
                .with_string_to_value(Arc::new(parse_balance)),
            stack: skewed(format!("{label} Stack"), init.stack, limits::STACK, -1.0)
                .with_value_to_string(formatters::v2s_f32_rounded(2)),
            phase_depth: skewed(
                format!("{label} Phase Depth"),
                depths.phase,
                limits::PHASE_DEPTH,
                -1.0,
            )
            .with_value_to_string(formatters::v2s_f32_rounded(2)),
            frequency_depth: skewed(
                format!("{label} Freq Depth"),
                depths.frequency,
                limits::FREQUENCY_DEPTH,
                -2.0,
            )
            .with_value_to_string(formatters::v2s_f32_rounded(3)),
            amplitude_depth: percent(
                format!("{label} Amp Depth"),
                depths.amplitude,
                limits::AMPLITUDE_DEPTH,
            ),
            shape_depth: percent(
                format!("{label} Shape Depth"),
                depths.shape,
                limits::SHAPE_DEPTH,
            ),
        }
    }

    fn patch(&self, sources: [bool; 2], mode: InputMode) -> InputPatch {
        InputPatch {
            sources,
            mode,
            balance: self.balance.value(),
            stack: self.stack.value(),
            depths: ModDepths {
                phase: self.phase_depth.value(),
                frequency: self.frequency_depth.value(),
                amplitude: self.amplitude_depth.value(),
                shape: self.shape_depth.value(),
            },
        }
    }
}

/// The two sources' weights in percent: "100:100" at the centre, "100:40", "0:100".
fn format_balance(balance: f32) -> String {
    let [first, second] = balance_weights(balance).map(|weight| round_to(weight * 100.0, 0));
    format!("{first:.0}:{second:.0}")
}

/// Accepts "100:40" (weights in percent) or a plain balance of -1..1.
fn parse_balance(text: &str) -> Option<f32> {
    let Some((first, second)) = text.split_once(':') else {
        return text.trim().parse().ok();
    };
    let first: f32 = first.trim().parse().ok()?;
    let second: f32 = second.trim().parse().ok()?;
    if first >= 100.0 {
        Some(second.min(100.0) / 100.0 - 1.0)
    } else {
        Some(1.0 - first / 100.0)
    }
}

#[derive(Params)]
pub struct OperatorParams {
    #[id = "wave"]
    pub waveform: EnumParam<WaveformParam>,
    #[id = "shp"]
    pub shape: FloatParam,
    #[id = "mode"]
    pub pitch_mode: EnumParam<PitchModeParam>,
    #[id = "crs"]
    pub coarse: IntParam,
    #[id = "fine"]
    pub fine: FloatParam,
    #[id = "hz"]
    pub fixed_hz: FloatParam,
    #[id = "det"]
    pub detune: FloatParam,
    #[id = "lvl"]
    pub level: FloatParam,
    #[id = "vel"]
    pub velocity: FloatParam,
    #[id = "fb"]
    pub feedback: FloatParam,
    #[id = "atk"]
    pub attack: FloatParam,
    #[id = "dec"]
    pub decay: FloatParam,
    #[id = "sus"]
    pub sustain: FloatParam,
    #[id = "rel"]
    pub release: FloatParam,
    #[id = "kl"]
    pub key_level: FloatParam,
    #[id = "kr"]
    pub key_rate: FloatParam,
}

impl OperatorParams {
    fn new(label: &str, init: &OperatorPatch) -> Self {
        let envelope = init.envelope;
        Self {
            waveform: EnumParam::new(format!("{label} Wave"), init.waveform.into()),
            shape: percent(format!("{label} Shape"), init.shape, limits::SHAPE),
            pitch_mode: EnumParam::new(format!("{label} Pitch Mode"), init.pitch_mode.into()),
            coarse: IntParam::new(
                format!("{label} Coarse"),
                init.coarse as i32,
                IntRange::Linear {
                    min: 0,
                    max: limits::MAX_COARSE as i32,
                },
            )
            .with_value_to_string(Arc::new(|coarse| {
                fm_core::coarse_ratio(coarse as u8).to_string()
            }))
            .with_string_to_value(Arc::new(parse_coarse)),
            fine: float(format!("{label} Fine"), init.fine, limits::FINE)
                .with_step_size(0.001)
                .with_value_to_string(formatters::v2s_f32_rounded(3)),
            fixed_hz: skewed(
                format!("{label} Fixed Freq"),
                init.fixed_hz,
                limits::FIXED_HZ,
                -2.5,
            )
            .with_value_to_string(Arc::new(format_hz))
            .with_string_to_value(formatters::s2v_f32_hz_then_khz()),
            detune: float(
                format!("{label} Detune"),
                init.detune_cents,
                limits::DETUNE_CENTS,
            )
            .with_unit(" ct")
            .with_step_size(0.1)
            .with_value_to_string(formatters::v2s_f32_rounded(1)),
            level: percent(format!("{label} Level"), init.level, limits::LEVEL),
            velocity: percent(
                format!("{label} Velocity"),
                init.velocity_sensitivity,
                limits::VELOCITY_SENSITIVITY,
            ),
            feedback: float(format!("{label} Feedback"), init.feedback, limits::FEEDBACK)
                .with_value_to_string(formatters::v2s_f32_rounded(2)),
            attack: milliseconds(format!("{label} Attack"), envelope.attack),
            decay: milliseconds(format!("{label} Decay"), envelope.decay),
            sustain: percent(
                format!("{label} Sustain"),
                envelope.sustain,
                limits::SUSTAIN,
            ),
            release: milliseconds(format!("{label} Release"), envelope.release),
            key_level: float(
                format!("{label} Key Level"),
                init.key_level,
                limits::KEY_LEVEL,
            )
            .with_value_to_string(Arc::new(format_key_level))
            .with_string_to_value(Arc::new(parse_key_level)),
            key_rate: percent(format!("{label} Key Rate"), init.key_rate, limits::KEY_RATE),
        }
    }

    fn patch(&self) -> OperatorPatch {
        OperatorPatch {
            waveform: self.waveform.value().into(),
            shape: self.shape.value(),
            pitch_mode: self.pitch_mode.value().into(),
            coarse: self.coarse.value().clamp(0, limits::MAX_COARSE as i32) as u8,
            fine: self.fine.value(),
            fixed_hz: self.fixed_hz.value(),
            detune_cents: self.detune.value(),
            level: self.level.value(),
            velocity_sensitivity: self.velocity.value(),
            feedback: self.feedback.value(),
            envelope: EnvelopePatch {
                attack: self.attack.value() / 1000.0,
                decay: self.decay.value() / 1000.0,
                sustain: self.sustain.value(),
                release: self.release.value() / 1000.0,
            },
            key_level: self.key_level.value(),
            key_rate: self.key_rate.value(),
        }
    }
}

/// Note handling for the whole synth, also Tumeric Hybrid's.
#[derive(Params)]
pub struct VoiceParams {
    #[id = "mode"]
    pub mode: EnumParam<VoiceModeParam>,
    #[id = "glide"]
    pub glide: FloatParam,
}

impl VoiceParams {
    /// `glide` in seconds.
    pub fn new(mode: VoiceMode, glide: f32) -> Self {
        Self {
            mode: EnumParam::new("Voice Mode", mode.into()),
            glide: time("Glide", glide, limits::GLIDE_SECONDS, -2.0),
        }
    }
}

#[derive(Params)]
pub struct PitchEnvelopeParams {
    #[id = "amt"]
    pub amount: FloatParam,
    #[id = "atk"]
    pub attack: FloatParam,
    #[id = "dec"]
    pub decay: FloatParam,
    #[id = "ch"]
    pub chains: EnumParam<ChainSelectParam>,
}

impl PitchEnvelopeParams {
    fn new(init: &PitchEnvelopePatch) -> Self {
        Self {
            amount: float(
                "Pitch Env Amount",
                init.amount,
                limits::PITCH_ENVELOPE_SEMITONES,
            )
            .with_unit(" st")
            .with_step_size(0.1)
            .with_value_to_string(formatters::v2s_f32_rounded(1)),
            attack: milliseconds("Pitch Env Attack", init.attack),
            decay: milliseconds("Pitch Env Decay", init.decay),
            chains: EnumParam::new("Pitch Env Chains", init.chains.into()),
        }
    }

    fn patch(&self) -> PitchEnvelopePatch {
        PitchEnvelopePatch {
            amount: self.amount.value(),
            attack: self.attack.value() / 1000.0,
            decay: self.decay.value() / 1000.0,
            chains: self.chains.value().into(),
        }
    }
}

#[derive(Params)]
pub struct LfoParams {
    #[id = "wave"]
    pub waveform: EnumParam<LfoWaveParam>,
    #[id = "rate"]
    pub rate: FloatParam,
    #[id = "sync"]
    pub sync: BoolParam,
    #[id = "div"]
    pub division: EnumParam<SyncDivision>,
    #[id = "retrig"]
    pub retrigger: BoolParam,
    #[id = "dly"]
    pub delay: FloatParam,
    #[id = "fade"]
    pub fade: FloatParam,
    #[id = "pitch"]
    pub pitch: FloatParam,
    #[id = "amp"]
    pub amplitude: FloatParam,
    #[id = "idx"]
    pub index: FloatParam,
    #[id = "ch"]
    pub chains: EnumParam<ChainSelectParam>,
}

impl LfoParams {
    fn new(init: &LfoPatch) -> Self {
        let division = SyncDivision::nearest(init.sync_beats);
        Self {
            waveform: EnumParam::new("LFO Wave", init.waveform.into()),
            rate: skewed("LFO Rate", init.rate_hz, limits::LFO_HZ, -1.5)
                .with_value_to_string(Arc::new(format_hz))
                .with_string_to_value(formatters::s2v_f32_hz_then_khz()),
            sync: BoolParam::new("LFO Sync", init.sync),
            division: EnumParam::new("LFO Division", division),
            retrigger: BoolParam::new("LFO Retrigger", init.retrigger),
            delay: time("LFO Delay", init.delay, limits::LFO_SECONDS, -2.0),
            fade: time("LFO Fade", init.fade, limits::LFO_SECONDS, -2.0),
            pitch: skewed("LFO Pitch", init.pitch_cents, limits::LFO_PITCH_CENTS, -1.5)
                .with_unit(" ct")
                .with_step_size(0.1)
                .with_value_to_string(formatters::v2s_f32_rounded(1)),
            amplitude: percent("LFO Amp", init.amplitude, limits::LFO_AMPLITUDE),
            index: percent("LFO Index", init.index, limits::LFO_INDEX),
            chains: EnumParam::new("LFO Chains", init.chains.into()),
        }
    }

    fn patch(&self) -> LfoPatch {
        LfoPatch {
            waveform: self.waveform.value().into(),
            rate_hz: self.rate.value(),
            sync: self.sync.value(),
            sync_beats: self.division.value().beats(),
            retrigger: self.retrigger.value(),
            delay: self.delay.value() / 1000.0,
            fade: self.fade.value() / 1000.0,
            pitch_cents: self.pitch.value(),
            amplitude: self.amplitude.value(),
            index: self.index.value(),
            chains: self.chains.value().into(),
        }
    }
}

/// The voice filter, after each voice's carriers.
#[derive(Params)]
pub struct FilterParams {
    #[id = "on"]
    pub enabled: BoolParam,
    #[id = "type"]
    pub kind: EnumParam<FilterTypeParam>,
    #[id = "slope"]
    pub slope: EnumParam<FilterSlopeParam>,
    #[id = "cut"]
    pub cutoff: FloatParam,
    #[id = "res"]
    pub resonance: FloatParam,
    #[id = "key"]
    pub key_tracking: FloatParam,
    #[id = "env"]
    pub envelope_amount: FloatParam,
    #[id = "vel"]
    pub velocity: FloatParam,
    #[id = "atk"]
    pub attack: FloatParam,
    #[id = "dec"]
    pub decay: FloatParam,
    #[id = "sus"]
    pub sustain: FloatParam,
    #[id = "rel"]
    pub release: FloatParam,
}

impl FilterParams {
    fn new(init: &FilterPatch) -> Self {
        let envelope = init.envelope;
        Self {
            enabled: BoolParam::new("Filter On", init.enabled),
            kind: EnumParam::new("Filter Type", init.kind.into()),
            slope: EnumParam::new("Filter Slope", init.slope.into()),
            cutoff: skewed(
                "Filter Cutoff",
                init.cutoff_hz,
                limits::FILTER_CUTOFF_HZ,
                -2.0,
            )
            .with_value_to_string(Arc::new(format_hz))
            .with_string_to_value(formatters::s2v_f32_hz_then_khz()),
            resonance: percent("Filter Resonance", init.resonance, limits::FILTER_RESONANCE),
            key_tracking: percent(
                "Filter Key Tracking",
                init.key_tracking,
                limits::FILTER_KEY_TRACKING,
            ),
            envelope_amount: float(
                "Filter Env Amount",
                init.envelope_octaves,
                limits::FILTER_ENVELOPE_OCTAVES,
            )
            .with_unit(" oct")
            .with_step_size(0.01)
            .with_value_to_string(formatters::v2s_f32_rounded(2)),
            velocity: percent("Filter Velocity", init.velocity, limits::FILTER_VELOCITY),
            attack: milliseconds("Filter Attack", envelope.attack),
            decay: milliseconds("Filter Decay", envelope.decay),
            sustain: percent("Filter Sustain", envelope.sustain, limits::SUSTAIN),
            release: milliseconds("Filter Release", envelope.release),
        }
    }

    pub fn patch(&self) -> FilterPatch {
        FilterPatch {
            enabled: self.enabled.value(),
            kind: self.kind.value().into(),
            slope: self.slope.value().into(),
            cutoff_hz: self.cutoff.value(),
            resonance: self.resonance.value(),
            key_tracking: self.key_tracking.value(),
            envelope_octaves: self.envelope_amount.value(),
            velocity: self.velocity.value(),
            envelope: EnvelopePatch {
                attack: self.attack.value() / 1000.0,
                decay: self.decay.value() / 1000.0,
                sustain: self.sustain.value(),
                release: self.release.value() / 1000.0,
            },
        }
    }
}

/// The column right of both chain rows.
#[derive(Params)]
pub struct MixerParams {
    #[nested(id_prefix = "c1", group = "Chain 1")]
    pub chain1: ChannelParams,
    #[nested(id_prefix = "c2", group = "Chain 2")]
    pub chain2: ChannelParams,
    #[id = "gain"]
    pub master_gain: FloatParam,
}

impl MixerParams {
    fn new(init: &MixerPatch) -> Self {
        Self {
            chain1: ChannelParams::new("Chain 1", &init.channels[0]),
            chain2: ChannelParams::new("Chain 2", &init.channels[1]),
            master_gain: gain("Master Gain", init.master_gain, limits::MASTER_GAIN),
        }
    }

    fn patch(&self) -> MixerPatch {
        MixerPatch {
            channels: [self.chain1.patch(), self.chain2.patch()],
            master_gain: self.master_gain.value(),
        }
    }
}

#[derive(Params)]
pub struct ChannelParams {
    #[id = "lvl"]
    pub level: FloatParam,
    #[id = "pan"]
    pub pan: FloatParam,
    #[id = "lo"]
    pub low: FloatParam,
    #[id = "mid"]
    pub mid: FloatParam,
    #[id = "mhz"]
    pub mid_hz: FloatParam,
    #[id = "hi"]
    pub high: FloatParam,
}

impl ChannelParams {
    fn new(label: &str, init: &ChannelPatch) -> Self {
        let eq_gain = |name: &str, value| {
            float(format!("{label} {name}"), value, limits::EQ_GAIN_DB)
                .with_unit(" dB")
                .with_step_size(0.1)
                .with_value_to_string(formatters::v2s_f32_rounded(1))
        };
        Self {
            level: gain(format!("{label} Level"), init.level, limits::CHANNEL_LEVEL),
            pan: float(format!("{label} Pan"), init.pan, limits::PAN)
                .with_value_to_string(format::panning())
                .with_string_to_value(formatters::s2v_f32_panning()),
            low: eq_gain("Low", init.eq.low_db),
            mid: eq_gain("Mid", init.eq.mid_db),
            mid_hz: skewed(
                format!("{label} Mid Freq"),
                init.eq.mid_hz,
                limits::EQ_MID_HZ,
                -1.5,
            )
            .with_value_to_string(format::hz_then_khz(0))
            .with_string_to_value(formatters::s2v_f32_hz_then_khz()),
            high: eq_gain("High", init.eq.high_db),
        }
    }

    pub fn patch(&self) -> ChannelPatch {
        ChannelPatch {
            level: self.level.value(),
            pan: self.pan.value(),
            eq: EqPatch {
                low_db: self.low.value(),
                mid_db: self.mid.value(),
                mid_hz: self.mid_hz.value(),
                high_db: self.high.value(),
            },
        }
    }
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaveformParam {
    #[id = "sine"]
    Sine,
    #[id = "tri"]
    Triangle,
    #[id = "saw"]
    Saw,
    #[id = "square"]
    Square,
    #[id = "noise"]
    Noise,
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum PitchModeParam {
    #[id = "ratio"]
    Ratio,
    #[id = "fixed"]
    Fixed,
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum AInputMode {
    #[id = "par"]
    #[name = "B1+B2"]
    Parallel,
    #[id = "1to2"]
    #[name = "B1▶B2"]
    FirstIntoSecond,
    #[id = "2to1"]
    #[name = "B2▶B1"]
    SecondIntoFirst,
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum CarrierInputMode {
    #[id = "par"]
    #[name = "A1+A2"]
    Parallel,
    #[id = "1to2"]
    #[name = "A1▶A2"]
    FirstIntoSecond,
    #[id = "2to1"]
    #[name = "A2▶A1"]
    SecondIntoFirst,
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoiceModeParam {
    #[id = "poly"]
    Poly,
    #[id = "mono"]
    Mono,
    #[id = "legato"]
    Legato,
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChainSelectParam {
    #[id = "1"]
    #[name = "1"]
    One,
    #[id = "2"]
    #[name = "2"]
    Two,
    #[id = "both"]
    Both,
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum LfoWaveParam {
    #[id = "sine"]
    Sine,
    #[id = "tri"]
    #[name = "Tri"]
    Triangle,
    #[id = "square"]
    #[name = "Sqr"]
    Square,
    #[id = "sh"]
    #[name = "S&H"]
    SampleHold,
}

/// The variants mirror `fm_core::FilterType`.
#[allow(clippy::enum_variant_names)]
#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterTypeParam {
    #[id = "lp"]
    #[name = "LP"]
    LowPass,
    #[id = "hp"]
    #[name = "HP"]
    HighPass,
    #[id = "bp"]
    #[name = "BP"]
    BandPass,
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

/// Tempo-synced LFO cycle lengths, longest first.
#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncDivision {
    #[id = "1"]
    #[name = "1/1"]
    Whole,
    #[id = "2"]
    #[name = "1/2"]
    Half,
    #[id = "4d"]
    #[name = "1/4."]
    DottedQuarter,
    #[id = "4"]
    #[name = "1/4"]
    Quarter,
    #[id = "4t"]
    #[name = "1/4T"]
    QuarterTriplet,
    #[id = "8d"]
    #[name = "1/8."]
    DottedEighth,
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
}

impl SyncDivision {
    const ALL: [Self; 11] = [
        Self::Whole,
        Self::Half,
        Self::DottedQuarter,
        Self::Quarter,
        Self::QuarterTriplet,
        Self::DottedEighth,
        Self::Eighth,
        Self::EighthTriplet,
        Self::Sixteenth,
        Self::SixteenthTriplet,
        Self::ThirtySecond,
    ];

    /// Beats (quarter notes) per LFO cycle.
    pub fn beats(self) -> f32 {
        match self {
            Self::Whole => 4.0,
            Self::Half => 2.0,
            Self::DottedQuarter => 1.5,
            Self::Quarter => 1.0,
            Self::QuarterTriplet => 2.0 / 3.0,
            Self::DottedEighth => 0.75,
            Self::Eighth => 0.5,
            Self::EighthTriplet => 1.0 / 3.0,
            Self::Sixteenth => 0.25,
            Self::SixteenthTriplet => 1.0 / 6.0,
            Self::ThirtySecond => 0.125,
        }
    }

    pub fn nearest(beats: f32) -> Self {
        Self::ALL
            .into_iter()
            .min_by(|a, b| {
                (a.beats() - beats)
                    .abs()
                    .total_cmp(&(b.beats() - beats).abs())
            })
            .unwrap_or(Self::Quarter)
    }
}

same_variants!(
    WaveformParam,
    Waveform,
    [Sine, Triangle, Saw, Square, Noise]
);
same_variants!(PitchModeParam, PitchMode, [Ratio, Fixed]);
same_variants!(
    AInputMode,
    InputMode,
    [Parallel, FirstIntoSecond, SecondIntoFirst]
);
same_variants!(
    CarrierInputMode,
    InputMode,
    [Parallel, FirstIntoSecond, SecondIntoFirst]
);
same_variants!(VoiceModeParam, VoiceMode, [Poly, Mono, Legato]);
same_variants!(ChainSelectParam, ChainSelect, [One, Two, Both]);
same_variants!(
    LfoWaveParam,
    LfoWaveform,
    [Sine, Triangle, Square, SampleHold]
);
same_variants!(FilterTypeParam, FilterType, [LowPass, HighPass, BandPass]);
same_variants!(FilterSlopeParam, FilterSlope, [Db12, Db24]);

/// Key Level as the level change per octave from C4: "+3.0 dB".
fn format_key_level(key_level: f32) -> String {
    let db = round_to(key_level * 6.0, 1);
    format!("{db:+.1} dB")
}

/// Accepts "+3", "+3 dB" and "+3 dB/oct".
fn parse_key_level(text: &str) -> Option<f32> {
    let number = text
        .trim()
        .trim_end_matches("/oct")
        .trim_end_matches("dB")
        .trim();
    number.parse::<f32>().ok().map(|db| db / 6.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use plugin_ui::format::{format_milliseconds, parse_milliseconds};

    fn ids() -> Vec<String> {
        FmParams::default()
            .param_map()
            .into_iter()
            .map(|(id, _, _)| id)
            .collect()
    }

    /// Spelled out independently of the param structs: renaming an id breaks saved songs.
    fn expected_ids() -> Vec<String> {
        let operator = [
            "wave", "shp", "mode", "crs", "fine", "hz", "det", "lvl", "vel", "fb", "atk", "dec",
            "sus", "rel", "kl", "kr",
        ];
        let input = ["mode", "bal", "stk", "pm", "fm", "am", "sm"];
        let mut ids = Vec::new();
        for n in ["1", "2"] {
            for id in ["on", "tr", "ft"] {
                ids.push(format!("c{n}_{id}"));
            }
            ids.extend(operator.iter().map(|id| format!("c{n}_car_{id}")));
            for modulator in ["ma", "mb"] {
                ids.push(format!("c{n}_{modulator}_on"));
                ids.extend(operator.iter().map(|id| format!("c{n}_{modulator}_{id}")));
            }
            for (input_box, sources) in [("c", ["src_a1", "src_a2"]), ("a", ["src_b1", "src_b2"])] {
                ids.extend(sources.iter().map(|id| format!("in_{input_box}{n}_{id}")));
                ids.extend(input.iter().map(|id| format!("in_{input_box}{n}_{id}")));
            }
        }
        for n in ["1", "2"] {
            for id in ["lvl", "pan", "lo", "mid", "mhz", "hi"] {
                ids.push(format!("mx_c{n}_{id}"));
            }
        }
        ids.push("mx_gain".into());
        ids.extend(
            [
                "vc_mode",
                "vc_glide",
                "pe_amt",
                "pe_atk",
                "pe_dec",
                "pe_ch",
                "lfo_wave",
                "lfo_rate",
                "lfo_sync",
                "lfo_div",
                "lfo_retrig",
                "lfo_dly",
                "lfo_fade",
                "lfo_pitch",
                "lfo_amp",
                "lfo_idx",
                "lfo_ch",
                "flt_on",
                "flt_type",
                "flt_slope",
                "flt_cut",
                "flt_res",
                "flt_key",
                "flt_env",
                "flt_vel",
                "flt_atk",
                "flt_dec",
                "flt_sus",
                "flt_rel",
            ]
            .map(String::from),
        );
        ids
    }

    /// Saved songs and the importer address parameters by id, so the ids never change and
    /// their CLAP hashes never collide. clap-validator's `param-conversions` test samples each
    /// range at a few dozen points; this sweeps it densely, so unit or sign switches at rounding
    /// boundaries cannot hide.
    #[test]
    fn parameter_ids_are_stable_and_value_texts_round_trip_through_a_host() {
        let ids = ids();
        assert_eq!(ids, expected_ids());
        let mut hashes: Vec<u32> = ids.iter().map(|id| song::clap_param_id(id)).collect();
        hashes.sort_unstable();
        hashes.dedup();
        assert_eq!(hashes.len(), ids.len(), "two CLAP ids collide");

        assert_eq!(format_balance(0.0), "100:100");
        assert_eq!(format_balance(-1.0), "100:0");
        assert_eq!(format_balance(0.6), "40:100");
        assert_eq!(format_hz(0.05), "0.05 Hz");
        assert_eq!(format_hz(440.0), "440.0 Hz");
        assert_eq!(format_hz(2500.0), "2.50 kHz");
        assert_eq!(format_hz(9.996), "10.0 Hz");
        assert_eq!(format_hz(999.96), "1.00 kHz");
        assert_eq!(format_milliseconds(9.96), "10 ms");
        assert_eq!(format_milliseconds(999.9), "1.00 s");
        // Typed values without a unit, and coarse ratios typed as the ratio they show.
        assert_eq!(parse_milliseconds("250"), Some(250.0));
        assert_eq!(parse_coarse("0.5"), Some(0));
        assert_eq!(parse_coarse("3"), Some(3));
        assert_eq!(parse_coarse("99"), Some(limits::MAX_COARSE as i32));

        let params = FmParams::default();
        for points in [33, 100, 20_001] {
            let failures = plugin_ui::format::text_round_trip_failures(&params, points);
            assert!(failures.is_empty(), "{points} points: {failures:#?}");
        }
    }
}

//! Plugin parameters and their mapping to `hybrid_core::Patch`.
//!
//! Parameter ids are stored in songs and presets: never rename them. The tree:
//! - `c1_*`, `c2_*`, `c3_*`: each chain's switch `on`, pitch (`oct`, `int`, `fine`), `pan` and
//!   filter route `flt`; its oscillator `osc_*` and its modulator `mod_*`. Both have Tumeric
//!   FM's operator ids (`wave`, `shp`, `mode`, `crs`, `fine`, `hz`, `det`, `lvl`, `vel`, `fb`,
//!   `atk`, `dec`, `sus`, `rel`). The oscillator adds unison (`uni`, `spread`, `width`) and its
//!   input box (`src_m1`..`src_m3`, `pm`, `fm`, `am`, `sm`); the modulator adds `on` and `stk`,
//!   the depth of the Mods stacked into it. E.g. `c2_osc_pm` is Osc 2's phase depth.
//! - `stk_*`: which Mods stack into which: `stk_1from2` is Mod 2 into Mod 1.
//! - `f1_*`, `f2_*`, `f3_*`: the filters (`on`, `type`, `slope`, `mode`, `ratio`, `hz`, `key`,
//!   `res`, `drive`, `env`, `vel`, `atk`, `dec`, `sus`, `rel`) and their input boxes
//!   (`src_m1`..`src_m3`, `cut`, `resm`).
//! - `vc_*`, `pe_*`, `lfo_*`, `out_*`: voice mode and glide, pitch envelope, LFO, output gain.
//!
//! Times are milliseconds here and seconds in the patch. Defaults come from a `Patch`, normally
//! `Patch::default()`.

use std::sync::Arc;

use fm_params::build::{float, gain, milliseconds, parse_coarse, percent, skewed, time};
use fm_params::params::{LfoWaveParam, PitchModeParam, SyncDivision, VoiceParams, WaveformParam};
use hybrid_core::limits::{self, CHAINS};
use hybrid_core::{
    ChainPatch, ChainSelect, CutoffMode, EnvelopePatch, FilterPatch, FilterRoute, FilterSlope,
    FilterType, Interval, LfoPatch, ModDepths, ModPatch, OperatorPatch, OscPatch, Patch,
    PitchEnvelopePatch, UnisonPatch, VoicePatch,
};
use nih_plug::prelude::*;
use plugin_ui::format::{self, format_hz, round_to};
use plugin_ui::presets::{Preset, PresetParams, PresetState, Values};
use plugin_ui::{EditorState, same_variants};

use crate::editor;

#[derive(Params)]
pub struct HybridParams {
    #[persist = "editor-state"]
    pub editor_state: EditorState,
    /// The preset last loaded or saved, persisted as `preset-name` and `preset-file`.
    #[nested]
    pub preset: PresetState,
    #[nested(id_prefix = "c1", group = "Chain 1")]
    pub chain1: ChainParams,
    #[nested(id_prefix = "c2", group = "Chain 2")]
    pub chain2: ChainParams,
    #[nested(id_prefix = "c3", group = "Chain 3")]
    pub chain3: ChainParams,
    #[nested(id_prefix = "stk", group = "Stacks")]
    pub stacks: StackParams,
    #[nested(id_prefix = "f1", group = "Filter 1")]
    pub filter1: FilterParams,
    #[nested(id_prefix = "f2", group = "Filter 2")]
    pub filter2: FilterParams,
    #[nested(id_prefix = "f3", group = "Filter 3")]
    pub filter3: FilterParams,
    #[nested(id_prefix = "vc", group = "Voice")]
    pub voice: VoiceParams,
    #[nested(id_prefix = "pe", group = "Pitch Envelope")]
    pub pitch_envelope: PitchEnvelopeParams,
    #[nested(id_prefix = "lfo", group = "LFO")]
    pub lfo: LfoParams,
    #[nested(id_prefix = "out", group = "Output")]
    pub output: OutputParams,
}

impl Default for HybridParams {
    fn default() -> Self {
        Self::with_defaults(&Patch::default())
    }
}

impl PresetParams for HybridParams {
    fn preset_state(&self) -> &PresetState {
        &self.preset
    }
}

impl HybridParams {
    /// Parameters whose defaults are `patch`'s values.
    pub fn with_defaults(patch: &Patch) -> Self {
        let [one, two, three] = &patch.chains;
        let [f1, f2, f3] = &patch.filters;
        Self {
            editor_state: EditorState::new(editor::SIZE),
            preset: PresetState::default(),
            chain1: ChainParams::new(1, one),
            chain2: ChainParams::new(2, two),
            chain3: ChainParams::new(3, three),
            stacks: StackParams::new(patch),
            filter1: FilterParams::new(1, f1),
            filter2: FilterParams::new(2, f2),
            filter3: FilterParams::new(3, f3),
            voice: VoiceParams::new(patch.voice.mode, patch.voice.glide),
            pitch_envelope: PitchEnvelopeParams::new(&patch.voice.pitch_envelope),
            lfo: LfoParams::new(&patch.voice.lfo),
            output: OutputParams::new(patch.master_gain),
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

    pub fn chain(&self, index: usize) -> &ChainParams {
        [&self.chain1, &self.chain2, &self.chain3][index]
    }

    pub fn filter(&self, index: usize) -> &FilterParams {
        [&self.filter1, &self.filter2, &self.filter3][index]
    }

    fn patch_from(&self, values: &Values) -> Patch {
        let chains = std::array::from_fn(|i| {
            self.chain(i).patch(
                values,
                self.stacks.sources(i).map(|source| match source {
                    Some(param) => values.flag(param),
                    None => false,
                }),
            )
        });
        Patch {
            chains,
            filters: std::array::from_fn(|i| self.filter(i).patch_from(values)),
            voice: VoicePatch {
                mode: values.choice(&self.voice.mode).into(),
                glide: values.float(&self.voice.glide) / 1000.0,
                pitch_envelope: self.pitch_envelope.patch(values),
                lfo: self.lfo.patch(values),
            },
            master_gain: values.float(&self.output.gain),
        }
    }
}

/// One chain: its switch, pitch, pan and filter route, Osc and Mod.
#[derive(Params)]
pub struct ChainParams {
    #[id = "on"]
    pub enabled: BoolParam,
    #[id = "oct"]
    pub octave: IntParam,
    #[id = "int"]
    pub interval: EnumParam<IntervalParam>,
    #[id = "fine"]
    pub fine: FloatParam,
    #[id = "pan"]
    pub pan: FloatParam,
    #[id = "flt"]
    pub route: EnumParam<RouteParam>,
    #[nested(id_prefix = "osc", group = "Osc")]
    pub osc: OscParams,
    #[nested(id_prefix = "mod", group = "Mod")]
    pub modulator: ModParams,
}

impl ChainParams {
    fn new(number: usize, init: &ChainPatch) -> Self {
        let label = format!("Chain {number}");
        Self {
            enabled: BoolParam::new(format!("{label} On"), init.enabled),
            octave: IntParam::new(
                format!("{label} Octave"),
                init.octave,
                IntRange::Linear {
                    min: -limits::OCTAVES,
                    max: limits::OCTAVES,
                },
            )
            .with_value_to_string(Arc::new(|octave| format!("{octave:+}")))
            .with_string_to_value(Arc::new(|text| text.trim().parse().ok())),
            interval: EnumParam::new(format!("{label} Interval"), init.interval.into()),
            fine: float(format!("{label} Fine"), init.fine_cents, limits::FINE_CENTS)
                .with_unit(" ct")
                .with_step_size(0.1)
                .with_value_to_string(formatters::v2s_f32_rounded(1)),
            pan: float(format!("{label} Pan"), init.pan, limits::PAN)
                .with_value_to_string(format::panning())
                .with_string_to_value(formatters::s2v_f32_panning()),
            route: EnumParam::new(format!("{label} Filter"), init.route.into()),
            osc: OscParams::new(&format!("Osc {number}"), &init.osc),
            modulator: ModParams::new(&format!("Mod {number}"), &init.modulator),
        }
    }

    fn patch(&self, values: &Values, stack_sources: [bool; CHAINS]) -> ChainPatch {
        ChainPatch {
            enabled: values.flag(&self.enabled),
            octave: values.int(&self.octave),
            interval: values.choice(&self.interval).into(),
            fine_cents: values.float(&self.fine),
            pan: values.float(&self.pan),
            route: values.choice(&self.route).into(),
            osc: self.osc.patch(values),
            modulator: ModPatch {
                enabled: values.flag(&self.modulator.enabled),
                operator: self.modulator.operator.patch(values),
                sources: stack_sources,
                stack: values.float(&self.modulator.stack),
            },
        }
    }
}

/// The heard oscillator: an operator, its unison and its input box.
#[derive(Params)]
pub struct OscParams {
    #[nested]
    pub operator: OperatorParams,
    #[id = "uni"]
    pub unison: IntParam,
    #[id = "spread"]
    pub spread: FloatParam,
    #[id = "width"]
    pub width: FloatParam,
    #[id = "src_m1"]
    pub from_m1: BoolParam,
    #[id = "src_m2"]
    pub from_m2: BoolParam,
    #[id = "src_m3"]
    pub from_m3: BoolParam,
    #[id = "pm"]
    pub phase_depth: FloatParam,
    #[id = "fm"]
    pub frequency_depth: FloatParam,
    #[id = "am"]
    pub amplitude_depth: FloatParam,
    #[id = "sm"]
    pub shape_depth: FloatParam,
}

impl OscParams {
    fn new(label: &str, init: &OscPatch) -> Self {
        let [m1, m2, m3] = init.sources;
        let depths = init.depths;
        Self {
            operator: OperatorParams::new(label, &init.operator),
            unison: IntParam::new(
                format!("{label} Unison"),
                init.unison.voices as i32,
                IntRange::Linear {
                    min: 1,
                    max: limits::MAX_UNISON as i32,
                },
            ),
            spread: float(
                format!("{label} Unison Detune"),
                init.unison.detune_cents,
                limits::UNISON_DETUNE_CENTS,
            )
            .with_unit(" ct")
            .with_step_size(0.1)
            .with_value_to_string(formatters::v2s_f32_rounded(1)),
            width: percent(
                format!("{label} Unison Width"),
                init.unison.width,
                limits::UNISON_WIDTH,
            ),
            from_m1: BoolParam::new(format!("{label} from Mod 1"), m1),
            from_m2: BoolParam::new(format!("{label} from Mod 2"), m2),
            from_m3: BoolParam::new(format!("{label} from Mod 3"), m3),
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

    pub fn sources(&self) -> [&BoolParam; CHAINS] {
        [&self.from_m1, &self.from_m2, &self.from_m3]
    }

    fn patch(&self, values: &Values) -> OscPatch {
        OscPatch {
            operator: self.operator.patch(values),
            unison: UnisonPatch {
                voices: values.int(&self.unison).clamp(1, limits::MAX_UNISON as i32) as u8,
                detune_cents: values.float(&self.spread),
                width: values.float(&self.width),
            },
            sources: self.sources().map(|source| values.flag(source)),
            depths: ModDepths {
                phase: values.float(&self.phase_depth),
                frequency: values.float(&self.frequency_depth),
                amplitude: values.float(&self.amplitude_depth),
                shape: values.float(&self.shape_depth),
            },
        }
    }
}

/// A chain's modulator. Which Mods stack into it is in `StackParams`.
#[derive(Params)]
pub struct ModParams {
    #[id = "on"]
    pub enabled: BoolParam,
    #[nested]
    pub operator: OperatorParams,
    #[id = "stk"]
    pub stack: FloatParam,
}

impl ModParams {
    fn new(label: &str, init: &ModPatch) -> Self {
        Self {
            enabled: BoolParam::new(format!("{label} On"), init.enabled),
            operator: OperatorParams::new(label, &init.operator),
            stack: skewed(format!("{label} Stack"), init.stack, limits::STACK, -1.0)
                .with_value_to_string(formatters::v2s_f32_rounded(2)),
        }
    }
}

/// Which Mods phase-modulate which: six switches, a Mod never taking itself.
#[derive(Params)]
pub struct StackParams {
    #[id = "1from2"]
    pub one_from_two: BoolParam,
    #[id = "1from3"]
    pub one_from_three: BoolParam,
    #[id = "2from1"]
    pub two_from_one: BoolParam,
    #[id = "2from3"]
    pub two_from_three: BoolParam,
    #[id = "3from1"]
    pub three_from_one: BoolParam,
    #[id = "3from2"]
    pub three_from_two: BoolParam,
}

impl StackParams {
    fn new(patch: &Patch) -> Self {
        let source = |to: usize, from: usize| {
            BoolParam::new(
                format!("Mod {} from Mod {}", to + 1, from + 1),
                patch.chains[to].modulator.sources[from],
            )
        };
        Self {
            one_from_two: source(0, 1),
            one_from_three: source(0, 2),
            two_from_one: source(1, 0),
            two_from_three: source(1, 2),
            three_from_one: source(2, 0),
            three_from_two: source(2, 1),
        }
    }

    /// Mod `to`'s switches for each source Mod; `None` for itself.
    pub fn sources(&self, to: usize) -> [Option<&BoolParam>; CHAINS] {
        match to {
            0 => [None, Some(&self.one_from_two), Some(&self.one_from_three)],
            1 => [Some(&self.two_from_one), None, Some(&self.two_from_three)],
            _ => [Some(&self.three_from_one), Some(&self.three_from_two), None],
        }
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
}

impl OperatorParams {
    fn new(label: &str, init: &OperatorPatch) -> Self {
        let envelope = init.envelope;
        Self {
            waveform: EnumParam::new(format!("{label} Wave"), init.waveform.into()),
            shape: percent(format!("{label} Shape"), init.shape, limits::SHAPE),
            pitch_mode: EnumParam::new(format!("{label} Pitch Mode"), init.pitch_mode.into()),
            coarse: IntParam::new(
                format!("{label} Ratio"),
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
        }
    }

    /// The ratio to the note, before detune: coarse plus fine.
    pub fn ratio(&self) -> f32 {
        fm_core::coarse_ratio(self.coarse.value() as u8) + self.fine.value()
    }

    fn patch(&self, values: &Values) -> OperatorPatch {
        OperatorPatch {
            waveform: values.choice(&self.waveform).into(),
            shape: values.float(&self.shape),
            pitch_mode: values.choice(&self.pitch_mode).into(),
            coarse: values.int(&self.coarse).clamp(0, limits::MAX_COARSE as i32) as u8,
            fine: values.float(&self.fine),
            fixed_hz: values.float(&self.fixed_hz),
            detune_cents: values.float(&self.detune),
            level: values.float(&self.level),
            velocity_sensitivity: values.float(&self.velocity),
            feedback: values.float(&self.feedback),
            envelope: EnvelopePatch {
                attack: values.float(&self.attack) / 1000.0,
                decay: values.float(&self.decay) / 1000.0,
                sustain: values.float(&self.sustain),
                release: values.float(&self.release) / 1000.0,
            },
            key_level: 0.0,
            key_rate: 0.0,
        }
    }
}

#[derive(Params)]
pub struct FilterParams {
    #[id = "on"]
    pub enabled: BoolParam,
    #[id = "type"]
    pub kind: EnumParam<FilterTypeParam>,
    #[id = "slope"]
    pub slope: EnumParam<FilterSlopeParam>,
    #[id = "mode"]
    pub cutoff_mode: EnumParam<CutoffModeParam>,
    #[id = "ratio"]
    pub ratio: FloatParam,
    #[id = "hz"]
    pub cutoff_hz: FloatParam,
    #[id = "key"]
    pub key_tracking: FloatParam,
    #[id = "res"]
    pub resonance: FloatParam,
    #[id = "drive"]
    pub drive: FloatParam,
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
    #[id = "src_m1"]
    pub from_m1: BoolParam,
    #[id = "src_m2"]
    pub from_m2: BoolParam,
    #[id = "src_m3"]
    pub from_m3: BoolParam,
    #[id = "cut"]
    pub cutoff_depth: FloatParam,
    #[id = "resm"]
    pub resonance_depth: FloatParam,
}

impl FilterParams {
    fn new(number: usize, init: &FilterPatch) -> Self {
        let label = format!("Filter {number}");
        let envelope = init.envelope;
        let [m1, m2, m3] = init.sources;
        Self {
            enabled: BoolParam::new(format!("{label} On"), init.enabled),
            kind: EnumParam::new(format!("{label} Type"), init.kind.into()),
            slope: EnumParam::new(format!("{label} Slope"), init.slope.into()),
            cutoff_mode: EnumParam::new(format!("{label} Cutoff Mode"), init.cutoff_mode.into()),
            ratio: skewed(
                format!("{label} Cutoff Ratio"),
                init.ratio,
                limits::FILTER_RATIO,
                -2.0,
            )
            .with_value_to_string(Arc::new(format_ratio))
            .with_string_to_value(Arc::new(parse_ratio)),
            cutoff_hz: skewed(
                format!("{label} Cutoff"),
                init.cutoff_hz,
                limits::FILTER_CUTOFF_HZ,
                -2.0,
            )
            .with_value_to_string(Arc::new(format_hz))
            .with_string_to_value(formatters::s2v_f32_hz_then_khz()),
            key_tracking: percent(
                format!("{label} Key Tracking"),
                init.key_tracking,
                limits::FILTER_KEY_TRACKING,
            ),
            resonance: percent(
                format!("{label} Resonance"),
                init.resonance,
                limits::FILTER_RESONANCE,
            ),
            drive: percent(format!("{label} Drive"), init.drive, limits::FILTER_DRIVE),
            envelope_amount: octaves(
                format!("{label} Env Amount"),
                init.envelope_octaves,
                limits::FILTER_ENVELOPE_OCTAVES,
            ),
            velocity: percent(
                format!("{label} Velocity"),
                init.velocity,
                limits::FILTER_VELOCITY,
            ),
            attack: milliseconds(format!("{label} Attack"), envelope.attack),
            decay: milliseconds(format!("{label} Decay"), envelope.decay),
            sustain: percent(
                format!("{label} Sustain"),
                envelope.sustain,
                limits::SUSTAIN,
            ),
            release: milliseconds(format!("{label} Release"), envelope.release),
            from_m1: BoolParam::new(format!("{label} from Mod 1"), m1),
            from_m2: BoolParam::new(format!("{label} from Mod 2"), m2),
            from_m3: BoolParam::new(format!("{label} from Mod 3"), m3),
            cutoff_depth: octaves(
                format!("{label} Cutoff Depth"),
                init.cutoff_depth,
                limits::CUTOFF_DEPTH_OCTAVES,
            ),
            resonance_depth: percent(
                format!("{label} Res Depth"),
                init.resonance_depth,
                limits::RESONANCE_DEPTH,
            ),
        }
    }

    pub fn sources(&self) -> [&BoolParam; CHAINS] {
        [&self.from_m1, &self.from_m2, &self.from_m3]
    }

    pub fn patch(&self) -> FilterPatch {
        self.patch_from(&Values::Current)
    }

    fn patch_from(&self, values: &Values) -> FilterPatch {
        FilterPatch {
            enabled: values.flag(&self.enabled),
            kind: values.choice(&self.kind).into(),
            slope: values.choice(&self.slope).into(),
            cutoff_mode: values.choice(&self.cutoff_mode).into(),
            ratio: values.float(&self.ratio),
            cutoff_hz: values.float(&self.cutoff_hz),
            key_tracking: values.float(&self.key_tracking),
            resonance: values.float(&self.resonance),
            drive: values.float(&self.drive),
            envelope_octaves: values.float(&self.envelope_amount),
            velocity: values.float(&self.velocity),
            envelope: EnvelopePatch {
                attack: values.float(&self.attack) / 1000.0,
                decay: values.float(&self.decay) / 1000.0,
                sustain: values.float(&self.sustain),
                release: values.float(&self.release) / 1000.0,
            },
            sources: self.sources().map(|source| values.flag(source)),
            cutoff_depth: values.float(&self.cutoff_depth),
            resonance_depth: values.float(&self.resonance_depth),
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

    fn patch(&self, values: &Values) -> PitchEnvelopePatch {
        PitchEnvelopePatch {
            amount: values.float(&self.amount),
            attack: values.float(&self.attack) / 1000.0,
            decay: values.float(&self.decay) / 1000.0,
            chains: values.choice(&self.chains).into(),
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
    #[id = "cut"]
    pub cutoff: FloatParam,
    #[id = "ch"]
    pub chains: EnumParam<ChainSelectParam>,
}

impl LfoParams {
    fn new(init: &LfoPatch) -> Self {
        Self {
            waveform: EnumParam::new("LFO Wave", init.waveform.into()),
            rate: skewed("LFO Rate", init.rate_hz, limits::LFO_HZ, -1.5)
                .with_value_to_string(Arc::new(format_hz))
                .with_string_to_value(formatters::s2v_f32_hz_then_khz()),
            sync: BoolParam::new("LFO Sync", init.sync),
            division: EnumParam::new("LFO Division", SyncDivision::nearest(init.sync_beats)),
            retrigger: BoolParam::new("LFO Retrigger", init.retrigger),
            delay: time("LFO Delay", init.delay, limits::LFO_SECONDS, -2.0),
            fade: time("LFO Fade", init.fade, limits::LFO_SECONDS, -2.0),
            pitch: skewed("LFO Pitch", init.pitch_cents, limits::LFO_PITCH_CENTS, -1.5)
                .with_unit(" ct")
                .with_step_size(0.1)
                .with_value_to_string(formatters::v2s_f32_rounded(1)),
            amplitude: percent("LFO Amp", init.amplitude, limits::LFO_AMPLITUDE),
            index: percent("LFO Index", init.index, limits::LFO_INDEX),
            cutoff: octaves(
                "LFO Cutoff",
                init.cutoff_octaves,
                limits::LFO_CUTOFF_OCTAVES,
            ),
            chains: EnumParam::new("LFO Chains", init.chains.into()),
        }
    }

    fn patch(&self, values: &Values) -> LfoPatch {
        LfoPatch {
            waveform: values.choice(&self.waveform).into(),
            rate_hz: values.float(&self.rate),
            sync: values.flag(&self.sync),
            sync_beats: values.choice(&self.division).beats(),
            retrigger: values.flag(&self.retrigger),
            delay: values.float(&self.delay) / 1000.0,
            fade: values.float(&self.fade) / 1000.0,
            pitch_cents: values.float(&self.pitch),
            amplitude: values.float(&self.amplitude),
            index: values.float(&self.index),
            cutoff_octaves: values.float(&self.cutoff),
            chains: values.choice(&self.chains).into(),
        }
    }
}

#[derive(Params)]
pub struct OutputParams {
    #[id = "gain"]
    pub gain: FloatParam,
}

impl OutputParams {
    fn new(master_gain: f32) -> Self {
        Self {
            gain: gain("Master Gain", master_gain, limits::MASTER_GAIN),
        }
    }
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum IntervalParam {
    #[id = "root"]
    #[name = "Root"]
    Root,
    #[id = "min2"]
    #[name = "Minor 2nd"]
    MinorSecond,
    #[id = "maj2"]
    #[name = "Major 2nd"]
    MajorSecond,
    #[id = "min3"]
    #[name = "Minor 3rd"]
    MinorThird,
    #[id = "maj3"]
    #[name = "Major 3rd"]
    MajorThird,
    #[id = "p4"]
    #[name = "4th"]
    Fourth,
    #[id = "tt"]
    #[name = "Tritone"]
    Tritone,
    #[id = "p5"]
    #[name = "5th"]
    Fifth,
    #[id = "min6"]
    #[name = "Minor 6th"]
    MinorSixth,
    #[id = "maj6"]
    #[name = "Major 6th"]
    MajorSixth,
    #[id = "min7"]
    #[name = "Minor 7th"]
    MinorSeventh,
    #[id = "maj7"]
    #[name = "Major 7th"]
    MajorSeventh,
}

/// Where a chain's Osc goes.
#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouteParam {
    #[id = "f1"]
    #[name = "1"]
    Filter1,
    #[id = "f2"]
    #[name = "2"]
    Filter2,
    #[id = "f3"]
    #[name = "3"]
    Filter3,
    #[id = "direct"]
    #[name = "Dry"]
    Direct,
}

/// The variants mirror fx-core's `FilterMode`.
#[allow(clippy::enum_variant_names)]
#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterTypeParam {
    #[id = "lp"]
    #[name = "LP"]
    LowPass,
    #[id = "bp"]
    #[name = "BP"]
    BandPass,
    #[id = "hp"]
    #[name = "HP"]
    HighPass,
    #[id = "notch"]
    #[name = "Notch"]
    Notch,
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
pub enum CutoffModeParam {
    #[id = "ratio"]
    Ratio,
    #[id = "fixed"]
    Fixed,
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChainSelectParam {
    #[id = "1"]
    #[name = "1"]
    One,
    #[id = "2"]
    #[name = "2"]
    Two,
    #[id = "3"]
    #[name = "3"]
    Three,
    #[id = "all"]
    #[name = "All"]
    All,
}

same_variants!(
    IntervalParam,
    Interval,
    [
        Root,
        MinorSecond,
        MajorSecond,
        MinorThird,
        MajorThird,
        Fourth,
        Tritone,
        Fifth,
        MinorSixth,
        MajorSixth,
        MinorSeventh,
        MajorSeventh
    ]
);
same_variants!(RouteParam, FilterRoute, [Filter1, Filter2, Filter3, Direct]);
same_variants!(
    FilterTypeParam,
    FilterType,
    [LowPass, BandPass, HighPass, Notch]
);
same_variants!(FilterSlopeParam, FilterSlope, [Db12, Db24]);
same_variants!(CutoffModeParam, CutoffMode, [Ratio, Fixed]);
same_variants!(ChainSelectParam, ChainSelect, [One, Two, Three, All]);

fn octaves(name: impl Into<String>, default: f32, range: limits::Range) -> FloatParam {
    float(name, default, range)
        .with_unit(" oct")
        .with_step_size(0.01)
        .with_value_to_string(formatters::v2s_f32_rounded(2))
}

/// A cutoff ratio to the note: "0.50×", "3.00×", "12.0×".
fn format_ratio(ratio: f32) -> String {
    let hundredths = round_to(ratio, 2);
    if hundredths < 10.0 {
        format!("{hundredths:.2}×")
    } else {
        format!("{:.1}×", round_to(ratio, 1))
    }
}

/// Accepts "3", "3x" and "3×".
fn parse_ratio(text: &str) -> Option<f32> {
    text.trim().trim_end_matches(['×', 'x']).trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids() -> Vec<String> {
        HybridParams::default()
            .param_map()
            .into_iter()
            .map(|(id, _, _)| id)
            .collect()
    }

    /// Spelled out independently of the param structs: renaming an id breaks saved songs.
    fn expected_ids() -> Vec<String> {
        let operator = [
            "wave", "shp", "mode", "crs", "fine", "hz", "det", "lvl", "vel", "fb", "atk", "dec",
            "sus", "rel",
        ];
        let mut ids = Vec::new();
        for n in 1..=3 {
            for id in ["on", "oct", "int", "fine", "pan", "flt"] {
                ids.push(format!("c{n}_{id}"));
            }
            ids.extend(operator.iter().map(|id| format!("c{n}_osc_{id}")));
            for id in [
                "uni", "spread", "width", "src_m1", "src_m2", "src_m3", "pm", "fm", "am", "sm",
            ] {
                ids.push(format!("c{n}_osc_{id}"));
            }
            ids.push(format!("c{n}_mod_on"));
            ids.extend(operator.iter().map(|id| format!("c{n}_mod_{id}")));
            ids.push(format!("c{n}_mod_stk"));
        }
        for id in ["1from2", "1from3", "2from1", "2from3", "3from1", "3from2"] {
            ids.push(format!("stk_{id}"));
        }
        for n in 1..=3 {
            for id in [
                "on", "type", "slope", "mode", "ratio", "hz", "key", "res", "drive", "env", "vel",
                "atk", "dec", "sus", "rel", "src_m1", "src_m2", "src_m3", "cut", "resm",
            ] {
                ids.push(format!("f{n}_{id}"));
            }
        }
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
                "lfo_cut",
                "lfo_ch",
                "out_gain",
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

        assert_eq!(format_ratio(3.0), "3.00×");
        assert_eq!(format_ratio(12.04), "12.0×");
        assert_eq!(parse_ratio("4x"), Some(4.0));
        let params = HybridParams::default();
        for points in [33, 100, 20_001] {
            let failures = plugin_ui::format::text_round_trip_failures(&params, points);
            assert!(failures.is_empty(), "{points} points: {failures:#?}");
        }
    }
}

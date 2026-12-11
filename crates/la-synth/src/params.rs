//! Plugin parameters and their mapping to `la_core::Patch`.
//!
//! Parameter ids are stored in songs: never rename them. The tree:
//! - `p1_*` .. `p4_*`: each partial's switch `on` and its groups `wg` (wave generator: `src`,
//!   `wave`, `pcm`, `pw`, `pwv`, `pwl`), `pt` (pitch: `crs`, `fine`, `key`, `vib`, `env`, `atk`,
//!   `dec`), `tvf` (`cut`, `res`, `key`, `vel`, `env`, `atk`, `dec`, `sus`, `rel`) and `tva`
//!   (`lvl`, `vel`, `pan`, `atk`, `dec1`, `brk`, `dec2`, `sus`, `rel`, `tkf`). E.g. `p2_tvf_cut`.
//! - `st_12`, `st_34`: the pair structures.
//! - `lfo_*`, `vc_*`, `mst_*`: the common section.
//!
//! Defaults come from a `Patch`, normally `Patch::default()`.

use std::sync::Arc;

use la_core::{
    AdsrPatch, CommonPatch, PartialPatch, Patch, PcmWave, PitchEnvelopePatch, PitchPatch, Source,
    Structure, TvaEnvelopePatch, TvaPatch, TvfPatch, VoiceMode, Wave, WavePatch, limits,
};
use nih_plug::prelude::*;
use plugin_ui::format::{self, format_hz, format_milliseconds, parse_milliseconds, round_to};
use plugin_ui::presets::{PresetParams, PresetState};
use plugin_ui::{EditorState, same_variants};

use crate::editor::SIZE;

#[derive(Params)]
pub struct LaParams {
    #[persist = "editor-state"]
    pub editor_state: EditorState,
    /// The preset last loaded or saved, persisted as `preset-name` and `preset-file`.
    #[nested]
    pub preset: PresetState,
    #[nested(id_prefix = "p1", group = "Partial 1")]
    pub partial1: PartialParams,
    #[nested(id_prefix = "p2", group = "Partial 2")]
    pub partial2: PartialParams,
    #[nested(id_prefix = "p3", group = "Partial 3")]
    pub partial3: PartialParams,
    #[nested(id_prefix = "p4", group = "Partial 4")]
    pub partial4: PartialParams,
    #[nested(id_prefix = "st", group = "Structures")]
    pub structures: StructureParams,
    #[nested(id_prefix = "lfo", group = "LFO")]
    pub lfo: LfoParams,
    #[nested(id_prefix = "vc", group = "Voice")]
    pub voice: VoiceParams,
    #[nested(id_prefix = "mst", group = "Master")]
    pub master: MasterParams,
}

impl Default for LaParams {
    fn default() -> Self {
        Self::with_defaults(&Patch::default())
    }
}

impl LaParams {
    /// Parameters whose defaults are `patch`'s values.
    pub fn with_defaults(patch: &Patch) -> Self {
        let partial = |index: usize| PartialParams::new(index + 1, &patch.partials[index]);
        Self {
            editor_state: EditorState::new(SIZE),
            preset: PresetState::default(),
            partial1: partial(0),
            partial2: partial(1),
            partial3: partial(2),
            partial4: partial(3),
            structures: StructureParams::new(&patch.structures),
            lfo: LfoParams::new(&patch.common),
            voice: VoiceParams::new(&patch.common),
            master: MasterParams::new(&patch.common),
        }
    }

    pub fn partials(&self) -> [&PartialParams; 4] {
        [
            &self.partial1,
            &self.partial2,
            &self.partial3,
            &self.partial4,
        ]
    }

    pub fn patch(&self) -> Patch {
        Patch {
            partials: self.partials().map(PartialParams::patch),
            structures: self.structures.patch(),
            common: CommonPatch {
                lfo_rate_hz: self.lfo.rate.value(),
                lfo_sync: self.lfo.sync.value(),
                lfo_beats: self.lfo.division.value().beats(),
                lfo_delay: self.lfo.delay.value() / 1000.0,
                mode: self.voice.mode.value().into(),
                portamento: self.voice.portamento.value() / 1000.0,
                volume: self.master.volume.value(),
                tune_cents: self.master.tune.value(),
                vintage: self.master.vintage.value(),
            },
        }
    }
}

impl PresetParams for LaParams {
    fn preset_state(&self) -> &PresetState {
        &self.preset
    }
}

#[derive(Params)]
pub struct PartialParams {
    #[id = "on"]
    pub enabled: BoolParam,
    #[nested(id_prefix = "wg", group = "Wave")]
    pub wave: WaveParams,
    #[nested(id_prefix = "pt", group = "Pitch")]
    pub pitch: PitchParams,
    #[nested(id_prefix = "tvf", group = "TVF")]
    pub tvf: TvfParams,
    #[nested(id_prefix = "tva", group = "TVA")]
    pub tva: TvaParams,
}

impl PartialParams {
    fn new(number: usize, init: &PartialPatch) -> Self {
        let label = format!("P{number}");
        Self {
            enabled: BoolParam::new(format!("{label} On"), init.enabled),
            wave: WaveParams::new(&label, &init.wave),
            pitch: PitchParams::new(&label, &init.pitch),
            tvf: TvfParams::new(&label, &init.tvf),
            tva: TvaParams::new(&label, &init.tva),
        }
    }

    pub fn patch(&self) -> PartialPatch {
        PartialPatch {
            enabled: self.enabled.value(),
            wave: self.wave.patch(),
            pitch: self.pitch.patch(),
            tvf: self.tvf.patch(),
            tva: self.tva.patch(),
        }
    }
}

/// The wave generator and its pulse width.
#[derive(Params)]
pub struct WaveParams {
    #[id = "src"]
    pub source: EnumParam<SourceParam>,
    #[id = "wave"]
    pub wave: EnumParam<WaveParam>,
    #[id = "pcm"]
    pub pcm: EnumParam<PcmParam>,
    #[id = "pw"]
    pub pulse_width: FloatParam,
    #[id = "pwv"]
    pub pulse_width_velocity: FloatParam,
    #[id = "pwl"]
    pub pulse_width_lfo: FloatParam,
}

impl WaveParams {
    fn new(label: &str, init: &WavePatch) -> Self {
        Self {
            source: EnumParam::new(format!("{label} Source"), init.source.into()),
            wave: EnumParam::new(format!("{label} Wave"), init.wave.into()),
            pcm: EnumParam::new(format!("{label} PCM"), init.pcm.into()),
            pulse_width: percent(
                format!("{label} Pulse Width"),
                init.pulse_width,
                limits::PULSE_WIDTH,
            ),
            pulse_width_velocity: percent(
                format!("{label} PW Velocity"),
                init.pulse_width_velocity,
                limits::PULSE_WIDTH_VELOCITY,
            ),
            pulse_width_lfo: percent(
                format!("{label} PW LFO"),
                init.pulse_width_lfo,
                limits::PULSE_WIDTH_LFO,
            ),
        }
    }

    fn patch(&self) -> WavePatch {
        WavePatch {
            source: self.source.value().into(),
            wave: self.wave.value().into(),
            pcm: self.pcm.value().into(),
            pulse_width: self.pulse_width.value(),
            pulse_width_velocity: self.pulse_width_velocity.value(),
            pulse_width_lfo: self.pulse_width_lfo.value(),
        }
    }
}

#[derive(Params)]
pub struct PitchParams {
    #[id = "crs"]
    pub coarse: IntParam,
    #[id = "fine"]
    pub fine: FloatParam,
    #[id = "key"]
    pub key_follow: FloatParam,
    #[id = "vib"]
    pub vibrato: FloatParam,
    #[id = "env"]
    pub envelope_depth: FloatParam,
    #[id = "atk"]
    pub envelope_attack: FloatParam,
    #[id = "dec"]
    pub envelope_decay: FloatParam,
}

impl PitchParams {
    fn new(label: &str, init: &PitchPatch) -> Self {
        let semitones = limits::COARSE_SEMITONES;
        Self {
            coarse: IntParam::new(
                format!("{label} Coarse"),
                init.coarse,
                IntRange::Linear {
                    min: -semitones,
                    max: semitones,
                },
            )
            .with_unit(" st"),
            fine: float(format!("{label} Fine"), init.fine_cents, limits::FINE_CENTS)
                .with_unit(" ct")
                .with_step_size(0.1)
                .with_value_to_string(formatters::v2s_f32_rounded(1)),
            key_follow: percent(
                format!("{label} Pitch Key Follow"),
                init.key_follow,
                limits::PITCH_KEY_FOLLOW,
            ),
            vibrato: skewed(
                format!("{label} Vibrato"),
                init.vibrato_cents,
                limits::VIBRATO_CENTS,
                -1.0,
            )
            .with_unit(" ct")
            .with_step_size(0.1)
            .with_value_to_string(formatters::v2s_f32_rounded(1)),
            envelope_depth: float(
                format!("{label} Pitch Env Depth"),
                init.envelope.depth,
                limits::PITCH_ENVELOPE_SEMITONES,
            )
            .with_unit(" st")
            .with_step_size(0.1)
            .with_value_to_string(formatters::v2s_f32_rounded(1)),
            envelope_attack: milliseconds(
                format!("{label} Pitch Env Attack"),
                init.envelope.attack,
            ),
            envelope_decay: milliseconds(format!("{label} Pitch Env Decay"), init.envelope.decay),
        }
    }

    fn patch(&self) -> PitchPatch {
        PitchPatch {
            coarse: self.coarse.value(),
            fine_cents: self.fine.value(),
            key_follow: self.key_follow.value(),
            vibrato_cents: self.vibrato.value(),
            envelope: PitchEnvelopePatch {
                depth: self.envelope_depth.value(),
                attack: self.envelope_attack.value() / 1000.0,
                decay: self.envelope_decay.value() / 1000.0,
            },
        }
    }
}

#[derive(Params)]
pub struct TvfParams {
    #[id = "cut"]
    pub cutoff: FloatParam,
    #[id = "res"]
    pub resonance: FloatParam,
    #[id = "key"]
    pub key_follow: FloatParam,
    #[id = "vel"]
    pub velocity: FloatParam,
    #[id = "env"]
    pub envelope_depth: FloatParam,
    #[id = "atk"]
    pub attack: FloatParam,
    #[id = "dec"]
    pub decay: FloatParam,
    #[id = "sus"]
    pub sustain: FloatParam,
    #[id = "rel"]
    pub release: FloatParam,
}

impl TvfParams {
    fn new(label: &str, init: &TvfPatch) -> Self {
        let envelope = init.envelope;
        Self {
            cutoff: skewed(
                format!("{label} Cutoff"),
                init.cutoff_hz,
                limits::CUTOFF_HZ,
                -2.0,
            )
            .with_value_to_string(Arc::new(format_hz))
            .with_string_to_value(formatters::s2v_f32_hz_then_khz()),
            resonance: percent(
                format!("{label} Resonance"),
                init.resonance,
                limits::RESONANCE,
            ),
            key_follow: percent(
                format!("{label} Filter Key Follow"),
                init.key_follow,
                limits::FILTER_KEY_FOLLOW,
            ),
            velocity: percent(
                format!("{label} Filter Velocity"),
                init.velocity,
                limits::FILTER_VELOCITY,
            ),
            envelope_depth: float(
                format!("{label} Filter Env Depth"),
                init.envelope_octaves,
                limits::FILTER_ENVELOPE_OCTAVES,
            )
            .with_unit(" oct")
            .with_step_size(0.01)
            .with_value_to_string(formatters::v2s_f32_rounded(2)),
            attack: milliseconds(format!("{label} Filter Attack"), envelope.attack),
            decay: milliseconds(format!("{label} Filter Decay"), envelope.decay),
            sustain: percent(
                format!("{label} Filter Sustain"),
                envelope.sustain,
                limits::ENVELOPE_LEVEL,
            ),
            release: milliseconds(format!("{label} Filter Release"), envelope.release),
        }
    }

    fn patch(&self) -> TvfPatch {
        TvfPatch {
            cutoff_hz: self.cutoff.value(),
            resonance: self.resonance.value(),
            key_follow: self.key_follow.value(),
            velocity: self.velocity.value(),
            envelope_octaves: self.envelope_depth.value(),
            envelope: AdsrPatch {
                attack: self.attack.value() / 1000.0,
                decay: self.decay.value() / 1000.0,
                sustain: self.sustain.value(),
                release: self.release.value() / 1000.0,
            },
        }
    }
}

#[derive(Params)]
pub struct TvaParams {
    #[id = "lvl"]
    pub level: FloatParam,
    #[id = "vel"]
    pub velocity: FloatParam,
    #[id = "pan"]
    pub pan: FloatParam,
    #[id = "atk"]
    pub attack: FloatParam,
    #[id = "dec1"]
    pub decay1: FloatParam,
    #[id = "brk"]
    pub break_level: FloatParam,
    #[id = "dec2"]
    pub decay2: FloatParam,
    #[id = "sus"]
    pub sustain: FloatParam,
    #[id = "rel"]
    pub release: FloatParam,
    #[id = "tkf"]
    pub time_key_follow: FloatParam,
}

impl TvaParams {
    fn new(label: &str, init: &TvaPatch) -> Self {
        let envelope = init.envelope;
        Self {
            level: percent(format!("{label} Level"), init.level, limits::LEVEL),
            velocity: percent(
                format!("{label} Velocity"),
                init.velocity,
                limits::VELOCITY_SENSITIVITY,
            ),
            pan: float(format!("{label} Pan"), init.pan, limits::PAN)
                .with_value_to_string(format::panning())
                .with_string_to_value(formatters::s2v_f32_panning()),
            attack: milliseconds(format!("{label} Attack"), envelope.attack),
            decay1: milliseconds(format!("{label} Decay 1"), envelope.decay1),
            break_level: percent(
                format!("{label} Break Level"),
                envelope.break_level,
                limits::ENVELOPE_LEVEL,
            ),
            decay2: milliseconds(format!("{label} Decay 2"), envelope.decay2),
            sustain: percent(
                format!("{label} Sustain"),
                envelope.sustain,
                limits::ENVELOPE_LEVEL,
            ),
            release: milliseconds(format!("{label} Release"), envelope.release),
            time_key_follow: percent(
                format!("{label} Time Key Follow"),
                init.time_key_follow,
                limits::TIME_KEY_FOLLOW,
            ),
        }
    }

    fn patch(&self) -> TvaPatch {
        TvaPatch {
            level: self.level.value(),
            velocity: self.velocity.value(),
            pan: self.pan.value(),
            envelope: TvaEnvelopePatch {
                attack: self.attack.value() / 1000.0,
                decay1: self.decay1.value() / 1000.0,
                break_level: self.break_level.value(),
                decay2: self.decay2.value() / 1000.0,
                sustain: self.sustain.value(),
                release: self.release.value() / 1000.0,
            },
            time_key_follow: self.time_key_follow.value(),
        }
    }
}

#[derive(Params)]
pub struct StructureParams {
    #[id = "12"]
    pub pair1: EnumParam<StructureParam>,
    #[id = "34"]
    pub pair2: EnumParam<StructureParam>,
}

impl StructureParams {
    fn new(init: &[Structure; 2]) -> Self {
        Self {
            pair1: EnumParam::new("Pair 1+2 Structure", init[0].into()),
            pair2: EnumParam::new("Pair 3+4 Structure", init[1].into()),
        }
    }

    pub fn pairs(&self) -> [&EnumParam<StructureParam>; 2] {
        [&self.pair1, &self.pair2]
    }

    fn patch(&self) -> [Structure; 2] {
        self.pairs().map(|pair| pair.value().into())
    }
}

#[derive(Params)]
pub struct LfoParams {
    #[id = "rate"]
    pub rate: FloatParam,
    #[id = "sync"]
    pub sync: BoolParam,
    #[id = "div"]
    pub division: EnumParam<LfoDivision>,
    #[id = "dly"]
    pub delay: FloatParam,
}

impl LfoParams {
    fn new(init: &CommonPatch) -> Self {
        Self {
            rate: skewed("LFO Rate".into(), init.lfo_rate_hz, limits::LFO_HZ, -1.0)
                .with_value_to_string(Arc::new(format_hz))
                .with_string_to_value(formatters::s2v_f32_hz_then_khz()),
            sync: BoolParam::new("LFO Sync", init.lfo_sync),
            division: EnumParam::new("LFO Division", LfoDivision::nearest(init.lfo_beats)),
            delay: time(
                "LFO Delay".into(),
                init.lfo_delay,
                limits::LFO_DELAY_SECONDS,
                -1.5,
            ),
        }
    }
}

#[derive(Params)]
pub struct VoiceParams {
    #[id = "mode"]
    pub mode: EnumParam<VoiceModeParam>,
    #[id = "porta"]
    pub portamento: FloatParam,
}

impl VoiceParams {
    fn new(init: &CommonPatch) -> Self {
        Self {
            mode: EnumParam::new("Voice Mode", init.mode.into()),
            portamento: time(
                "Portamento".into(),
                init.portamento,
                limits::PORTAMENTO_SECONDS,
                -2.0,
            ),
        }
    }
}

#[derive(Params)]
pub struct MasterParams {
    #[id = "vol"]
    pub volume: FloatParam,
    #[id = "tune"]
    pub tune: FloatParam,
    #[id = "vint"]
    pub vintage: FloatParam,
}

impl MasterParams {
    fn new(init: &CommonPatch) -> Self {
        Self {
            volume: FloatParam::new(
                "Master Volume",
                init.volume,
                FloatRange::Skewed {
                    min: limits::VOLUME.min,
                    max: limits::VOLUME.max,
                    factor: FloatRange::gain_skew_factor(
                        -60.0,
                        util::gain_to_db(limits::VOLUME.max),
                    ),
                },
            )
            .with_unit(" dB")
            .with_value_to_string(format::gain_to_db(1))
            .with_string_to_value(formatters::s2v_f32_gain_to_db()),
            tune: float("Master Tune".into(), init.tune_cents, limits::TUNE_CENTS)
                .with_unit(" ct")
                .with_step_size(0.1)
                .with_value_to_string(formatters::v2s_f32_rounded(1)),
            vintage: percent("Vintage".into(), init.vintage, limits::VINTAGE),
        }
    }
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceParam {
    #[id = "synth"]
    Synth,
    #[id = "pcm"]
    #[name = "PCM"]
    Pcm,
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaveParam {
    #[id = "square"]
    Square,
    #[id = "saw"]
    Saw,
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum PcmParam {
    #[id = "breath"]
    Breath,
    #[id = "pluck"]
    Pluck,
    #[id = "hammer"]
    Hammer,
    #[id = "mallet"]
    Mallet,
    #[id = "bow"]
    #[name = "Bow scrape"]
    BowScrape,
    #[id = "brass"]
    #[name = "Brass blat"]
    BrassBlat,
    #[id = "bell"]
    #[name = "Bell strike"]
    BellStrike,
    #[id = "chiff"]
    #[name = "Flute chiff"]
    FluteChiff,
    #[id = "thump"]
    Thump,
    #[id = "noise"]
    #[name = "Noise loop"]
    Noise,
    #[id = "choir"]
    #[name = "Choir loop"]
    Choir,
    #[id = "buzz"]
    #[name = "Buzz loop"]
    Buzz,
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum StructureParam {
    #[id = "mix"]
    Mix,
    #[id = "ring"]
    Ring,
    #[id = "ringdry"]
    #[name = "Ring + dry"]
    RingDry,
}

/// Tempo-synced LFO cycle lengths, longest first; ids from the effects' division list.
#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum LfoDivision {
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

impl LfoDivision {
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
        (0..Self::variants().len())
            .map(Self::from_index)
            .min_by(|a, b| {
                (a.beats() - beats)
                    .abs()
                    .total_cmp(&(b.beats() - beats).abs())
            })
            .unwrap_or(Self::Sixteenth)
    }
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoiceModeParam {
    #[id = "poly"]
    Poly,
    #[id = "legato"]
    Legato,
}

same_variants!(SourceParam, Source, [Synth, Pcm]);
same_variants!(WaveParam, Wave, [Square, Saw]);
same_variants!(
    PcmParam,
    PcmWave,
    [
        Breath, Pluck, Hammer, Mallet, BowScrape, BrassBlat, BellStrike, FluteChiff, Thump, Noise,
        Choir, Buzz
    ]
);
same_variants!(StructureParam, Structure, [Mix, Ring, RingDry]);
same_variants!(VoiceModeParam, VoiceMode, [Poly, Legato]);

/// A time in milliseconds over a range given in seconds.
fn time(name: String, seconds: f32, range: limits::Range, skew: f32) -> FloatParam {
    let range = limits::Range::new(range.min * 1000.0, range.max * 1000.0);
    skewed(name, seconds * 1000.0, range, skew)
        .with_step_size(0.1)
        .with_value_to_string(Arc::new(format_milliseconds))
        .with_string_to_value(Arc::new(parse_milliseconds))
}

/// An envelope time, 0 to 30 s with about 200 ms at the middle of the knob.
fn milliseconds(name: String, seconds: f32) -> FloatParam {
    time(name, seconds, limits::ENVELOPE_SECONDS, -2.85)
}

fn float(name: String, default: f32, range: limits::Range) -> FloatParam {
    FloatParam::new(
        name,
        default,
        FloatRange::Linear {
            min: range.min,
            max: range.max,
        },
    )
}

fn skewed(name: String, default: f32, range: limits::Range, skew: f32) -> FloatParam {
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
fn percent(name: String, default: f32, range: limits::Range) -> FloatParam {
    float(name, default, range)
        .with_unit(" %")
        .with_value_to_string(Arc::new(|value| {
            format!("{:.0}", round_to(value * 100.0, 0))
        }))
        .with_string_to_value(formatters::s2v_f32_percentage())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids() -> Vec<String> {
        LaParams::default()
            .param_map()
            .into_iter()
            .map(|(id, _, _)| id)
            .collect()
    }

    /// Spelled out independently of the param structs: renaming an id breaks saved songs.
    fn expected_ids() -> Vec<String> {
        let groups: [(&str, &[&str]); 4] = [
            ("wg", &["src", "wave", "pcm", "pw", "pwv", "pwl"]),
            ("pt", &["crs", "fine", "key", "vib", "env", "atk", "dec"]),
            (
                "tvf",
                &[
                    "cut", "res", "key", "vel", "env", "atk", "dec", "sus", "rel",
                ],
            ),
            (
                "tva",
                &[
                    "lvl", "vel", "pan", "atk", "dec1", "brk", "dec2", "sus", "rel", "tkf",
                ],
            ),
        ];
        let mut ids = Vec::new();
        for n in 1..=4 {
            ids.push(format!("p{n}_on"));
            for (group, names) in groups {
                ids.extend(names.iter().map(|name| format!("p{n}_{group}_{name}")));
            }
        }
        ids.extend(
            [
                "st_12", "st_34", "lfo_rate", "lfo_sync", "lfo_div", "lfo_dly", "vc_mode",
                "vc_porta", "mst_vol", "mst_tune", "mst_vint",
            ]
            .map(String::from),
        );
        ids
    }

    /// The ids songs and automation store never change and their CLAP hashes never collide,
    /// and every value text round-trips through a host: clap-validator's `param-conversions`
    /// test samples each range at a few dozen points; this sweeps it densely, so unit or sign
    /// switches at rounding boundaries cannot hide.
    #[test]
    fn parameter_ids_are_stable_and_texts_round_trip_through_a_host() {
        let ids = ids();
        assert_eq!(ids, expected_ids());
        let mut hashes: Vec<u32> = ids.iter().map(|id| song::clap_param_id(id)).collect();
        hashes.sort_unstable();
        hashes.dedup();
        assert_eq!(hashes.len(), ids.len(), "two CLAP ids collide");

        assert_eq!(format_hz(0.1), "0.10 Hz");
        assert_eq!(format_hz(2500.0), "2.50 kHz");
        assert_eq!(format_milliseconds(999.9), "1.00 s");
        assert_eq!(parse_milliseconds("250"), Some(250.0));
        let params = LaParams::default();
        for points in [33, 100, 20_001] {
            let failures = plugin_ui::format::text_round_trip_failures(&params, points);
            assert!(failures.is_empty(), "{points} points: {failures:#?}");
        }
    }
}

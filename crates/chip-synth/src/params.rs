//! Plugin parameters and their mapping to `chip_core::Patch`.
//!
//! Parameter ids are stored in songs: never rename them. The tree:
//! - `o1_*`, `o2_*`, `o3_*`: the oscillators, e.g. `o2_pw` is oscillator 2's pulse width.
//! - `flt_*`: the filter, its envelope and LFO, and the chip model.
//! - `frame`, `pws_*`, `vib_*`, `sld_*`, `aw_*`, `drm_*`: the C64 player tricks and their frame
//!   rate (pulse sweep, vibrato, slide, attack wave, drum mode).
//! - `play_*`, `arp_*`: play mode, glide and the arpeggio.
//! - `out_*`: master volume and its 4-bit quantization.
//!
//! Defaults come from a `Patch`, normally `Patch::default()`.

use std::sync::Arc;

use chip_core::envelope::{ATTACK_SECONDS, DECAY_SECONDS};
use chip_core::{
    ArpeggioPatch, AttackWavePatch, Chord, DrumPatch, EnvelopePatch, FilterPatch, FrameRate, Model,
    OscillatorPatch, OutputPatch, Patch, PlayMode, PlayPatch, SlidePatch, SweepMode, SweepPatch,
    TricksPatch, VibratoPatch, Waveform, limits,
};
use nih_plug::prelude::*;
use plugin_ui::format::{format_hz, format_milliseconds, parse_milliseconds, round_to};
use plugin_ui::presets::{Preset, PresetParams, PresetState, Values};
use plugin_ui::{EditorState, same_variants};

use crate::editor::SIZE;

#[derive(Params)]
pub struct ChipParams {
    #[persist = "editor-state"]
    pub editor_state: EditorState,
    /// The preset last loaded or saved, persisted as `preset-name` and `preset-file`.
    #[nested]
    pub preset: PresetState,
    #[nested(id_prefix = "o1", group = "Oscillator 1")]
    pub oscillator1: OscillatorParams,
    #[nested(id_prefix = "o2", group = "Oscillator 2")]
    pub oscillator2: OscillatorParams,
    #[nested(id_prefix = "o3", group = "Oscillator 3")]
    pub oscillator3: OscillatorParams,
    #[nested(id_prefix = "flt", group = "Filter")]
    pub filter: FilterParams,
    #[nested(group = "C64 Tricks")]
    pub tricks: TricksParams,
    #[nested(id_prefix = "play", group = "Play")]
    pub play: PlayParams,
    #[nested(id_prefix = "arp", group = "Arpeggio")]
    pub arpeggio: ArpeggioParams,
    #[nested(id_prefix = "out", group = "Output")]
    pub output: OutputParams,
}

impl Default for ChipParams {
    fn default() -> Self {
        Self::with_defaults(&Patch::default())
    }
}

impl ChipParams {
    /// Parameters whose defaults are `patch`'s values.
    pub fn with_defaults(patch: &Patch) -> Self {
        let [one, two, three] = &patch.oscillators;
        Self {
            editor_state: EditorState::new(SIZE),
            preset: PresetState::default(),
            oscillator1: OscillatorParams::new(1, one),
            oscillator2: OscillatorParams::new(2, two),
            oscillator3: OscillatorParams::new(3, three),
            filter: FilterParams::new(&patch.filter),
            tricks: TricksParams::new(&patch.tricks),
            play: PlayParams::new(&patch.play),
            arpeggio: ArpeggioParams::new(&patch.play.arpeggio),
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
        Patch {
            oscillators: self
                .oscillators()
                .map(|oscillator| oscillator.patch(values)),
            filter: self.filter.patch_from(values),
            tricks: self.tricks.patch(values),
            play: PlayPatch {
                mode: values.choice(&self.play.mode).into(),
                glide: values.float(&self.play.glide) / 1000.0,
                arpeggio: self.arpeggio.patch(values),
            },
            output: OutputPatch {
                volume: values.float(&self.output.volume),
                quantize_volume: values.flag(&self.output.quantize),
                velocity: values.float(&self.output.velocity),
            },
        }
    }

    pub fn oscillators(&self) -> [&OscillatorParams; 3] {
        [&self.oscillator1, &self.oscillator2, &self.oscillator3]
    }
}

impl PresetParams for ChipParams {
    fn preset_state(&self) -> &PresetState {
        &self.preset
    }
}

#[derive(Params)]
pub struct OscillatorParams {
    #[id = "on"]
    pub enabled: BoolParam,
    #[id = "wave"]
    pub waveform: EnumParam<WaveformParam>,
    #[id = "pw"]
    pub pulse_width: FloatParam,
    #[id = "crs"]
    pub coarse: IntParam,
    #[id = "fine"]
    pub fine: FloatParam,
    #[id = "lvl"]
    pub level: FloatParam,
    #[id = "ring"]
    pub ring: BoolParam,
    #[id = "sync"]
    pub sync: BoolParam,
    #[id = "flt"]
    pub filtered: BoolParam,
    #[nested]
    pub envelope: EnvelopeParams,
}

impl OscillatorParams {
    fn new(number: usize, init: &OscillatorPatch) -> Self {
        let label = format!("Osc {number}");
        let source = [3, 1, 2][number - 1];
        Self {
            enabled: BoolParam::new(format!("{label} On"), init.enabled),
            waveform: EnumParam::new(format!("{label} Wave"), init.waveform.into()),
            pulse_width: float(
                format!("{label} Pulse Width"),
                init.pulse_width,
                limits::PULSE_WIDTH,
            )
            .with_unit(" %")
            .with_value_to_string(formatters::v2s_f32_percentage(1))
            .with_string_to_value(formatters::s2v_f32_percentage()),
            coarse: IntParam::new(
                format!("{label} Coarse"),
                init.coarse_semitones,
                IntRange::Linear {
                    min: -limits::COARSE_SEMITONES,
                    max: limits::COARSE_SEMITONES,
                },
            )
            .with_unit(" st"),
            fine: float(format!("{label} Fine"), init.fine_cents, limits::FINE_CENTS)
                .with_unit(" ct")
                .with_step_size(0.1)
                .with_value_to_string(formatters::v2s_f32_rounded(1)),
            level: percent(format!("{label} Level"), init.level),
            ring: BoolParam::new(format!("{label} Ring from {source}"), init.ring),
            sync: BoolParam::new(format!("{label} Sync to {source}"), init.sync),
            filtered: BoolParam::new(format!("{label} Filter"), init.filtered),
            envelope: EnvelopeParams::new(&label, &init.envelope),
        }
    }

    fn patch(&self, values: &Values) -> OscillatorPatch {
        OscillatorPatch {
            enabled: values.flag(&self.enabled),
            waveform: values.choice(&self.waveform).into(),
            pulse_width: values.float(&self.pulse_width),
            coarse_semitones: values.int(&self.coarse),
            fine_cents: values.float(&self.fine),
            level: values.float(&self.level),
            ring: values.flag(&self.ring),
            sync: values.flag(&self.sync),
            filtered: values.flag(&self.filtered),
            envelope: self.envelope.patch_from(values),
        }
    }
}

/// An ADSR on the chip's 4-bit settings.
#[derive(Params)]
pub struct EnvelopeParams {
    #[id = "atk"]
    pub attack: IntParam,
    #[id = "dec"]
    pub decay: IntParam,
    #[id = "sus"]
    pub sustain: IntParam,
    #[id = "rel"]
    pub release: IntParam,
}

impl EnvelopeParams {
    fn new(label: &str, init: &EnvelopePatch) -> Self {
        let rate = |name: &str, value: u8, times: &'static [f32; 16]| {
            nibble(format!("{label} {name}"), value)
                .with_value_to_string(Arc::new(|index| format_seconds(times[index as usize])))
                .with_string_to_value(Arc::new(|text| parse_rate(text, times)))
        };
        Self {
            attack: rate("Attack", init.attack, &ATTACK_SECONDS),
            decay: rate("Decay", init.decay, &DECAY_SECONDS),
            sustain: nibble(format!("{label} Sustain"), init.sustain),
            release: rate("Release", init.release, &DECAY_SECONDS),
        }
    }

    pub fn patch(&self) -> EnvelopePatch {
        self.patch_from(&Values::Current)
    }

    fn patch_from(&self, values: &Values) -> EnvelopePatch {
        EnvelopePatch {
            attack: values.int(&self.attack) as u8,
            decay: values.int(&self.decay) as u8,
            sustain: values.int(&self.sustain) as u8,
            release: values.int(&self.release) as u8,
        }
    }
}

#[derive(Params)]
pub struct FilterParams {
    #[id = "model"]
    pub model: EnumParam<ModelParam>,
    #[id = "cut"]
    pub cutoff: FloatParam,
    #[id = "res"]
    pub resonance: IntParam,
    #[id = "lp"]
    pub low_pass: BoolParam,
    #[id = "bp"]
    pub band_pass: BoolParam,
    #[id = "hp"]
    pub high_pass: BoolParam,
    #[id = "env"]
    pub envelope_amount: FloatParam,
    #[nested(id_prefix = "env")]
    pub envelope: EnvelopeParams,
    #[id = "lfo"]
    pub lfo_depth: FloatParam,
    #[id = "rate"]
    pub lfo_rate: FloatParam,
    #[id = "sync"]
    pub lfo_sync: BoolParam,
    #[id = "div"]
    pub lfo_division: EnumParam<Cycle>,
}

impl FilterParams {
    fn new(init: &FilterPatch) -> Self {
        Self {
            model: EnumParam::new("Chip Model", init.model.into()),
            cutoff: register("Cutoff".into(), init.cutoff, limits::CUTOFF),
            resonance: nibble("Resonance".into(), init.resonance),
            low_pass: BoolParam::new("Low-Pass", init.low_pass),
            band_pass: BoolParam::new("Band-Pass", init.band_pass),
            high_pass: BoolParam::new("High-Pass", init.high_pass),
            envelope_amount: register(
                "Filter Env Amount".into(),
                init.envelope_amount,
                limits::CUTOFF_ENVELOPE,
            )
            .with_value_to_string(Arc::new(format_signed_register)),
            envelope: EnvelopeParams::new("Filter Env", &init.envelope),
            lfo_depth: register(
                "Filter LFO Depth".into(),
                init.lfo_depth,
                limits::CUTOFF_LFO,
            ),
            lfo_rate: hz("Filter LFO Rate".into(), init.lfo_hz, limits::LFO_HZ),
            lfo_sync: BoolParam::new("Filter LFO Sync", init.lfo_sync),
            lfo_division: EnumParam::new("Filter LFO Division", Cycle::nearest(init.lfo_beats)),
        }
    }

    pub fn patch(&self) -> FilterPatch {
        self.patch_from(&Values::Current)
    }

    fn patch_from(&self, values: &Values) -> FilterPatch {
        FilterPatch {
            model: values.choice(&self.model).into(),
            cutoff: values.float(&self.cutoff),
            resonance: values.int(&self.resonance) as u8,
            low_pass: values.flag(&self.low_pass),
            band_pass: values.flag(&self.band_pass),
            high_pass: values.flag(&self.high_pass),
            envelope_amount: values.float(&self.envelope_amount),
            envelope: self.envelope.patch_from(values),
            lfo_depth: values.float(&self.lfo_depth),
            lfo_hz: values.float(&self.lfo_rate),
            lfo_sync: values.flag(&self.lfo_sync),
            lfo_beats: values.choice(&self.lfo_division).beats(),
        }
    }
}

#[derive(Params)]
pub struct TricksParams {
    #[id = "frame"]
    pub frame_rate: EnumParam<FrameRateParam>,
    #[id = "pws_mode"]
    pub sweep_mode: EnumParam<SweepModeParam>,
    #[id = "pws_rate"]
    pub sweep_rate: FloatParam,
    #[id = "pws_sync"]
    pub sweep_sync: BoolParam,
    #[id = "pws_div"]
    pub sweep_division: EnumParam<Cycle>,
    #[id = "pws_depth"]
    pub sweep_depth: FloatParam,
    #[id = "vib_depth"]
    pub vibrato_depth: FloatParam,
    #[id = "vib_rate"]
    pub vibrato_rate: FloatParam,
    #[id = "vib_sync"]
    pub vibrato_sync: BoolParam,
    #[id = "vib_div"]
    pub vibrato_division: EnumParam<Cycle>,
    #[id = "vib_delay"]
    pub vibrato_delay: FloatParam,
    #[id = "sld_amt"]
    pub slide_amount: FloatParam,
    #[id = "sld_time"]
    pub slide_time: FloatParam,
    #[id = "aw_wave"]
    pub attack_waveform: EnumParam<WaveformParam>,
    #[id = "aw_frames"]
    pub attack_frames: IntParam,
    #[id = "drm_on"]
    pub drum: BoolParam,
    #[id = "drm_drop"]
    pub drum_drop: FloatParam,
    #[id = "drm_time"]
    pub drum_time: FloatParam,
    #[id = "drm_noise"]
    pub drum_noise: IntParam,
}

impl TricksParams {
    fn new(init: &TricksPatch) -> Self {
        Self {
            frame_rate: EnumParam::new("Frame Rate", init.frame_rate.into()),
            sweep_mode: EnumParam::new("PW Sweep", init.sweep.mode.into()),
            sweep_rate: hz("PW Sweep Rate".into(), init.sweep.hz, limits::SWEEP_HZ),
            sweep_sync: BoolParam::new("PW Sweep Sync", init.sweep.sync),
            sweep_division: EnumParam::new("PW Sweep Division", Cycle::nearest(init.sweep.beats)),
            sweep_depth: percent("PW Sweep Depth".into(), init.sweep.depth),
            vibrato_depth: float(
                "Vibrato Depth".into(),
                init.vibrato.cents,
                limits::VIBRATO_CENTS,
            )
            .with_unit(" ct")
            .with_step_size(1.0)
            .with_value_to_string(formatters::v2s_f32_rounded(0)),
            vibrato_rate: hz("Vibrato Rate".into(), init.vibrato.hz, limits::VIBRATO_HZ),
            vibrato_sync: BoolParam::new("Vibrato Sync", init.vibrato.sync),
            vibrato_division: EnumParam::new(
                "Vibrato Division",
                Cycle::nearest(init.vibrato.beats),
            ),
            vibrato_delay: time(
                "Vibrato Delay".into(),
                init.vibrato.delay,
                limits::VIBRATO_DELAY_SECONDS,
            ),
            slide_amount: semitones(
                "Slide".into(),
                init.slide.semitones,
                limits::SLIDE_SEMITONES,
            ),
            slide_time: time("Slide Time".into(), init.slide.time, limits::SLIDE_SECONDS),
            attack_waveform: EnumParam::new("Attack Wave", init.attack_wave.waveform.into()),
            attack_frames: frames(
                "Attack Frames".into(),
                init.attack_wave.frames,
                limits::MAX_ATTACK_FRAMES,
            ),
            drum: BoolParam::new("Drum", init.drum.enabled),
            drum_drop: semitones(
                "Drum Drop".into(),
                init.drum.drop_semitones,
                limits::DRUM_DROP_SEMITONES,
            ),
            drum_time: time("Drum Time".into(), init.drum.time, limits::DRUM_SECONDS),
            drum_noise: frames(
                "Drum Noise".into(),
                init.drum.noise_frames,
                limits::MAX_DRUM_NOISE_FRAMES,
            ),
        }
    }

    fn patch(&self, values: &Values) -> TricksPatch {
        TricksPatch {
            frame_rate: values.choice(&self.frame_rate).into(),
            sweep: SweepPatch {
                mode: values.choice(&self.sweep_mode).into(),
                hz: values.float(&self.sweep_rate),
                sync: values.flag(&self.sweep_sync),
                beats: values.choice(&self.sweep_division).beats(),
                depth: values.float(&self.sweep_depth),
            },
            vibrato: VibratoPatch {
                cents: values.float(&self.vibrato_depth),
                hz: values.float(&self.vibrato_rate),
                sync: values.flag(&self.vibrato_sync),
                beats: values.choice(&self.vibrato_division).beats(),
                delay: values.float(&self.vibrato_delay) / 1000.0,
            },
            slide: SlidePatch {
                semitones: values.float(&self.slide_amount),
                time: values.float(&self.slide_time) / 1000.0,
            },
            attack_wave: AttackWavePatch {
                waveform: values.choice(&self.attack_waveform).into(),
                frames: values.int(&self.attack_frames) as u8,
            },
            drum: DrumPatch {
                enabled: values.flag(&self.drum),
                drop_semitones: values.float(&self.drum_drop),
                time: values.float(&self.drum_time) / 1000.0,
                noise_frames: values.int(&self.drum_noise) as u8,
            },
        }
    }
}

#[derive(Params)]
pub struct PlayParams {
    #[id = "mode"]
    pub mode: EnumParam<PlayModeParam>,
    #[id = "glide"]
    pub glide: FloatParam,
}

impl PlayParams {
    fn new(init: &PlayPatch) -> Self {
        Self {
            mode: EnumParam::new("Play Mode", init.mode.into()),
            glide: time("Glide".into(), init.glide, limits::GLIDE_SECONDS),
        }
    }
}

#[derive(Params)]
pub struct ArpeggioParams {
    #[id = "chord"]
    pub chord: EnumParam<ChordParam>,
    #[id = "rate"]
    pub rate: FloatParam,
    #[id = "sync"]
    pub sync: BoolParam,
    #[id = "div"]
    pub division: EnumParam<Division>,
}

impl ArpeggioParams {
    fn new(init: &ArpeggioPatch) -> Self {
        Self {
            chord: EnumParam::new("Arp Chord", init.chord.into()),
            rate: hz("Arp Rate".into(), init.hz, limits::ARPEGGIO_HZ).with_step_size(0.1),
            sync: BoolParam::new("Arp Sync", init.sync),
            division: EnumParam::new("Arp Division", Division::nearest(init.beats)),
        }
    }

    fn patch(&self, values: &Values) -> ArpeggioPatch {
        ArpeggioPatch {
            chord: values.choice(&self.chord).into(),
            hz: values.float(&self.rate),
            sync: values.flag(&self.sync),
            beats: values.choice(&self.division).beats(),
        }
    }
}

#[derive(Params)]
pub struct OutputParams {
    #[id = "vol"]
    pub volume: FloatParam,
    #[id = "quant"]
    pub quantize: BoolParam,
    #[id = "vel"]
    pub velocity: FloatParam,
}

impl OutputParams {
    fn new(init: &OutputPatch) -> Self {
        Self {
            volume: percent("Volume".into(), init.volume),
            quantize: BoolParam::new("4-bit Volume", init.quantize_volume),
            velocity: percent("Velocity".into(), init.velocity),
        }
    }
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaveformParam {
    #[id = "tri"]
    Triangle,
    #[id = "saw"]
    Saw,
    #[id = "pulse"]
    Pulse,
    #[id = "noise"]
    Noise,
    #[id = "tri_saw"]
    #[name = "Tri+Saw"]
    TriangleSaw,
    #[id = "tri_pulse"]
    #[name = "Tri+Pulse"]
    TrianglePulse,
    #[id = "saw_pulse"]
    #[name = "Saw+Pulse"]
    SawPulse,
    #[id = "tri_saw_pulse"]
    #[name = "Tri+Saw+Pulse"]
    TriangleSawPulse,
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelParam {
    #[id = "6581"]
    #[name = "6581"]
    Mos6581,
    #[id = "8580"]
    #[name = "8580"]
    Mos8580,
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameRateParam {
    #[id = "pal"]
    #[name = "50 Hz"]
    Pal,
    #[id = "ntsc"]
    #[name = "60 Hz"]
    Ntsc,
    #[id = "smooth"]
    Smooth,
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum SweepModeParam {
    #[id = "off"]
    Off,
    #[id = "lfo"]
    #[name = "LFO"]
    Lfo,
    #[id = "up"]
    Up,
    #[id = "down"]
    Down,
    #[id = "bounce"]
    Bounce,
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayModeParam {
    #[id = "poly"]
    Poly,
    #[id = "mono"]
    Mono,
    #[id = "arp"]
    #[name = "Arp"]
    Arpeggio,
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChordParam {
    #[id = "held"]
    #[name = "Held keys"]
    Held,
    #[id = "maj"]
    Major,
    #[id = "min"]
    Minor,
    #[id = "maj7"]
    #[name = "Major 7"]
    Major7,
    #[id = "min7"]
    #[name = "Minor 7"]
    Minor7,
    #[id = "sus4"]
    #[name = "Sus 4"]
    Sus4,
    #[id = "dim"]
    #[name = "Diminished"]
    Diminished,
    #[id = "fifth"]
    Fifth,
    #[id = "octave"]
    Octave,
}

/// Tempo-synced arpeggio steps, longest first.
#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Division {
    #[id = "4"]
    #[name = "1/4"]
    Quarter,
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
    #[id = "64"]
    #[name = "1/64"]
    SixtyFourth,
}

impl Division {
    /// Beats (quarter notes) per step.
    pub fn beats(self) -> f32 {
        match self {
            Self::Quarter => 1.0,
            Self::Eighth => 0.5,
            Self::EighthTriplet => 1.0 / 3.0,
            Self::Sixteenth => 0.25,
            Self::SixteenthTriplet => 1.0 / 6.0,
            Self::ThirtySecond => 0.125,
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
            .unwrap_or(Self::Sixteenth)
    }
}

/// Tempo-synced cycle lengths of the filter LFO, the pulse-width sweep and the vibrato, longest
/// first; ids from the effects' division list.
#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cycle {
    #[id = "4bar"]
    #[name = "4 bars"]
    FourBars,
    #[id = "2bar"]
    #[name = "2 bars"]
    TwoBars,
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

impl Cycle {
    /// Beats (quarter notes) per cycle.
    pub fn beats(self) -> f32 {
        match self {
            Self::FourBars => 16.0,
            Self::TwoBars => 8.0,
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
            .unwrap_or(Self::Quarter)
    }
}

same_variants!(
    WaveformParam,
    Waveform,
    [
        Triangle,
        Saw,
        Pulse,
        Noise,
        TriangleSaw,
        TrianglePulse,
        SawPulse,
        TriangleSawPulse
    ]
);
same_variants!(ModelParam, Model, [Mos6581, Mos8580]);
same_variants!(FrameRateParam, FrameRate, [Pal, Ntsc, Smooth]);
same_variants!(SweepModeParam, SweepMode, [Off, Lfo, Up, Down, Bounce]);
same_variants!(PlayModeParam, PlayMode, [Poly, Mono, Arpeggio]);
same_variants!(
    ChordParam,
    Chord,
    [
        Held, Major, Minor, Major7, Minor7, Sus4, Diminished, Fifth, Octave
    ]
);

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

fn percent(name: String, default: f32) -> FloatParam {
    float(name, default, limits::Range::new(0.0, 1.0))
        .with_unit(" %")
        .with_value_to_string(formatters::v2s_f32_percentage(0))
        .with_string_to_value(formatters::s2v_f32_percentage())
}

/// A 4-bit chip setting, 0..=15.
fn nibble(name: String, default: u8) -> IntParam {
    IntParam::new(
        name,
        default as i32,
        IntRange::Linear {
            min: 0,
            max: limits::MAX_NIBBLE as i32,
        },
    )
}

/// A value in units of the 11-bit cutoff register, shown as a whole number.
fn register(name: String, default: f32, range: limits::Range) -> FloatParam {
    float(name, default, range)
        .with_step_size(1.0)
        .with_value_to_string(Arc::new(|value| format!("{:.0}", round_to(value, 0))))
}

fn semitones(name: String, default: f32, range: limits::Range) -> FloatParam {
    float(name, default, range)
        .with_unit(" st")
        .with_step_size(0.1)
        .with_value_to_string(formatters::v2s_f32_rounded(1))
}

fn hz(name: String, default: f32, range: limits::Range) -> FloatParam {
    FloatParam::new(
        name,
        default,
        FloatRange::Skewed {
            min: range.min,
            max: range.max,
            factor: FloatRange::skew_factor(-1.0),
        },
    )
    .with_value_to_string(Arc::new(format_hz))
    .with_string_to_value(formatters::s2v_f32_hz_then_khz())
}

/// A time in milliseconds over a range given in seconds.
fn time(name: String, seconds: f32, range: limits::Range) -> FloatParam {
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

/// A count of frames, 0 meaning off.
fn frames(name: String, default: u8, max: u8) -> IntParam {
    IntParam::new(
        name,
        default as i32,
        IntRange::Linear {
            min: 0,
            max: max as i32,
        },
    )
    .with_value_to_string(Arc::new(|count| match count {
        0 => String::from("Off"),
        1 => String::from("1 frame"),
        count => format!("{count} frames"),
    }))
    .with_string_to_value(Arc::new(|text| {
        let text = text.trim();
        if text.eq_ignore_ascii_case("off") {
            return Some(0);
        }
        text.trim_end_matches("frames")
            .trim_end_matches("frame")
            .trim()
            .parse()
            .ok()
    }))
}

/// "+512", "0", "-512".
fn format_signed_register(value: f32) -> String {
    let rounded = round_to(value, 0);
    if rounded > 0.0 {
        format!("+{rounded:.0}")
    } else {
        format!("{rounded:.0}")
    }
}

/// Short enough to sit under a compact knob: "2 ms", "250 ms", "1.5 s", "24 s".
fn format_seconds(seconds: f32) -> String {
    if seconds < 1.0 {
        format!("{:.0} ms", seconds * 1000.0)
    } else if seconds.fract() == 0.0 {
        format!("{seconds:.0} s")
    } else {
        format!("{seconds:.1} s")
    }
}

/// The rate index whose nominal time is nearest to a typed time ("250 ms", "1.5 s"), or a plain
/// index ("8").
fn parse_rate(text: &str, times: &[f32; 16]) -> Option<i32> {
    let text = text.trim();
    let seconds = if let Some(ms) = text.strip_suffix("ms") {
        ms.trim().parse::<f32>().ok()? / 1000.0
    } else if let Some(seconds) = text.strip_suffix('s') {
        seconds.trim().parse::<f32>().ok()?
    } else {
        let index: i32 = text.parse().ok()?;
        return Some(index.clamp(0, 15));
    };
    let distance = |time: f32| (time.ln() - seconds.max(1e-4).ln()).abs();
    (0..16)
        .min_by(|&a, &b| distance(times[a]).total_cmp(&distance(times[b])))
        .map(|index| index as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids() -> Vec<String> {
        ChipParams::default()
            .param_map()
            .into_iter()
            .map(|(id, _, _)| id)
            .collect()
    }

    /// Spelled out independently of the param structs: renaming an id breaks saved songs.
    fn expected_ids() -> Vec<String> {
        let envelope = ["atk", "dec", "sus", "rel"];
        let oscillator = [
            "on", "wave", "pw", "crs", "fine", "lvl", "ring", "sync", "flt",
        ];
        let mut ids = Vec::new();
        for n in 1..=3 {
            ids.extend(oscillator.iter().map(|id| format!("o{n}_{id}")));
            ids.extend(envelope.iter().map(|id| format!("o{n}_{id}")));
        }
        for id in ["model", "cut", "res", "lp", "bp", "hp", "env"] {
            ids.push(format!("flt_{id}"));
        }
        ids.extend(envelope.iter().map(|id| format!("flt_env_{id}")));
        ids.extend(["flt_lfo", "flt_rate", "flt_sync", "flt_div"].map(String::from));
        ids.extend(
            [
                "frame",
                "pws_mode",
                "pws_rate",
                "pws_sync",
                "pws_div",
                "pws_depth",
                "vib_depth",
                "vib_rate",
                "vib_sync",
                "vib_div",
                "vib_delay",
                "sld_amt",
                "sld_time",
                "aw_wave",
                "aw_frames",
                "drm_on",
                "drm_drop",
                "drm_time",
                "drm_noise",
                "play_mode",
                "play_glide",
                "arp_chord",
                "arp_rate",
                "arp_sync",
                "arp_div",
                "out_vol",
                "out_quant",
                "out_vel",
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

        assert_eq!(format_seconds(ATTACK_SECONDS[0]), "2 ms");
        assert_eq!(format_seconds(DECAY_SECONDS[10]), "1.5 s");
        assert_eq!(format_seconds(DECAY_SECONDS[15]), "24 s");
        assert_eq!(parse_rate("300 ms", &DECAY_SECONDS), Some(8));
        assert_eq!(parse_rate("2", &ATTACK_SECONDS), Some(2));
        assert_eq!(format_signed_register(512.0), "+512");
        assert_eq!(format_signed_register(-0.2), "0");
        assert_eq!(format_hz(50.0), "50.0 Hz");
        assert_eq!(format_hz(9.996), "10.0 Hz");

        let params = ChipParams::default();
        for points in [33, 100, 20_001] {
            let failures = plugin_ui::format::text_round_trip_failures(&params, points);
            assert!(failures.is_empty(), "{points} points: {failures:#?}");
        }
    }
}

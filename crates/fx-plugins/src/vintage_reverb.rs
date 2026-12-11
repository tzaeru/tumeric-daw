//! Tumeric Vintage Reverb: contract params onto `fx_core::vintage_reverb`.

use fx_core::tempo::NoteDivision;
use fx_core::vintage_reverb::{VintageMode, VintageReverb, VintageReverbSettings};
use nih_plug::prelude::*;

use crate::framework::params::{PredelayDivision, centred, frequency, mix, percentage, skewed};
use crate::framework::{
    Effect, EffectPlugin, Library, PresetParams, PresetState, Section, dimmed_if, either,
    either_if, knob, selector, toggle,
};

pub type VintageReverbPlugin = EffectPlugin<VintageReverbEffect>;

pub struct VintageReverbEffect;

#[derive(Params)]
pub struct VintageReverbParams {
    /// The preset last loaded or saved, persisted as `preset-name` and `preset-file`.
    #[nested]
    pub preset: PresetState,
    #[id = "mode"]
    pub mode: EnumParam<Mode>,
    #[id = "time"]
    pub time: FloatParam,
    #[id = "predelay"]
    pub predelay: FloatParam,
    #[id = "predelay_sync"]
    pub predelay_sync: BoolParam,
    #[id = "predelay_div"]
    pub predelay_division: EnumParam<PredelayDivision>,
    #[id = "tap_sync"]
    pub tap_sync: BoolParam,
    #[id = "tap_div"]
    pub tap_division: EnumParam<EchoDivision>,
    #[id = "tone"]
    pub tone: FloatParam,
    #[id = "bits"]
    pub bits: IntParam,
    #[id = "rate"]
    pub rate: FloatParam,
    #[id = "width"]
    pub width: FloatParam,
    #[id = "mix"]
    pub mix: FloatParam,
}

/// The MT-32's four reverb modes.
#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    #[id = "room"]
    #[name = "Room"]
    Room,
    #[id = "hall"]
    #[name = "Hall"]
    Hall,
    #[id = "plate"]
    #[name = "Plate"]
    Plate,
    #[id = "tap"]
    #[name = "Tap Delay"]
    TapDelay,
}

/// Synced Tap Delay echo spacings; ids from the contract's divisions.
#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum EchoDivision {
    #[id = "32"]
    #[name = "1/32"]
    ThirtySecond,
    #[id = "16t"]
    #[name = "1/16T"]
    SixteenthTriplet,
    #[id = "16"]
    #[name = "1/16"]
    Sixteenth,
    #[id = "8t"]
    #[name = "1/8T"]
    EighthTriplet,
    #[id = "8"]
    #[name = "1/8"]
    Eighth,
    #[id = "4t"]
    #[name = "1/4T"]
    QuarterTriplet,
    #[id = "8d"]
    #[name = "1/8."]
    DottedEighth,
    #[id = "4"]
    #[name = "1/4"]
    Quarter,
}

impl From<EchoDivision> for NoteDivision {
    fn from(division: EchoDivision) -> Self {
        match division {
            EchoDivision::ThirtySecond => NoteDivision::ThirtySecond,
            EchoDivision::SixteenthTriplet => NoteDivision::SixteenthTriplet,
            EchoDivision::Sixteenth => NoteDivision::Sixteenth,
            EchoDivision::EighthTriplet => NoteDivision::EighthTriplet,
            EchoDivision::Eighth => NoteDivision::Eighth,
            EchoDivision::QuarterTriplet => NoteDivision::QuarterTriplet,
            EchoDivision::DottedEighth => NoteDivision::DottedEighth,
            EchoDivision::Quarter => NoteDivision::Quarter,
        }
    }
}

impl From<Mode> for VintageMode {
    fn from(mode: Mode) -> Self {
        // Same order as `VintageMode::ALL`; a test in `framework/testing.rs` checks the ids
        // agree.
        VintageMode::ALL[mode.to_index()]
    }
}

impl Default for VintageReverbParams {
    fn default() -> Self {
        Self {
            preset: PresetState::default(),
            mode: EnumParam::new("Mode", Mode::Room),
            time: skewed("Time", 1.5, 0.2, 10.0, " s", 2),
            predelay: centred("Predelay", 0.0, 0.0, 250.0, 25.0, " ms", 0),
            predelay_sync: BoolParam::new("Predelay Sync", false),
            predelay_division: EnumParam::new("Predelay Division", PredelayDivision::None),
            tap_sync: BoolParam::new("Echo Sync", false),
            tap_division: EnumParam::new("Echo Division", EchoDivision::Eighth),
            tone: frequency("Tone", 8_000.0, 1_000.0, 16_000.0),
            bits: IntParam::new("Bits", 12, IntRange::Linear { min: 8, max: 16 })
                .with_unit(" bits"),
            rate: frequency("Rate", 32_000.0, 10_000.0, 40_000.0),
            width: percentage("Width", 1.0),
            mix: mix(0.25),
        }
    }
}

impl PresetParams for VintageReverbParams {
    fn preset_state(&self) -> &PresetState {
        &self.preset
    }
}

impl Effect for VintageReverbEffect {
    const NAME: &'static str = "Tumeric Vintage Reverb";
    const CLAP_ID: &'static str = "tumeric-quest.fx.vintage-reverb";
    const DESCRIPTION: &'static str = "Grainy late-80s digital reverb: Room, Hall, Plate and Tap Delay at a low rate and bit depth";
    const FEATURES: &'static [ClapFeature] = &[
        ClapFeature::AudioEffect,
        ClapFeature::Reverb,
        ClapFeature::Stereo,
    ];
    const EDITOR_SIZE: (u32, u32) = (764, 236);
    const PRESETS: Library = Library {
        plugin: "fx-vintage-reverb",
        env_var: Some("TUMERIC_FX_VINTAGE_REVERB_PRESETS"),
        factory: &[
            include_str!("../presets/vintage-reverb/stone-chapel.ron"),
            include_str!("../presets/vintage-reverb/bouncing-echo.ron"),
        ],
    };

    type Params = VintageReverbParams;
    type Dsp = VintageReverb;

    fn settings(p: &VintageReverbParams) -> VintageReverbSettings {
        VintageReverbSettings {
            mode: p.mode.value().into(),
            time_s: p.time.value(),
            predelay_ms: p.predelay.value(),
            predelay_beats: p
                .predelay_sync
                .value()
                .then(|| p.predelay_division.value().beats()),
            tap_beats: p
                .tap_sync
                .value()
                .then(|| NoteDivision::from(p.tap_division.value()).beats()),
            tone_hz: p.tone.value(),
            bits: p.bits.value().max(0) as u32,
            rate_hz: p.rate.value(),
            width: p.width.value(),
            mix: p.mix.value(),
        }
    }

    fn layout(p: &VintageReverbParams) -> Vec<Section<'_>> {
        let tap_mode = p.mode.value() == Mode::TapDelay;
        vec![
            Section::new(
                "Reverb",
                [
                    selector(&p.mode, "Mode", "The MT-32's four reverbs"),
                    dimmed_if(
                        !tap_mode,
                        toggle(
                            &p.tap_sync,
                            "Sync",
                            "Tap Delay: echoes in note values at the host tempo",
                        ),
                    ),
                    either_if(
                        p.tap_sync.value() && tap_mode,
                        knob(
                            &p.tap_division,
                            "Echoes",
                            "Time between echoes, left and right in turn",
                        ),
                        knob(&p.time, "Time", "Time for the tail to fall 60 dB"),
                    ),
                ],
            ),
            Section::new(
                "Predelay",
                [
                    toggle(
                        &p.predelay_sync,
                        "Sync",
                        "Predelay in note values at the host tempo",
                    ),
                    either(
                        &p.predelay_sync,
                        knob(
                            &p.predelay_division,
                            "Predelay",
                            "Gap before the reverb starts",
                        ),
                        knob(&p.predelay, "Predelay", "Gap before the reverb starts"),
                    ),
                ],
            ),
            Section::new(
                "Era",
                [
                    knob(
                        &p.bits,
                        "Bits",
                        "Word length inside the tank: fewer is grainier",
                    ),
                    knob(
                        &p.rate,
                        "Rate",
                        "Sample rate inside the tank: lower is duller",
                    ),
                    knob(&p.tone, "Tone", "High cut on the reverb"),
                ],
            ),
            Section::new(
                "Output",
                [
                    knob(&p.width, "Width", "0% is a mono tail"),
                    knob(&p.mix, "Mix", "Dry/wet"),
                ],
            ),
        ]
    }
}

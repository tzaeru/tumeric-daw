//! Tumeric Chorus: contract params onto `fx_core::chorus`.

use fx_core::chorus::{Chorus, ChorusSettings, MAX_VOICES};
use fx_core::tempo::NoteDivision;
use nih_plug::prelude::*;

use crate::framework::params::{centred, lfo_rate, mix, percentage, percentage_between, skewed};
use crate::framework::{
    Effect, EffectPlugin, Library, PresetParams, PresetState, Section, either, knob, selector,
    toggle,
};

pub type ChorusPlugin = EffectPlugin<ChorusEffect>;

pub struct ChorusEffect;

#[derive(Params)]
pub struct ChorusParams {
    /// The preset last loaded or saved, persisted as `preset-name` and `preset-file`.
    #[nested]
    pub preset: PresetState,
    #[id = "voices"]
    pub voices: IntParam,
    #[id = "rate"]
    pub rate: FloatParam,
    #[id = "sync"]
    pub sync: BoolParam,
    #[id = "div"]
    pub division: EnumParam<SweepDivision>,
    #[id = "depth"]
    pub depth: FloatParam,
    #[id = "delay"]
    pub delay: FloatParam,
    #[id = "feedback"]
    pub feedback: FloatParam,
    #[id = "spread"]
    pub spread: FloatParam,
    #[id = "mix"]
    pub mix: FloatParam,
}

/// Synced sweep lengths, 8 bars down to a sixteenth: a faster sweep is no chorus. Ids from the
/// contract's divisions.
#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum SweepDivision {
    #[id = "8bar"]
    #[name = "8 bars"]
    EightBars,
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
}

impl From<SweepDivision> for NoteDivision {
    fn from(division: SweepDivision) -> Self {
        // The longest of `NoteDivision::ALL`, in the same order; a test in `framework/testing.rs` checks
        // the ids.
        NoteDivision::ALL[division.to_index()]
    }
}

impl Default for ChorusParams {
    fn default() -> Self {
        Self {
            preset: PresetState::default(),
            voices: IntParam::new(
                "Voices",
                1,
                IntRange::Linear {
                    min: 1,
                    max: MAX_VOICES as i32,
                },
            ),
            rate: skewed("Rate", 0.8, 0.01, 10.0, " Hz", 2),
            sync: BoolParam::new("Sync", false),
            division: EnumParam::new("Division", SweepDivision::Half),
            depth: percentage("Depth", 0.5),
            delay: centred("Delay", 8.0, 1.0, 40.0, 8.0, " ms", 1),
            feedback: percentage_between("Feedback", 0.0, -0.95, 0.95),
            spread: percentage("Spread", 1.0),
            mix: mix(0.5),
        }
    }
}

impl PresetParams for ChorusParams {
    fn preset_state(&self) -> &PresetState {
        &self.preset
    }
}

impl Effect for ChorusEffect {
    const NAME: &'static str = "Tumeric Chorus";
    const CLAP_ID: &'static str = "tumeric-quest.fx.chorus";
    const DESCRIPTION: &'static str =
        "Chorus and ensemble with up to three voices; vibrato at full mix";
    const FEATURES: &'static [ClapFeature] = &[
        ClapFeature::AudioEffect,
        ClapFeature::Chorus,
        ClapFeature::Stereo,
    ];
    const EDITOR_SIZE: (u32, u32) = (453, 236);
    const PRESETS: Library = Library {
        plugin: "fx-chorus",
        env_var: Some("TUMERIC_FX_CHORUS_PRESETS"),
        factory: &[
            include_str!("../presets/chorus/string-ensemble.ron"),
            include_str!("../presets/chorus/soft-doubler.ron"),
        ],
    };

    type Params = ChorusParams;
    type Dsp = Chorus;

    fn settings(p: &ChorusParams) -> ChorusSettings {
        ChorusSettings {
            voices: p.voices.value().max(1) as u32,
            rate: lfo_rate(&p.sync, p.division.value(), &p.rate),
            depth: p.depth.value(),
            delay_ms: p.delay.value(),
            feedback: p.feedback.value(),
            spread: p.spread.value(),
            mix: p.mix.value(),
        }
    }

    fn layout(p: &ChorusParams) -> Vec<Section<'_>> {
        vec![
            Section::new(
                "Chorus",
                [
                    selector(&p.voices, "Voices", "Three give a thick ensemble"),
                    toggle(
                        &p.sync,
                        "Sync",
                        "Lock the sweep to the beat at the host tempo",
                    ),
                    either(
                        &p.sync,
                        knob(&p.division, "Rate", "One sweep per division"),
                        knob(&p.rate, "Rate", "Sweep speed"),
                    ),
                    knob(&p.depth, "Depth", "How far the delay sweeps"),
                    knob(&p.delay, "Delay", "Base delay; short with feedback flanges"),
                    knob(&p.feedback, "Feedback", ""),
                    knob(
                        &p.spread,
                        "Spread",
                        "Right channel's sweep offset; full is opposite",
                    ),
                ],
            ),
            Section::new(
                "Output",
                [knob(&p.mix, "Mix", "Dry/wet; full wet is vibrato")],
            ),
        ]
    }
}

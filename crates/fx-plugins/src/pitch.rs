//! Tumeric Pitch: contract params onto `fx_core::pitch`.

use fx_core::pitch::{CENTS, DELAY_MS, FEEDBACK, GRAIN_MS, Pitch, PitchSettings, SEMITONES};
use nih_plug::prelude::*;

use crate::framework::params::{
    Grid, GridCell, centred, grid, mix, percentage, percentage_between, semitones, signed, skewed,
    steps,
};
use crate::framework::{
    Effect, EffectPlugin, Library, PresetParams, PresetState, Section, dimmed_if, either, knob,
    selector, toggle,
};

pub type PitchPlugin = EffectPlugin<PitchEffect>;

pub struct PitchEffect;

#[derive(Params)]
pub struct PitchParams {
    /// The preset last loaded or saved, persisted as `preset-name` and `preset-file`.
    #[nested]
    pub preset: PresetState,
    #[id = "semitones"]
    pub semitones: FloatParam,
    #[id = "fine"]
    pub fine: FloatParam,
    #[id = "grain"]
    pub grain: FloatParam,
    #[id = "spray"]
    pub spray: FloatParam,
    #[id = "sync"]
    pub sync: BoolParam,
    #[id = "grid"]
    pub grid: EnumParam<Grid>,
    #[id = "steps"]
    pub steps: IntParam,
    #[id = "ms"]
    pub ms: FloatParam,
    #[id = "feedback"]
    pub feedback: FloatParam,
    #[id = "mix"]
    pub mix: FloatParam,
}

impl Default for PitchParams {
    fn default() -> Self {
        let cell = GridCell::default();
        Self {
            preset: PresetState::default(),
            semitones: semitones("Semitones", 0.0, *SEMITONES.start(), *SEMITONES.end()),
            fine: signed("Fine", 0.0, *CENTS.start(), *CENTS.end(), " ct"),
            grain: skewed("Grain", 60.0, *GRAIN_MS.start(), *GRAIN_MS.end(), " ms", 0),
            spray: percentage("Spray", 0.0),
            sync: BoolParam::new("Sync", false),
            grid: grid("Grid", &cell),
            steps: steps("Steps", 2, 32, &cell),
            ms: centred(
                "Time",
                0.0,
                *DELAY_MS.start(),
                *DELAY_MS.end(),
                250.0,
                " ms",
                0,
            ),
            feedback: percentage_between("Feedback", 0.0, *FEEDBACK.start(), *FEEDBACK.end()),
            mix: mix(0.5),
        }
    }
}

impl PresetParams for PitchParams {
    fn preset_state(&self) -> &PresetState {
        &self.preset
    }
}

impl Effect for PitchEffect {
    const NAME: &'static str = "Tumeric Pitch";
    const CLAP_ID: &'static str = "tumeric-quest.fx.pitch";
    const DESCRIPTION: &'static str =
        "Granular pitch shifter with a delay and feedback: harmonies, thickening, climbing echoes";
    const FEATURES: &'static [ClapFeature] = &[
        ClapFeature::AudioEffect,
        ClapFeature::PitchShifter,
        ClapFeature::Delay,
        ClapFeature::Stereo,
    ];
    const EDITOR_SIZE: (u32, u32) = (673, 236);
    const PRESETS: Library = Library {
        plugin: "fx-pitch",
        env_var: Some("TUMERIC_FX_PITCH_PRESETS"),
        factory: &[
            include_str!("../presets/pitch/octave-down.ron"),
            include_str!("../presets/pitch/fairy-shimmer.ron"),
        ],
    };

    type Params = PitchParams;
    type Dsp = Pitch;

    fn settings(p: &PitchParams) -> PitchSettings {
        PitchSettings {
            semitones: p.semitones.value(),
            cents: p.fine.value(),
            grain_ms: p.grain.value(),
            spray: p.spray.value(),
            sync: p.sync.value(),
            steps: p.steps.value().max(1) as u32,
            step: p.grid.value().into(),
            ms: p.ms.value(),
            feedback: p.feedback.value(),
            mix: p.mix.value(),
        }
    }

    fn layout(p: &PitchParams) -> Vec<Section<'_>> {
        vec![
            Section::new(
                "Shift",
                [
                    knob(&p.semitones, "Semitones", "The interval, up or down"),
                    knob(&p.fine, "Fine", "Cents on top: a few detune and thicken"),
                ],
            ),
            Section::new(
                "Grains",
                [
                    knob(
                        &p.grain,
                        "Grain",
                        "Grain length: longer is smoother, shorter is tighter",
                    ),
                    knob(
                        &p.spray,
                        "Spray",
                        "Random grain timing, from clean to grainy",
                    ),
                ],
            ),
            Section::new(
                "Delay",
                [
                    toggle(&p.sync, "Sync", "Delay in note steps at the host tempo"),
                    dimmed_if(
                        !p.sync.value(),
                        selector(&p.grid, "Steps of", "The note value one step lasts"),
                    ),
                    either(
                        &p.sync,
                        knob(&p.steps, "Time", "Steps of the grid before the shift"),
                        knob(&p.ms, "Time", "Delay before the shift; 0 is none"),
                    ),
                    knob(
                        &p.feedback,
                        "Feedback",
                        "The shifted sound comes back and shifts again",
                    ),
                ],
            ),
            Section::new("Output", [knob(&p.mix, "Mix", "Dry/wet")]),
        ]
    }
}

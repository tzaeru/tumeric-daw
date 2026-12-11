//! Tumeric Delay: contract params onto `fx_core::delay`.

use fx_core::delay::{Delay, DelaySettings, HIGHCUT_HZ, LOWCUT_HZ};
use nih_plug::prelude::*;

use crate::framework::params::{
    Grid, GridCell, centred, grid, highcut, lowcut, mix, percentage, percentage_between, steps,
};
use crate::framework::{
    Effect, EffectPlugin, Library, PresetParams, PresetState, Section, dimmed_if, either, knob,
    selector, toggle,
};

pub type DelayPlugin = EffectPlugin<DelayEffect>;

pub struct DelayEffect;

#[derive(Params)]
pub struct DelayParams {
    /// The preset last loaded or saved, persisted as `preset-name` and `preset-file`.
    #[nested]
    pub preset: PresetState,
    #[id = "sync"]
    pub sync: BoolParam,
    #[id = "grid"]
    pub grid: EnumParam<Grid>,
    #[id = "steps_l"]
    pub steps_l: IntParam,
    #[id = "steps_r"]
    pub steps_r: IntParam,
    #[id = "ms_l"]
    pub ms_l: FloatParam,
    #[id = "ms_r"]
    pub ms_r: FloatParam,
    #[id = "feedback"]
    pub feedback: FloatParam,
    #[id = "pingpong"]
    pub pingpong: BoolParam,
    #[id = "lowcut"]
    pub lowcut: FloatParam,
    #[id = "highcut"]
    pub highcut: FloatParam,
    #[id = "wobble"]
    pub wobble: FloatParam,
    #[id = "mix"]
    pub mix: FloatParam,
}

impl Default for DelayParams {
    fn default() -> Self {
        let cell = GridCell::default();
        Self {
            preset: PresetState::default(),
            sync: BoolParam::new("Sync", true),
            grid: grid("Grid", &cell),
            steps_l: steps("Steps L", 3, 32, &cell),
            steps_r: steps("Steps R", 3, 32, &cell),
            ms_l: centred("Time L", 250.0, 1.0, 2000.0, 250.0, " ms", 0),
            ms_r: centred("Time R", 250.0, 1.0, 2000.0, 250.0, " ms", 0),
            feedback: percentage_between("Feedback", 0.4, 0.0, 0.99),
            pingpong: BoolParam::new("Ping-Pong", false),
            lowcut: lowcut("Low Cut", 20.0, LOWCUT_HZ),
            highcut: highcut("High Cut", 20_000.0, HIGHCUT_HZ),
            wobble: percentage("Wobble", 0.0),
            mix: mix(0.3),
        }
    }
}

impl PresetParams for DelayParams {
    fn preset_state(&self) -> &PresetState {
        &self.preset
    }
}

impl Effect for DelayEffect {
    const NAME: &'static str = "Tumeric Delay";
    const CLAP_ID: &'static str = "tumeric-quest.fx.delay";
    const DESCRIPTION: &'static str =
        "Stereo echo in ms or note steps, with ping-pong, feedback filters and tape wobble";
    const FEATURES: &'static [ClapFeature] = &[
        ClapFeature::AudioEffect,
        ClapFeature::Delay,
        ClapFeature::Stereo,
    ];
    const EDITOR_SIZE: (u32, u32) = (655, 236);
    const PRESETS: Library = Library {
        plugin: "fx-delay",
        env_var: Some("TUMERIC_FX_DELAY_PRESETS"),
        factory: &[
            include_str!("../presets/delay/dotted-eighth.ron"),
            include_str!("../presets/delay/valley-echo.ron"),
        ],
    };

    type Params = DelayParams;
    type Dsp = Delay;

    fn settings(p: &DelayParams) -> DelaySettings {
        DelaySettings {
            sync: p.sync.value(),
            steps: [p.steps_l.value(), p.steps_r.value()].map(|steps| steps.max(1) as u32),
            step: p.grid.value().into(),
            ms: [p.ms_l.value(), p.ms_r.value()],
            feedback: p.feedback.value(),
            pingpong: p.pingpong.value(),
            lowcut_hz: p.lowcut.value(),
            highcut_hz: p.highcut.value(),
            wobble: p.wobble.value(),
            mix: p.mix.value(),
        }
    }

    fn layout(p: &DelayParams) -> Vec<Section<'_>> {
        vec![
            Section::new(
                "Time",
                [
                    toggle(&p.sync, "Sync", "Times in note steps at the host tempo"),
                    dimmed_if(
                        !p.sync.value(),
                        selector(&p.grid, "Steps of", "The note value one step lasts"),
                    ),
                    either(
                        &p.sync,
                        knob(&p.steps_l, "Left", "Steps of the grid"),
                        knob(&p.ms_l, "Left", ""),
                    ),
                    either(
                        &p.sync,
                        knob(&p.steps_r, "Right", "Steps of the grid"),
                        knob(&p.ms_r, "Right", ""),
                    ),
                ],
            ),
            Section::new(
                "Echoes",
                [
                    toggle(
                        &p.pingpong,
                        "Ping-pong",
                        "Echoes bounce between left and right",
                    ),
                    knob(&p.feedback, "Feedback", "How much of each echo comes back"),
                    knob(&p.lowcut, "Low cut", "Thins every echo; off at 20 Hz"),
                    knob(&p.highcut, "High cut", "Darkens every echo; off at 20 kHz"),
                    knob(
                        &p.wobble,
                        "Wobble",
                        "Slow random drift of the time, like tape",
                    ),
                ],
            ),
            Section::new("Output", [knob(&p.mix, "Mix", "Dry/wet")]),
        ]
    }
}

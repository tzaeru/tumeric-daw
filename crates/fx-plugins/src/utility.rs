//! Tumeric Utility: contract params onto `fx_core::utility`.

use fx_core::utility::{Utility, UtilitySettings};
use nih_plug::prelude::*;
use plugin_ui::format;

use crate::framework::params::{decibels, percentage_between};
use crate::framework::{Effect, EffectPlugin, Library, PresetParams, PresetState, Section, knob};

pub type UtilityPlugin = EffectPlugin<UtilityEffect>;

pub struct UtilityEffect;

#[derive(Params)]
pub struct UtilityParams {
    /// The preset last loaded or saved, persisted as `preset-name` and `preset-file`.
    #[nested]
    pub preset: PresetState,
    #[id = "gain"]
    pub gain: FloatParam,
    #[id = "pan"]
    pub pan: FloatParam,
    #[id = "width"]
    pub width: FloatParam,
}

impl Default for UtilityParams {
    fn default() -> Self {
        Self {
            preset: PresetState::default(),
            gain: decibels("Gain", 0.0, -60.0, 24.0),
            pan: FloatParam::new(
                "Pan",
                0.0,
                FloatRange::Linear {
                    min: -1.0,
                    max: 1.0,
                },
            )
            .with_value_to_string(format::panning())
            .with_string_to_value(formatters::s2v_f32_panning()),
            width: percentage_between("Width", 1.0, 0.0, 2.0),
        }
    }
}

impl PresetParams for UtilityParams {
    fn preset_state(&self) -> &PresetState {
        &self.preset
    }
}

impl Effect for UtilityEffect {
    const NAME: &'static str = "Tumeric Utility";
    const CLAP_ID: &'static str = "tumeric-quest.fx.utility";
    const DESCRIPTION: &'static str = "Gain, balance and stereo width";
    const FEATURES: &'static [ClapFeature] = &[
        ClapFeature::AudioEffect,
        ClapFeature::Utility,
        ClapFeature::Stereo,
    ];
    const EDITOR_SIZE: (u32, u32) = (373, 191);
    const PRESETS: Library = Library {
        plugin: "fx-utility",
        env_var: Some("TUMERIC_FX_UTILITY_PRESETS"),
        factory: &[
            include_str!("../presets/utility/mono.ron"),
            include_str!("../presets/utility/wide-pad.ron"),
        ],
    };

    type Params = UtilityParams;
    type Dsp = Utility;

    fn settings(p: &UtilityParams) -> UtilitySettings {
        UtilitySettings {
            gain_db: p.gain.value(),
            pan: p.pan.value(),
            width: p.width.value(),
        }
    }

    fn layout(p: &UtilityParams) -> Vec<Section<'_>> {
        vec![Section::new(
            "Utility",
            [
                knob(&p.gain, "Gain", ""),
                knob(&p.pan, "Pan", "Balance: the far channel fades"),
                knob(&p.width, "Width", "0% is mono, 200% extra wide"),
            ],
        )]
    }
}

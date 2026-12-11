//! Tumeric EQ: contract params onto `fx_core::eq`.

use fx_core::eq::{Eq, EqSettings, HIGHCUT_HZ, LOWCUT_HZ};
use nih_plug::prelude::*;

use crate::framework::params::{decibels, frequency, highcut, lowcut, skewed};
use crate::framework::{Effect, EffectPlugin, Library, PresetParams, PresetState, Section, knob};

pub type EqPlugin = EffectPlugin<EqEffect>;

pub struct EqEffect;

#[derive(Params)]
pub struct EqParams {
    /// The preset last loaded or saved, persisted as `preset-name` and `preset-file`.
    #[nested]
    pub preset: PresetState,
    #[id = "lowcut"]
    pub lowcut: FloatParam,
    #[id = "low_hz"]
    pub low_hz: FloatParam,
    #[id = "low_db"]
    pub low_db: FloatParam,
    #[id = "mid_hz"]
    pub mid_hz: FloatParam,
    #[id = "mid_db"]
    pub mid_db: FloatParam,
    #[id = "mid_q"]
    pub mid_q: FloatParam,
    #[id = "high_hz"]
    pub high_hz: FloatParam,
    #[id = "high_db"]
    pub high_db: FloatParam,
    #[id = "highcut"]
    pub highcut: FloatParam,
    #[id = "out"]
    pub out: FloatParam,
}

impl Default for EqParams {
    fn default() -> Self {
        Self {
            preset: PresetState::default(),
            lowcut: lowcut("Low Cut", 20.0, LOWCUT_HZ),
            low_hz: frequency("Low Freq", 120.0, 20.0, 1_000.0),
            low_db: decibels("Low Gain", 0.0, -24.0, 24.0),
            mid_hz: frequency("Mid Freq", 800.0, 100.0, 10_000.0),
            mid_db: decibels("Mid Gain", 0.0, -24.0, 24.0),
            mid_q: skewed("Mid Q", 0.7, 0.2, 10.0, "", 2),
            high_hz: frequency("High Freq", 6_000.0, 1_000.0, 20_000.0),
            high_db: decibels("High Gain", 0.0, -24.0, 24.0),
            highcut: highcut("High Cut", 20_000.0, HIGHCUT_HZ),
            out: decibels("Output", 0.0, -24.0, 24.0),
        }
    }
}

impl PresetParams for EqParams {
    fn preset_state(&self) -> &PresetState {
        &self.preset
    }
}

impl Effect for EqEffect {
    const NAME: &'static str = "Tumeric EQ";
    const CLAP_ID: &'static str = "tumeric-quest.fx.eq";
    const DESCRIPTION: &'static str = "Low and high cut, two shelves and a bell";
    const FEATURES: &'static [ClapFeature] = &[
        ClapFeature::AudioEffect,
        ClapFeature::Equalizer,
        ClapFeature::Stereo,
    ];
    const EDITOR_SIZE: (u32, u32) = (760, 191);
    const PRESETS: Library = Library {
        plugin: "fx-eq",
        env_var: Some("TUMERIC_FX_EQ_PRESETS"),
        factory: &[
            include_str!("../presets/eq/warm-up.ron"),
            include_str!("../presets/eq/clear-mud.ron"),
        ],
    };

    type Params = EqParams;
    type Dsp = Eq;

    fn settings(p: &EqParams) -> EqSettings {
        EqSettings {
            lowcut_hz: p.lowcut.value(),
            low_hz: p.low_hz.value(),
            low_db: p.low_db.value(),
            mid_hz: p.mid_hz.value(),
            mid_db: p.mid_db.value(),
            mid_q: p.mid_q.value(),
            high_hz: p.high_hz.value(),
            high_db: p.high_db.value(),
            highcut_hz: p.highcut.value(),
            out_db: p.out.value(),
        }
    }

    fn layout(p: &EqParams) -> Vec<Section<'_>> {
        vec![
            Section::new(
                "Low",
                [
                    knob(&p.lowcut, "Cut", "12 dB/octave high-pass"),
                    knob(&p.low_hz, "Freq", "Shelf corner: half the gain here"),
                    knob(&p.low_db, "Gain", ""),
                ],
            ),
            Section::new(
                "Mid",
                [
                    knob(&p.mid_hz, "Freq", ""),
                    knob(&p.mid_db, "Gain", ""),
                    knob(&p.mid_q, "Q", "Higher is narrower"),
                ],
            ),
            Section::new(
                "High",
                [
                    knob(&p.high_hz, "Freq", "Shelf corner: half the gain here"),
                    knob(&p.high_db, "Gain", ""),
                    knob(&p.highcut, "Cut", "12 dB/octave low-pass"),
                ],
            ),
            Section::new("Output", [knob(&p.out, "Output", "")]),
        ]
    }
}

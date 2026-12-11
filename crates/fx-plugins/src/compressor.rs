//! Tumeric Compressor: contract params onto `fx_core::compressor`.

use std::sync::Arc;

use fx_core::compressor::{Compressor, CompressorSettings, RATIO, ratio_limits};
use nih_plug::prelude::*;
use plugin_ui::format;

use crate::framework::params::{decibels, mix, skewed};
use crate::framework::{
    Effect, EffectPlugin, Library, PresetParams, PresetState, Section, knob, toggle,
};

pub type CompressorPlugin = EffectPlugin<CompressorEffect>;

pub struct CompressorEffect;

#[derive(Params)]
pub struct CompressorParams {
    /// The preset last loaded or saved, persisted as `preset-name` and `preset-file`.
    #[nested]
    pub preset: PresetState,
    #[id = "threshold"]
    pub threshold: FloatParam,
    #[id = "ratio"]
    pub ratio: FloatParam,
    #[id = "attack"]
    pub attack: FloatParam,
    #[id = "release"]
    pub release: FloatParam,
    #[id = "knee"]
    pub knee: FloatParam,
    #[id = "makeup"]
    pub makeup: FloatParam,
    #[id = "mix"]
    pub mix: FloatParam,
    #[id = "sidechain"]
    pub sidechain: BoolParam,
}

/// "4.0:1", and "∞:1" at the top of the range, where the compressor limits.
fn ratio() -> FloatParam {
    let limit = *RATIO.end();
    FloatParam::new(
        "Ratio",
        4.0,
        FloatRange::Skewed {
            min: *RATIO.start(),
            max: limit,
            factor: FloatRange::skew_factor(-1.5),
        },
    )
    .with_unit(":1")
    .with_value_to_string(Arc::new(move |ratio| {
        if ratio_limits(ratio) {
            String::from("∞")
        } else {
            format!("{:.1}", format::round_to(ratio, 1))
        }
    }))
    .with_string_to_value(Arc::new(move |text| {
        let number = text.trim().trim_end_matches(":1").trim();
        if number == "∞" || number.eq_ignore_ascii_case("inf") {
            Some(limit)
        } else {
            number.parse().ok()
        }
    }))
}

impl Default for CompressorParams {
    fn default() -> Self {
        Self {
            preset: PresetState::default(),
            threshold: decibels("Threshold", -18.0, -60.0, 0.0),
            ratio: ratio(),
            attack: skewed("Attack", 10.0, 0.1, 200.0, " ms", 1),
            release: skewed("Release", 150.0, 5.0, 2_000.0, " ms", 0),
            knee: decibels("Knee", 3.0, 0.0, 12.0),
            makeup: decibels("Makeup", 0.0, 0.0, 24.0),
            mix: mix(1.0),
            sidechain: BoolParam::new("Sidechain", false),
        }
    }
}

impl PresetParams for CompressorParams {
    fn preset_state(&self) -> &PresetState {
        &self.preset
    }
}

impl Effect for CompressorEffect {
    const NAME: &'static str = "Tumeric Compressor";
    const CLAP_ID: &'static str = "tumeric-quest.fx.compressor";
    const DESCRIPTION: &'static str =
        "Peak compressor and limiter, stereo-linked, reacting to its input or a sidechain";
    const FEATURES: &'static [ClapFeature] = &[
        ClapFeature::AudioEffect,
        ClapFeature::Compressor,
        ClapFeature::Limiter,
        ClapFeature::Stereo,
    ];
    const EDITOR_SIZE: (u32, u32) = (520, 236);
    const PRESETS: Library = Library {
        plugin: "fx-compressor",
        env_var: Some("TUMERIC_FX_COMPRESSOR_PRESETS"),
        factory: &[
            include_str!("../presets/compressor/gentle-glue.ron"),
            include_str!("../presets/compressor/peak-limiter.ron"),
        ],
    };

    const SIDECHAIN: bool = true;

    type Params = CompressorParams;
    type Dsp = Compressor;

    fn settings(p: &CompressorParams) -> CompressorSettings {
        CompressorSettings {
            threshold_db: p.threshold.value(),
            ratio: p.ratio.value(),
            attack_ms: p.attack.value(),
            release_ms: p.release.value(),
            knee_db: p.knee.value(),
            makeup_db: p.makeup.value(),
            mix: p.mix.value(),
            sidechain: p.sidechain.value(),
        }
    }

    fn layout(p: &CompressorParams) -> Vec<Section<'_>> {
        vec![
            Section::new(
                "Compressor",
                [
                    toggle(
                        &p.sidechain,
                        "Sidechain",
                        "Off: react to this sound. On: react to the sidechain track chosen \
                         for this effect in Music Maker",
                    ),
                    knob(
                        &p.threshold,
                        "Threshold",
                        "Peaks above this are turned down",
                    ),
                    knob(
                        &p.ratio,
                        "Ratio",
                        "∞ limits: nothing gets past the threshold",
                    ),
                    knob(&p.attack, "Attack", "How fast the gain comes down"),
                    knob(&p.release, "Release", "How fast it comes back"),
                    knob(&p.knee, "Knee", "Width of the soft corner at the threshold"),
                ],
            ),
            Section::new(
                "Output",
                [
                    knob(&p.makeup, "Makeup", "Gain after compression"),
                    knob(&p.mix, "Mix", "Below 100% blends in the dry signal"),
                ],
            ),
        ]
    }
}

//! Tumeric Filter: contract params onto `fx_core::filter`.

use fx_core::filter::{Filter, FilterSettings};
use fx_core::svf::{FilterMode, Slope};
use nih_plug::prelude::*;

use crate::framework::params::{
    Division, Wave, frequency, lfo_rate, linear, mix, percentage, skewed,
};
use crate::framework::{
    Effect, EffectPlugin, Library, PresetParams, PresetState, Section, either, knob, selector,
    toggle,
};

pub type FilterPlugin = EffectPlugin<FilterEffect>;

pub struct FilterEffect;

#[derive(Params)]
pub struct FilterParams {
    /// The preset last loaded or saved, persisted as `preset-name` and `preset-file`.
    #[nested]
    pub preset: PresetState,
    #[id = "type"]
    pub mode: EnumParam<FilterType>,
    #[id = "slope"]
    pub slope: EnumParam<FilterSlope>,
    #[id = "cutoff"]
    pub cutoff: FloatParam,
    #[id = "res"]
    pub resonance: FloatParam,
    #[id = "drive"]
    pub drive: FloatParam,
    #[id = "lfo_amt"]
    pub lfo_amount: FloatParam,
    #[id = "lfo_wave"]
    pub lfo_wave: EnumParam<Wave>,
    #[id = "lfo_sync"]
    pub lfo_sync: BoolParam,
    #[id = "lfo_rate"]
    pub lfo_rate: FloatParam,
    #[id = "lfo_div"]
    pub lfo_division: EnumParam<Division>,
    #[id = "lfo_stereo"]
    pub lfo_stereo: FloatParam,
    #[id = "mix"]
    pub mix: FloatParam,
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterType {
    #[id = "lp"]
    #[name = "LP"]
    LowPass,
    #[id = "hp"]
    #[name = "HP"]
    HighPass,
    #[id = "bp"]
    #[name = "BP"]
    BandPass,
    #[id = "notch"]
    #[name = "Notch"]
    Notch,
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterSlope {
    #[id = "12"]
    #[name = "12 dB"]
    Db12,
    #[id = "24"]
    #[name = "24 dB"]
    Db24,
}

impl Default for FilterParams {
    fn default() -> Self {
        Self {
            preset: PresetState::default(),
            mode: EnumParam::new("Type", FilterType::LowPass),
            slope: EnumParam::new("Slope", FilterSlope::Db12),
            cutoff: frequency("Cutoff", 1000.0, 20.0, 20_000.0),
            resonance: percentage("Resonance", 0.1),
            drive: linear("Drive", 0.0, 0.0, 24.0, " dB", 1),
            lfo_amount: linear("LFO Amount", 0.0, 0.0, 4.0, " oct", 2),
            lfo_wave: EnumParam::new("LFO Wave", Wave::Sine),
            lfo_sync: BoolParam::new("LFO Sync", false),
            lfo_rate: skewed("LFO Rate", 1.0, 0.01, 20.0, " Hz", 2),
            lfo_division: EnumParam::new("LFO Division", Division::Whole),
            lfo_stereo: linear("LFO Stereo", 0.0, 0.0, 180.0, "°", 0),
            mix: mix(1.0),
        }
    }
}

impl PresetParams for FilterParams {
    fn preset_state(&self) -> &PresetState {
        &self.preset
    }
}

impl Effect for FilterEffect {
    const NAME: &'static str = "Tumeric Filter";
    const CLAP_ID: &'static str = "tumeric-quest.fx.filter";
    const DESCRIPTION: &'static str =
        "Resonant low/high/band-pass and notch filter with drive and an LFO";
    const FEATURES: &'static [ClapFeature] = &[
        ClapFeature::AudioEffect,
        ClapFeature::Filter,
        ClapFeature::Stereo,
    ];
    const EDITOR_SIZE: (u32, u32) = (601, 236);
    const PRESETS: Library = Library {
        plugin: "fx-filter",
        env_var: Some("TUMERIC_FX_FILTER_PRESETS"),
        factory: &[
            include_str!("../presets/filter/slow-sweep.ron"),
            include_str!("../presets/filter/old-radio.ron"),
        ],
    };

    type Params = FilterParams;
    type Dsp = Filter;

    fn settings(p: &FilterParams) -> FilterSettings {
        FilterSettings {
            mode: match p.mode.value() {
                FilterType::LowPass => FilterMode::LowPass,
                FilterType::HighPass => FilterMode::HighPass,
                FilterType::BandPass => FilterMode::BandPass,
                FilterType::Notch => FilterMode::Notch,
            },
            slope: match p.slope.value() {
                FilterSlope::Db12 => Slope::Db12,
                FilterSlope::Db24 => Slope::Db24,
            },
            cutoff_hz: p.cutoff.value(),
            resonance: p.resonance.value(),
            drive_db: p.drive.value(),
            lfo_amount: p.lfo_amount.value(),
            lfo_wave: p.lfo_wave.value().into(),
            lfo_rate: lfo_rate(&p.lfo_sync, p.lfo_division.value(), &p.lfo_rate),
            lfo_stereo_degrees: p.lfo_stereo.value(),
            mix: p.mix.value(),
        }
    }

    fn layout(p: &FilterParams) -> Vec<Section<'_>> {
        vec![
            Section::new(
                "Filter",
                [
                    selector(&p.mode, "Type", ""),
                    selector(&p.slope, "Slope", "Steepness per octave"),
                    knob(&p.cutoff, "Cutoff", ""),
                    knob(
                        &p.resonance,
                        "Resonance",
                        "A peak at the cutoff; full rings",
                    ),
                    knob(&p.drive, "Drive", "Soft saturation before the filter"),
                ],
            ),
            Section::new(
                "LFO",
                [
                    selector(&p.lfo_wave, "Wave", ""),
                    toggle(&p.lfo_sync, "Sync", "Follow the host tempo"),
                    knob(
                        &p.lfo_amount,
                        "Amount",
                        "Cutoff swing in octaves, up and down",
                    ),
                    either(
                        &p.lfo_sync,
                        knob(&p.lfo_division, "Rate", "One cycle per division"),
                        knob(&p.lfo_rate, "Rate", ""),
                    ),
                    knob(&p.lfo_stereo, "Stereo", "Right channel's phase offset"),
                ],
            ),
            Section::new("Output", [knob(&p.mix, "Mix", "Dry/wet")]),
        ]
    }
}

//! Tumeric Drive: contract params onto `fx_core::drive`.

use fx_core::drive::{Curve, Drive, DriveSettings};
use nih_plug::prelude::*;

use crate::framework::params::{decibels, linear, mix};
use crate::framework::{
    Effect, EffectPlugin, Library, PresetParams, PresetState, Section, knob, selector,
};

pub type DrivePlugin = EffectPlugin<DriveEffect>;

pub struct DriveEffect;

#[derive(Params)]
pub struct DriveParams {
    /// The preset last loaded or saved, persisted as `preset-name` and `preset-file`.
    #[nested]
    pub preset: PresetState,
    #[id = "curve"]
    pub curve: EnumParam<DriveCurve>,
    #[id = "drive"]
    pub drive: FloatParam,
    #[id = "tone"]
    pub tone: FloatParam,
    #[id = "out"]
    pub out: FloatParam,
    #[id = "mix"]
    pub mix: FloatParam,
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriveCurve {
    #[id = "soft"]
    #[name = "Soft"]
    Soft,
    #[id = "hard"]
    #[name = "Hard"]
    Hard,
    #[id = "tube"]
    #[name = "Tube"]
    Tube,
    #[id = "fold"]
    #[name = "Fold"]
    Fold,
    #[id = "rectify"]
    #[name = "Rectify"]
    Rectify,
}

impl From<DriveCurve> for Curve {
    fn from(curve: DriveCurve) -> Self {
        match curve {
            DriveCurve::Soft => Curve::Soft,
            DriveCurve::Hard => Curve::Hard,
            DriveCurve::Tube => Curve::Tube,
            DriveCurve::Fold => Curve::Fold,
            DriveCurve::Rectify => Curve::Rectify,
        }
    }
}

impl Default for DriveParams {
    fn default() -> Self {
        Self {
            preset: PresetState::default(),
            curve: EnumParam::new("Curve", DriveCurve::Soft),
            drive: decibels("Drive", 12.0, 0.0, 48.0),
            tone: linear("Tone", 0.0, -1.0, 1.0, "", 2),
            out: decibels("Output", 0.0, -48.0, 12.0),
            mix: mix(1.0),
        }
    }
}

impl PresetParams for DriveParams {
    fn preset_state(&self) -> &PresetState {
        &self.preset
    }
}

impl Effect for DriveEffect {
    const NAME: &'static str = "Tumeric Drive";
    const CLAP_ID: &'static str = "tumeric-quest.fx.drive";
    const DESCRIPTION: &'static str = "Saturation and distortion: soft, hard, tube, fold, rectify";
    const FEATURES: &'static [ClapFeature] = &[
        ClapFeature::AudioEffect,
        ClapFeature::Distortion,
        ClapFeature::Stereo,
    ];
    const EDITOR_SIZE: (u32, u32) = (409, 236);
    const PRESETS: Library = Library {
        plugin: "fx-drive",
        env_var: Some("TUMERIC_FX_DRIVE_PRESETS"),
        factory: &[
            include_str!("../presets/drive/warm-tube.ron"),
            include_str!("../presets/drive/gritty-bass.ron"),
        ],
    };

    type Params = DriveParams;
    type Dsp = Drive;

    fn settings(p: &DriveParams) -> DriveSettings {
        DriveSettings {
            curve: p.curve.value().into(),
            drive_db: p.drive.value(),
            tone: p.tone.value(),
            out_db: p.out.value(),
            mix: p.mix.value(),
        }
    }

    fn layout(p: &DriveParams) -> Vec<Section<'_>> {
        vec![
            Section::new(
                "Drive",
                [
                    selector(&p.curve, "Curve", "The shape the signal is pushed into"),
                    knob(&p.drive, "Drive", "Gain into the curve"),
                    knob(&p.tone, "Tone", "Tilt after the curve: dark to bright"),
                ],
            ),
            Section::new(
                "Output",
                [
                    knob(&p.out, "Output", "Not compensated: set the level here"),
                    knob(&p.mix, "Mix", "Dry/wet"),
                ],
            ),
        ]
    }
}

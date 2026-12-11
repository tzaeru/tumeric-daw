//! Tumeric Tremolo: contract params onto `fx_core::tremolo`.

use fx_core::tremolo::{OUT_DB, RATE_HZ, STEREO_DEGREES, Tremolo, TremoloMode, TremoloSettings};
use nih_plug::prelude::*;

use crate::framework::params::{Division, decibels, lfo_rate, linear, percentage, skewed};
use crate::framework::{
    Effect, EffectPlugin, Library, PresetParams, PresetState, Section, dimmed_if, either, knob,
    selector, toggle,
};

pub type TremoloPlugin = EffectPlugin<TremoloEffect>;

pub struct TremoloEffect;

#[derive(Params)]
pub struct TremoloParams {
    /// The preset last loaded or saved, persisted as `preset-name` and `preset-file`.
    #[nested]
    pub preset: PresetState,
    #[id = "mode"]
    pub mode: EnumParam<Mode>,
    #[id = "rate"]
    pub rate: FloatParam,
    #[id = "sync"]
    pub sync: BoolParam,
    #[id = "div"]
    pub division: EnumParam<Division>,
    #[id = "depth"]
    pub depth: FloatParam,
    #[id = "shape"]
    pub shape: FloatParam,
    #[id = "stereo"]
    pub stereo: FloatParam,
    #[id = "out"]
    pub out: FloatParam,
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    #[id = "tremolo"]
    #[name = "Tremolo"]
    Tremolo,
    #[id = "pan"]
    #[name = "Auto-pan"]
    AutoPan,
}

impl Default for TremoloParams {
    fn default() -> Self {
        Self {
            preset: PresetState::default(),
            mode: EnumParam::new("Mode", Mode::Tremolo),
            rate: skewed("Rate", 4.0, *RATE_HZ.start(), *RATE_HZ.end(), " Hz", 2),
            sync: BoolParam::new("Sync", false),
            division: EnumParam::new("Division", Division::Eighth),
            depth: percentage("Depth", 0.5),
            shape: percentage("Shape", 0.0),
            stereo: linear(
                "Stereo",
                0.0,
                *STEREO_DEGREES.start(),
                *STEREO_DEGREES.end(),
                "°",
                0,
            ),
            out: decibels("Output", 0.0, *OUT_DB.start(), *OUT_DB.end()),
        }
    }
}

impl PresetParams for TremoloParams {
    fn preset_state(&self) -> &PresetState {
        &self.preset
    }
}

impl Effect for TremoloEffect {
    const NAME: &'static str = "Tumeric Tremolo";
    const CLAP_ID: &'static str = "tumeric-quest.fx.tremolo";
    const DESCRIPTION: &'static str =
        "Tremolo and equal-power auto-pan, free or locked to the beat, sine to rounded square";
    const FEATURES: &'static [ClapFeature] = &[
        ClapFeature::AudioEffect,
        ClapFeature::Tremolo,
        ClapFeature::Stereo,
    ];
    const EDITOR_SIZE: (u32, u32) = (409, 236);
    const PRESETS: Library = Library {
        plugin: "fx-tremolo",
        env_var: Some("TUMERIC_FX_TREMOLO_PRESETS"),
        factory: &[
            include_str!("../presets/tremolo/vibes-shimmer.ron"),
            include_str!("../presets/tremolo/slow-drift.ron"),
        ],
    };

    type Params = TremoloParams;
    type Dsp = Tremolo;

    fn settings(p: &TremoloParams) -> TremoloSettings {
        TremoloSettings {
            mode: match p.mode.value() {
                Mode::Tremolo => TremoloMode::Tremolo,
                Mode::AutoPan => TremoloMode::AutoPan,
            },
            rate: lfo_rate(&p.sync, p.division.value(), &p.rate),
            depth: p.depth.value(),
            shape: p.shape.value(),
            stereo_degrees: p.stereo.value(),
            out_db: p.out.value(),
        }
    }

    fn layout(p: &TremoloParams) -> Vec<Section<'_>> {
        vec![
            Section::new(
                "Tremolo",
                [
                    selector(
                        &p.mode,
                        "Mode",
                        "Swing the level, or the sound left and right",
                    ),
                    knob(
                        &p.depth,
                        "Depth",
                        "How far the level falls, or how far the sound pans",
                    ),
                    dimmed_if(
                        p.mode.value() == Mode::AutoPan,
                        knob(
                            &p.stereo,
                            "Stereo",
                            "Tremolo: the right channel's phase offset",
                        ),
                    ),
                ],
            ),
            Section::new(
                "LFO",
                [
                    toggle(&p.sync, "Sync", "Lock to the beat at the host tempo"),
                    either(
                        &p.sync,
                        knob(&p.division, "Rate", "One cycle per division"),
                        knob(&p.rate, "Rate", ""),
                    ),
                    knob(
                        &p.shape,
                        "Shape",
                        "Sine at 0%, triangle at 50%, rounded square at 100%",
                    ),
                ],
            ),
            Section::new("Output", [knob(&p.out, "Output", "")]),
        ]
    }
}

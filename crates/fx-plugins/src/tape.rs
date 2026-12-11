//! Tumeric Tape: contract params onto `fx_core::tape`.

use fx_core::tape::{OUT_DB, TONE_HZ, Tape, TapeSettings};
use nih_plug::prelude::*;

use crate::framework::params::{decibels, highcut, mix, percentage};
use crate::framework::{Effect, EffectPlugin, Library, PresetParams, PresetState, Section, knob};

pub type TapePlugin = EffectPlugin<TapeEffect>;

pub struct TapeEffect;

#[derive(Params)]
pub struct TapeParams {
    /// The preset last loaded or saved, persisted as `preset-name` and `preset-file`.
    #[nested]
    pub preset: PresetState,
    #[id = "wow"]
    pub wow: FloatParam,
    #[id = "flutter"]
    pub flutter: FloatParam,
    #[id = "sat"]
    pub saturation: FloatParam,
    #[id = "tone"]
    pub tone: FloatParam,
    #[id = "hiss"]
    pub hiss: FloatParam,
    #[id = "out"]
    pub out: FloatParam,
    #[id = "mix"]
    pub mix: FloatParam,
}

impl Default for TapeParams {
    fn default() -> Self {
        Self {
            preset: PresetState::default(),
            wow: percentage("Wow", 0.3),
            flutter: percentage("Flutter", 0.2),
            saturation: percentage("Saturation", 0.3),
            tone: highcut("Tone", 7_000.0, TONE_HZ),
            hiss: percentage("Hiss", 0.0),
            out: decibels("Output", 0.0, *OUT_DB.start(), *OUT_DB.end()),
            mix: mix(1.0),
        }
    }
}

impl PresetParams for TapeParams {
    fn preset_state(&self) -> &PresetState {
        &self.preset
    }
}

impl Effect for TapeEffect {
    const NAME: &'static str = "Tumeric Tape";
    const CLAP_ID: &'static str = "tumeric-quest.fx.tape";
    const DESCRIPTION: &'static str =
        "Worn tape: wow, flutter, saturation, a dull top, head bump and hiss";
    const FEATURES: &'static [ClapFeature] = &[
        ClapFeature::AudioEffect,
        ClapFeature::Distortion,
        ClapFeature::Stereo,
    ];
    const EDITOR_SIZE: (u32, u32) = (538, 191);
    const PRESETS: Library = Library {
        plugin: "fx-tape",
        env_var: Some("TUMERIC_FX_TAPE_PRESETS"),
        factory: &[
            include_str!("../presets/tape/old-cassette.ron"),
            include_str!("../presets/tape/faint-memory.ron"),
        ],
    };

    type Params = TapeParams;
    type Dsp = Tape;

    fn settings(p: &TapeParams) -> TapeSettings {
        TapeSettings {
            wow: p.wow.value(),
            flutter: p.flutter.value(),
            saturation: p.saturation.value(),
            tone_hz: p.tone.value(),
            hiss: p.hiss.value(),
            out_db: p.out.value(),
            mix: p.mix.value(),
        }
    }

    fn layout(p: &TapeParams) -> Vec<Section<'_>> {
        vec![
            Section::new(
                "Transport",
                [
                    knob(&p.wow, "Wow", "Slow, wandering pitch drift"),
                    knob(&p.flutter, "Flutter", "A faster, smaller wobble"),
                ],
            ),
            Section::new(
                "Tape",
                [
                    knob(
                        &p.saturation,
                        "Saturation",
                        "Loud parts round off; quiet ones pass",
                    ),
                    knob(
                        &p.tone,
                        "Tone",
                        "The highs roll off above this; off at 20 kHz",
                    ),
                    knob(&p.hiss, "Hiss", "Tape noise; 0% is off"),
                ],
            ),
            Section::new(
                "Output",
                [
                    knob(
                        &p.out,
                        "Output",
                        "Level of the tape; the dry signal keeps its own",
                    ),
                    knob(&p.mix, "Mix", "Dry/wet"),
                ],
            ),
        ]
    }
}

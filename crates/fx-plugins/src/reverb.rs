//! Tumeric Reverb: contract params onto `fx_core::reverb`.

use fx_core::reverb::{Reverb, ReverbSettings};
use nih_plug::prelude::*;

use crate::framework::params::{PredelayDivision, centred, frequency, mix, percentage, skewed};
use crate::framework::{
    Effect, EffectPlugin, Library, PresetParams, PresetState, Section, either, knob, toggle,
};

pub type ReverbPlugin = EffectPlugin<ReverbEffect>;

pub struct ReverbEffect;

#[derive(Params)]
pub struct ReverbParams {
    /// The preset last loaded or saved, persisted as `preset-name` and `preset-file`.
    #[nested]
    pub preset: PresetState,
    #[id = "decay"]
    pub decay: FloatParam,
    #[id = "size"]
    pub size: FloatParam,
    #[id = "predelay"]
    pub predelay: FloatParam,
    #[id = "sync"]
    pub sync: BoolParam,
    #[id = "predelay_div"]
    pub predelay_division: EnumParam<PredelayDivision>,
    #[id = "damp"]
    pub damp: FloatParam,
    #[id = "lowcut"]
    pub lowcut: FloatParam,
    #[id = "width"]
    pub width: FloatParam,
    #[id = "mix"]
    pub mix: FloatParam,
}

impl Default for ReverbParams {
    fn default() -> Self {
        Self {
            preset: PresetState::default(),
            decay: skewed("Decay", 2.0, 0.2, 20.0, " s", 2),
            size: percentage("Size", 0.5),
            predelay: centred("Predelay", 10.0, 0.0, 250.0, 25.0, " ms", 0),
            sync: BoolParam::new("Sync", false),
            predelay_division: EnumParam::new("Predelay Division", PredelayDivision::SixtyFourth),
            damp: frequency("Damping", 6_000.0, 500.0, 20_000.0),
            lowcut: frequency("Low Cut", 100.0, 20.0, 2_000.0),
            width: percentage("Width", 1.0),
            mix: mix(0.25),
        }
    }
}

impl PresetParams for ReverbParams {
    fn preset_state(&self) -> &PresetState {
        &self.preset
    }
}

impl Effect for ReverbEffect {
    const NAME: &'static str = "Tumeric Reverb";
    const CLAP_ID: &'static str = "tumeric-quest.fx.reverb";
    const DESCRIPTION: &'static str = "Algorithmic room and hall reverb";
    const FEATURES: &'static [ClapFeature] = &[
        ClapFeature::AudioEffect,
        ClapFeature::Reverb,
        ClapFeature::Stereo,
    ];
    const EDITOR_SIZE: (u32, u32) = (538, 236);
    const PRESETS: Library = Library {
        plugin: "fx-reverb",
        env_var: Some("TUMERIC_FX_REVERB_PRESETS"),
        factory: &[
            include_str!("../presets/reverb/cottage-room.ron"),
            include_str!("../presets/reverb/great-hall.ron"),
        ],
    };

    type Params = ReverbParams;
    type Dsp = Reverb;

    fn settings(p: &ReverbParams) -> ReverbSettings {
        ReverbSettings {
            decay_s: p.decay.value(),
            size: p.size.value(),
            predelay_ms: p.predelay.value(),
            predelay_beats: p.sync.value().then(|| p.predelay_division.value().beats()),
            damp_hz: p.damp.value(),
            lowcut_hz: p.lowcut.value(),
            width: p.width.value(),
            mix: p.mix.value(),
        }
    }

    fn layout(p: &ReverbParams) -> Vec<Section<'_>> {
        vec![
            Section::new(
                "Room",
                [
                    knob(&p.decay, "Decay", "Time for the tail to fall 60 dB"),
                    knob(&p.size, "Size", "From a small room to a hall"),
                    toggle(&p.sync, "Sync", "Predelay in note values at the host tempo"),
                    either(
                        &p.sync,
                        knob(
                            &p.predelay_division,
                            "Predelay",
                            "Gap before the reverb starts",
                        ),
                        knob(&p.predelay, "Predelay", "Gap before the reverb starts"),
                    ),
                ],
            ),
            Section::new(
                "Tone",
                [
                    knob(&p.damp, "Damping", "Highs above this die away sooner"),
                    knob(&p.lowcut, "Low Cut", "Keeps bass out of the reverb"),
                ],
            ),
            Section::new(
                "Output",
                [
                    knob(&p.width, "Width", "0% is a mono tail"),
                    knob(&p.mix, "Mix", "Dry/wet"),
                ],
            ),
        ]
    }
}

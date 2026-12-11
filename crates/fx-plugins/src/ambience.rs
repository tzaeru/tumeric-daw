//! Tumeric Ambience: contract params onto `fx_core::ambience`.

use fx_core::ambience::{Ambience, AmbienceSettings};
use nih_plug::prelude::*;

use crate::framework::params::{PredelayDivision, centred, frequency, mix, percentage, skewed};
use crate::framework::{
    Effect, EffectPlugin, Library, PresetParams, PresetState, Section, either, knob, toggle,
};

pub type AmbiencePlugin = EffectPlugin<AmbienceEffect>;

pub struct AmbienceEffect;

#[derive(Params)]
pub struct AmbienceParams {
    /// The preset last loaded or saved, persisted as `preset-name` and `preset-file`.
    #[nested]
    pub preset: PresetState,
    #[id = "size"]
    pub size: FloatParam,
    #[id = "decay"]
    pub decay: FloatParam,
    #[id = "warmth"]
    pub warmth: FloatParam,
    #[id = "highcut"]
    pub highcut: FloatParam,
    #[id = "lowcut"]
    pub lowcut: FloatParam,
    #[id = "bloom"]
    pub bloom: FloatParam,
    #[id = "drift"]
    pub drift: FloatParam,
    #[id = "predelay"]
    pub predelay: FloatParam,
    #[id = "sync"]
    pub sync: BoolParam,
    #[id = "predelay_div"]
    pub predelay_division: EnumParam<PredelayDivision>,
    #[id = "width"]
    pub width: FloatParam,
    #[id = "mix"]
    pub mix: FloatParam,
}

impl Default for AmbienceParams {
    fn default() -> Self {
        Self {
            preset: PresetState::default(),
            size: percentage("Size", 0.6),
            decay: skewed("Decay", 4.5, 1.0, 30.0, " s", 1),
            warmth: percentage("Warmth", 0.5),
            highcut: frequency("High Cut", 4_000.0, 1_500.0, 12_000.0),
            lowcut: frequency("Low Cut", 180.0, 50.0, 800.0),
            bloom: centred("Bloom", 400.0, 0.0, 2_000.0, 400.0, " ms", 0),
            drift: percentage("Drift", 0.5),
            predelay: centred("Predelay", 20.0, 0.0, 250.0, 25.0, " ms", 0),
            sync: BoolParam::new("Sync", false),
            predelay_division: EnumParam::new("Predelay Division", PredelayDivision::SixtyFourth),
            width: percentage("Width", 1.0),
            mix: mix(0.3),
        }
    }
}

impl PresetParams for AmbienceParams {
    fn preset_state(&self) -> &PresetState {
        &self.preset
    }
}

impl Effect for AmbienceEffect {
    const NAME: &'static str = "Tumeric Ambience";
    const CLAP_ID: &'static str = "tumeric-quest.fx.ambience";
    const DESCRIPTION: &'static str =
        "Warm, wistful ambience: a long, slowly swelling tail made of the mids";
    const FEATURES: &'static [ClapFeature] = &[
        ClapFeature::AudioEffect,
        ClapFeature::Reverb,
        ClapFeature::Stereo,
    ];
    const EDITOR_SIZE: (u32, u32) = (742, 236);
    const PRESETS: Library = Library {
        plugin: "fx-ambience",
        env_var: Some("TUMERIC_FX_AMBIENCE_PRESETS"),
        factory: &[
            include_str!("../presets/ambience/mossy-glade.ron"),
            include_str!("../presets/ambience/misty-lake.ron"),
        ],
    };

    type Params = AmbienceParams;
    type Dsp = Ambience;

    fn settings(p: &AmbienceParams) -> AmbienceSettings {
        AmbienceSettings {
            size: p.size.value(),
            decay_s: p.decay.value(),
            warmth: p.warmth.value(),
            highcut_hz: p.highcut.value(),
            lowcut_hz: p.lowcut.value(),
            bloom_ms: p.bloom.value(),
            drift: p.drift.value(),
            predelay_ms: p.predelay.value(),
            predelay_beats: p.sync.value().then(|| p.predelay_division.value().beats()),
            width: p.width.value(),
            mix: p.mix.value(),
        }
    }

    fn layout(p: &AmbienceParams) -> Vec<Section<'_>> {
        vec![
            Section::new(
                "Space",
                [
                    knob(&p.size, "Size", "From a large room to a cathedral"),
                    knob(&p.decay, "Decay", "Time for the mids to fall 60 dB"),
                    knob(&p.bloom, "Bloom", "How long the reverb takes to swell in"),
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
                "Colour",
                [
                    knob(&p.lowcut, "Low Cut", "Keeps bass out of the reverb"),
                    knob(&p.highcut, "High Cut", "Keeps highs out of the reverb"),
                    knob(&p.warmth, "Warmth", "Highs fade sooner than the mids"),
                    knob(
                        &p.drift,
                        "Drift",
                        "Slow wandering that keeps the tail from ringing",
                    ),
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

use crate::editor;
use nih_plug::prelude::*;
use nih_plug_egui::{EguiState, widgets};
use std::sync::Arc;

/// Multiplies the input by `gain`, then hard-clips it at `ceiling`.
#[derive(Default)]
pub struct TestGain {
    params: Arc<GainParams>,
}

#[derive(Params)]
pub struct GainParams {
    #[persist = "editor-state"]
    editor_state: Arc<EguiState>,

    /// Linear amplitude factor. The CLAP value is normalised, so CLAP 0.25 means 1.0x.
    #[id = "gain"]
    pub gain: FloatParam,

    /// Hard clip threshold, applied after the gain.
    #[id = "ceiling"]
    pub ceiling: FloatParam,
}

impl Default for GainParams {
    fn default() -> Self {
        Self {
            editor_state: editor::default_state(),
            gain: FloatParam::new("Gain", 1.0, FloatRange::Linear { min: 0.0, max: 4.0 })
                .with_unit("x"),
            ceiling: FloatParam::new("Ceiling", 8.0, FloatRange::Linear { min: 0.0, max: 8.0 }),
        }
    }
}

impl Plugin for TestGain {
    const NAME: &'static str = "Test Gain";
    const VENDOR: &'static str = "Tumeric";
    const URL: &'static str = "";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout {
        main_input_channels: NonZeroU32::new(2),
        main_output_channels: NonZeroU32::new(2),
        ..AudioIOLayout::const_default()
    }];

    const SAMPLE_ACCURATE_AUTOMATION: bool = true;

    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn editor(&mut self, _executor: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        editor::create(
            "Test Gain",
            self.params.editor_state.clone(),
            self.params.clone(),
            |ui, setter, params| {
                ui.label("Gain");
                ui.add(widgets::ParamSlider::for_param(&params.gain, setter));
                ui.label("Ceiling");
                ui.add(widgets::ParamSlider::for_param(&params.ceiling, setter));
            },
        )
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        _context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        let gain = self.params.gain.value();
        let ceiling = self.params.ceiling.value();
        for frame in buffer.iter_samples() {
            for sample in frame {
                *sample = (*sample * gain).clamp(-ceiling, ceiling);
            }
        }
        ProcessStatus::Normal
    }
}

impl ClapPlugin for TestGain {
    const CLAP_ID: &'static str = "tumeric.test.gain";
    const CLAP_DESCRIPTION: Option<&'static str> = Some("Gain and hard clip test effect");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[
        ClapFeature::AudioEffect,
        ClapFeature::Stereo,
        ClapFeature::Utility,
    ];
}

use crate::editor;
use nih_plug::prelude::*;
use nih_plug_egui::{EguiState, widgets};
use std::sync::Arc;

/// The longest echo time, in seconds.
const MAX_TIME: f32 = 4.0;

/// Passes its input and adds one echo of it, `time` seconds later at half level. It reports
/// the echo time as its tail, so a host knows to keep processing after the input ends.
#[derive(Default)]
pub struct TestEcho {
    params: Arc<EchoParams>,
    sample_rate: f32,
    line: Vec<[f32; 2]>,
    write: usize,
}

#[derive(Params)]
pub struct EchoParams {
    #[persist = "editor-state"]
    editor_state: Arc<EguiState>,

    /// Seconds from the input to its echo. The CLAP value is normalised: CLAP 0.25 is 1 s.
    #[id = "time"]
    pub time: FloatParam,
}

impl Default for EchoParams {
    fn default() -> Self {
        Self {
            editor_state: editor::default_state(),
            time: FloatParam::new(
                "Time",
                0.5,
                FloatRange::Linear {
                    min: 0.0,
                    max: MAX_TIME,
                },
            )
            .with_unit(" s"),
        }
    }
}

impl Plugin for TestEcho {
    const NAME: &'static str = "Test Echo";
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
            "Test Echo",
            self.params.editor_state.clone(),
            self.params.clone(),
            |ui, setter, params| {
                ui.label("Time");
                ui.add(widgets::ParamSlider::for_param(&params.time, setter));
            },
        )
    }

    fn initialize(
        &mut self,
        _layout: &AudioIOLayout,
        buffer_config: &BufferConfig,
        _context: &mut impl InitContext<Self>,
    ) -> bool {
        self.sample_rate = buffer_config.sample_rate;
        let length = (MAX_TIME * self.sample_rate).ceil() as usize + 1;
        self.line = vec![[0.0; 2]; length];
        self.write = 0;
        true
    }

    fn reset(&mut self) {
        self.line.fill([0.0; 2]);
        self.write = 0;
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        _context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        let length = self.line.len();
        if length == 0 {
            return ProcessStatus::Normal;
        }
        let delay = ((self.params.time.value() * self.sample_rate) as usize).clamp(1, length - 1);
        for frame in buffer.iter_samples() {
            let echo = self.line[(self.write + length - delay) % length];
            let mut input = [0.0; 2];
            for (channel, sample) in frame.into_iter().enumerate().take(2) {
                input[channel] = *sample;
                *sample += 0.5 * echo[channel];
            }
            self.line[self.write] = input;
            self.write = (self.write + 1) % length;
        }
        ProcessStatus::Tail(delay as u32)
    }
}

impl ClapPlugin for TestEcho {
    const CLAP_ID: &'static str = "tumeric.test.echo";
    const CLAP_DESCRIPTION: Option<&'static str> = Some("Single-echo test effect with a tail");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[
        ClapFeature::AudioEffect,
        ClapFeature::Stereo,
        ClapFeature::Delay,
    ];
}

use nih_plug::prelude::*;
use std::sync::Arc;

/// The longest delay, in samples.
const LONGEST: usize = 4_800;
const LINE: usize = LONGEST + 1;

/// Passes its input on `delay` samples late and reports that as its latency, so a test can
/// see whether a host makes up for it.
pub struct TestLate {
    params: Arc<LateParams>,
    lines: [Vec<f32>; 2],
    next: usize,
    reported: u32,
}

#[derive(Params)]
pub struct LateParams {
    /// The delay and the reported latency, in samples. The CLAP value is the sample count.
    #[id = "delay"]
    pub delay: IntParam,
}

impl Default for TestLate {
    fn default() -> Self {
        Self {
            params: Arc::new(LateParams {
                delay: IntParam::new(
                    "Delay",
                    240,
                    IntRange::Linear {
                        min: 0,
                        max: LONGEST as i32,
                    },
                ),
            }),
            lines: [vec![0.0; LINE], vec![0.0; LINE]],
            next: 0,
            reported: 0,
        }
    }
}

impl Plugin for TestLate {
    const NAME: &'static str = "Test Late";
    const VENDOR: &'static str = "Tumeric";
    const URL: &'static str = "";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout {
        main_input_channels: NonZeroU32::new(2),
        main_output_channels: NonZeroU32::new(2),
        ..AudioIOLayout::const_default()
    }];

    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn initialize(
        &mut self,
        _layout: &AudioIOLayout,
        _config: &BufferConfig,
        context: &mut impl InitContext<Self>,
    ) -> bool {
        self.reported = self.params.delay.value() as u32;
        context.set_latency_samples(self.reported);
        true
    }

    fn reset(&mut self) {
        for line in &mut self.lines {
            line.fill(0.0);
        }
        self.next = 0;
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        let delay = self.params.delay.value() as usize;
        if delay as u32 != self.reported {
            self.reported = delay as u32;
            context.set_latency_samples(self.reported);
        }
        let frames = buffer.samples();
        for (channel, line) in buffer.as_slice().iter_mut().zip(self.lines.iter_mut()) {
            let mut next = self.next;
            for sample in channel.iter_mut() {
                line[next] = *sample;
                *sample = line[(next + LINE - delay) % LINE];
                next = (next + 1) % LINE;
            }
        }
        self.next = (self.next + frames) % LINE;
        ProcessStatus::Normal
    }
}

impl ClapPlugin for TestLate {
    const CLAP_ID: &'static str = "tumeric.test.late";
    const CLAP_DESCRIPTION: Option<&'static str> = Some("Delay that reports its latency");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[
        ClapFeature::AudioEffect,
        ClapFeature::Stereo,
        ClapFeature::Utility,
    ];
}

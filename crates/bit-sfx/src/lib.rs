//! Tumeric Bit SFX: the nih-plug CLAP wrapper and editor around `bit-core`.

use std::num::NonZeroU32;
use std::sync::Arc;

use bit_core::{BitSfx, LATENCY, MAX_CHANNELS};
use nih_plug::prelude::*;

pub mod editor;
mod params;
pub mod presets;

pub use params::{BitSfxParams, Mode};

pub struct BitSfxPlugin {
    params: Arc<BitSfxParams>,
    processor: BitSfx,
    /// Frames since the last non-zero input sample, capped at `LATENCY`.
    frames_since_input: usize,
}

impl Default for BitSfxPlugin {
    fn default() -> Self {
        Self {
            params: Arc::new(BitSfxParams::default()),
            processor: BitSfx::new(48_000.0),
            frames_since_input: LATENCY,
        }
    }
}

impl Plugin for BitSfxPlugin {
    const NAME: &'static str = "Tumeric Bit SFX";
    const VENDOR: &'static str = "Tumeric";
    const URL: &'static str = "";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[
        AudioIOLayout {
            main_input_channels: NonZeroU32::new(2),
            main_output_channels: NonZeroU32::new(2),
            ..AudioIOLayout::const_default()
        },
        AudioIOLayout {
            main_input_channels: NonZeroU32::new(1),
            main_output_channels: NonZeroU32::new(1),
            ..AudioIOLayout::const_default()
        },
    ];

    const SAMPLE_ACCURATE_AUTOMATION: bool = true;

    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn editor(&mut self, _async_executor: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        editor::create(self.params.clone())
    }

    fn initialize(
        &mut self,
        _audio_io_layout: &AudioIOLayout,
        buffer_config: &BufferConfig,
        context: &mut impl InitContext<Self>,
    ) -> bool {
        self.processor.set_sample_rate(buffer_config.sample_rate);
        context.set_latency_samples(LATENCY as u32);
        true
    }

    fn reset(&mut self) {
        self.processor.reset();
        self.frames_since_input = LATENCY;
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        _context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        for mut channels in buffer.iter_samples() {
            let settings = self.params.next_settings();
            let count = channels.len().min(MAX_CHANNELS);
            let mut frame = [0.0; MAX_CHANNELS];
            for (slot, sample) in frame.iter_mut().zip(channels.iter_mut()) {
                *slot = *sample;
            }
            if frame[..count].iter().any(|&sample| sample != 0.0) {
                self.frames_since_input = 0;
            } else {
                self.frames_since_input = (self.frames_since_input + 1).min(LATENCY);
            }
            self.processor.process_frame(&mut frame[..count], &settings);
            for (sample, value) in channels.iter_mut().zip(frame) {
                *sample = value;
            }
        }
        // Input still inside the delay line has not reached the output yet, so a host that sleeps
        // quiet plugins must keep calling. Otherwise it keeps calling while the output is not
        // silent, which covers the filter tails.
        if self.frames_since_input < LATENCY {
            ProcessStatus::Tail(LATENCY as u32)
        } else {
            ProcessStatus::Normal
        }
    }
}

impl ClapPlugin for BitSfxPlugin {
    const CLAP_ID: &'static str = "tumeric-quest.bit-sfx";
    const CLAP_DESCRIPTION: Option<&'static str> =
        Some("Lo-fi bit crusher: normalize, sample-rate reduction, bittify and console tone");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[
        ClapFeature::AudioEffect,
        ClapFeature::Distortion,
        ClapFeature::Stereo,
    ];
}

#[cfg(feature = "vst3")]
impl Vst3Plugin for BitSfxPlugin {
    const VST3_CLASS_ID: [u8; 16] = plugin_ui::vst3::class_id(Self::CLAP_ID);
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[
        Vst3SubCategory::Fx,
        Vst3SubCategory::Distortion,
        Vst3SubCategory::Stereo,
    ];
}

nih_export_clap!(BitSfxPlugin);
#[cfg(feature = "vst3")]
nih_export_vst3!(BitSfxPlugin);

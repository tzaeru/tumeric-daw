use nih_plug::prelude::*;
use std::sync::Arc;

/// Adds its sidechain input to its main input, scaled by `amount`, so a test can see exactly
/// what reached the sidechain.
#[derive(Default)]
pub struct TestKey {
    params: Arc<KeyParams>,
}

#[derive(Params)]
pub struct KeyParams {
    /// Scale of the sidechain in the output, 0..1.
    #[id = "amount"]
    pub amount: FloatParam,
}

impl Default for KeyParams {
    fn default() -> Self {
        Self {
            amount: FloatParam::new("Amount", 1.0, FloatRange::Linear { min: 0.0, max: 1.0 }),
        }
    }
}

impl Plugin for TestKey {
    const NAME: &'static str = "Test Key";
    const VENDOR: &'static str = "Tumeric";
    const URL: &'static str = "";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout {
        main_input_channels: NonZeroU32::new(2),
        main_output_channels: NonZeroU32::new(2),
        aux_input_ports: &[new_nonzero_u32(2)],
        names: PortNames {
            aux_inputs: &["Sidechain"],
            ..PortNames::const_default()
        },
        ..AudioIOLayout::const_default()
    }];

    const SAMPLE_ACCURATE_AUTOMATION: bool = true;

    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        aux: &mut AuxiliaryBuffers,
        _context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        let amount = self.params.amount.value();
        let Some(key) = aux.inputs.first() else {
            return ProcessStatus::Normal;
        };
        for (channel, key) in buffer.as_slice().iter_mut().zip(key.as_slice_immutable()) {
            for (sample, key) in channel.iter_mut().zip(key.iter()) {
                *sample += amount * key;
            }
        }
        ProcessStatus::Normal
    }
}

impl ClapPlugin for TestKey {
    const CLAP_ID: &'static str = "tumeric.test.key";
    const CLAP_DESCRIPTION: Option<&'static str> =
        Some("Sidechain test effect: adds its sidechain input to its main input");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[
        ClapFeature::AudioEffect,
        ClapFeature::Stereo,
        ClapFeature::Utility,
    ];
}

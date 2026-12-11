//! Tumeric Hybrid: the CLAP wrapper and editor around `hybrid_core`. It maps parameters to a
//! `Patch` and feeds note events to the synth at their exact sample.

pub mod editor;
pub mod params;
pub mod presets;

use std::sync::Arc;

use hybrid_core::Synth;
use nih_plug::prelude::*;
use plugin_ui::events::{ALL_NOTES_OFF, ALL_SOUND_OFF, SUSTAIN_PEDAL, render_between_events};

/// The DSP, for tools that render presets without a host.
pub use hybrid_core;
pub use params::HybridParams;

pub struct TumericHybrid {
    params: Arc<HybridParams>,
    synth: Synth,
}

impl Default for TumericHybrid {
    fn default() -> Self {
        Self {
            params: Arc::new(HybridParams::default()),
            synth: Synth::new(44_100.0),
        }
    }
}

impl TumericHybrid {
    fn handle_event(&mut self, event: NoteEvent<()>) {
        match event {
            NoteEvent::NoteOn { note, velocity, .. } => self.synth.note_on(note, velocity),
            NoteEvent::NoteOff { note, .. } | NoteEvent::Choke { note, .. } => {
                self.synth.note_off(note)
            }
            NoteEvent::MidiPitchBend { value, .. } => self.synth.pitch_bend(value * 2.0 - 1.0),
            NoteEvent::MidiCC {
                cc: SUSTAIN_PEDAL,
                value,
                ..
            } => self.synth.sustain_pedal(value >= 0.5),
            NoteEvent::MidiCC {
                cc: ALL_NOTES_OFF, ..
            } => {
                // Notes the pedal holds end too, and it holds none that come later.
                self.synth.sustain_pedal(false);
                self.synth.release_all();
            }
            NoteEvent::MidiCC {
                cc: ALL_SOUND_OFF, ..
            } => self.synth.reset(),
            _ => {}
        }
    }
}

impl Plugin for TumericHybrid {
    const NAME: &'static str = "Tumeric Hybrid";
    const VENDOR: &'static str = "Tumeric";
    const URL: &'static str = "";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout {
        main_input_channels: None,
        main_output_channels: NonZeroU32::new(2),
        ..AudioIOLayout::const_default()
    }];

    const MIDI_INPUT: MidiConfig = MidiConfig::MidiCCs;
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
        _context: &mut impl InitContext<Self>,
    ) -> bool {
        self.synth = Synth::new(buffer_config.sample_rate);
        self.synth.set_patch(&self.params.patch());
        true
    }

    fn reset(&mut self) {
        self.synth.reset();
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        // With sample-accurate automation nih-plug splits the buffer at parameter changes, so
        // the patch is constant within this call.
        self.synth.set_patch(&self.params.patch());
        if let Some(tempo) = context.transport().tempo {
            self.synth.set_tempo(tempo as f32);
        }

        render_between_events(
            self,
            buffer,
            context,
            Self::handle_event,
            |plugin, left, right| plugin.synth.render(left, right),
        );

        if self.synth.active_voices() > 0 {
            ProcessStatus::KeepAlive
        } else {
            ProcessStatus::Normal
        }
    }
}

impl ClapPlugin for TumericHybrid {
    const CLAP_ID: &'static str = "tumeric-quest.hybrid";
    const CLAP_DESCRIPTION: Option<&'static str> = Some(
        "Three-oscillator subtractive and FM synth: unison oscillators, FM modulators, three filters with drive and filter FM",
    );
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[
        ClapFeature::Instrument,
        ClapFeature::Synthesizer,
        ClapFeature::Stereo,
    ];
}

#[cfg(feature = "vst3")]
impl Vst3Plugin for TumericHybrid {
    const VST3_CLASS_ID: [u8; 16] = plugin_ui::vst3::class_id(Self::CLAP_ID);
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[
        Vst3SubCategory::Instrument,
        Vst3SubCategory::Synth,
        Vst3SubCategory::Stereo,
    ];
}

nih_export_clap!(TumericHybrid);
#[cfg(feature = "vst3")]
nih_export_vst3!(TumericHybrid);

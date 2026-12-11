//! Tumeric Chip: the CLAP wrapper and editor around `chip_core`. It maps parameters to a
//! `Patch` and feeds note events to the synth at their exact sample.

pub mod editor;
pub mod params;
pub mod pedal;
pub mod presets;

use std::sync::Arc;

use chip_core::Synth;
use nih_plug::prelude::*;
use plugin_ui::events::{ALL_NOTES_OFF, ALL_SOUND_OFF, SUSTAIN_PEDAL, render_between_events};

pub use params::ChipParams;
use pedal::SustainPedal;

pub struct TumericChip {
    params: Arc<ChipParams>,
    synth: Synth,
    pedal: SustainPedal,
}

impl Default for TumericChip {
    fn default() -> Self {
        Self {
            params: Arc::new(ChipParams::default()),
            synth: Synth::new(44_100.0),
            pedal: SustainPedal::default(),
        }
    }
}

impl TumericChip {
    fn handle_event(&mut self, event: NoteEvent<()>) {
        match event {
            NoteEvent::NoteOn { note, velocity, .. } => {
                self.pedal.press(note);
                self.synth.note_on(note, velocity);
            }
            NoteEvent::NoteOff { note, .. } => {
                if self.pedal.lift(note) {
                    self.synth.note_off(note);
                }
            }
            NoteEvent::Choke { note, .. } => {
                self.pedal.press(note);
                self.synth.note_off(note);
            }
            NoteEvent::MidiCC {
                cc: SUSTAIN_PEDAL,
                value,
                ..
            } => {
                let synth = &mut self.synth;
                self.pedal.set(value >= 0.5, |key| synth.note_off(key));
            }
            NoteEvent::MidiPitchBend { value, .. } => self.synth.pitch_bend(value * 2.0 - 1.0),
            NoteEvent::MidiCC {
                cc: ALL_NOTES_OFF, ..
            } => {
                // Everything is released; the pedal has nothing left to hold.
                self.pedal.forget();
                self.synth.release_all();
            }
            NoteEvent::MidiCC {
                cc: ALL_SOUND_OFF, ..
            } => {
                self.pedal.reset();
                self.synth.reset();
            }
            _ => {}
        }
    }
}

impl Plugin for TumericChip {
    const NAME: &'static str = "Tumeric Chip";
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
        context: &mut impl InitContext<Self>,
    ) -> bool {
        // Allocates the decimator, so it happens here rather than in `process`.
        self.synth = Synth::new(buffer_config.sample_rate);
        self.synth.set_patch(&self.params.patch());
        context.set_latency_samples(self.synth.latency_samples());
        true
    }

    fn reset(&mut self) {
        self.pedal.reset();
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

impl ClapPlugin for TumericChip {
    const CLAP_ID: &'static str = "tumeric-quest.chip";
    const CLAP_DESCRIPTION: Option<&'static str> = Some(
        "C64 SID-style synth: three oscillators per voice, the SID's filter in 6581 and 8580 \
         flavours, arpeggios and the C64 player tricks",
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
impl Vst3Plugin for TumericChip {
    const VST3_CLASS_ID: [u8; 16] = plugin_ui::vst3::class_id(Self::CLAP_ID);
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[
        Vst3SubCategory::Instrument,
        Vst3SubCategory::Synth,
        Vst3SubCategory::Stereo,
    ];
}

nih_export_clap!(TumericChip);
#[cfg(feature = "vst3")]
nih_export_vst3!(TumericChip);

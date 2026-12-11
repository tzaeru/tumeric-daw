//! Tumeric Vox: the CLAP wrapper and editor around `vox_core`. It maps parameters to a
//! `Patch`, hands the custom word to the synth, and feeds note events to it at their exact
//! sample.

mod custom_word;
pub mod editor;
pub mod params;
pub mod presets;

use std::sync::Arc;

use nih_plug::prelude::*;
use plugin_ui::events::{ALL_NOTES_OFF, ALL_SOUND_OFF, render_between_events};
use vox_core::Synth;

pub use custom_word::CustomWord;
pub use params::VoxParams;
/// The DSP, for tools that render presets without a host.
pub use vox_core;

pub struct TumericVox {
    params: Arc<VoxParams>,
    synth: Synth,
    /// The custom word's generation the synth was given.
    custom_generation: u64,
}

impl Default for TumericVox {
    fn default() -> Self {
        Self::with_params(VoxParams::default())
    }
}

impl TumericVox {
    fn with_params(params: VoxParams) -> Self {
        Self {
            params: Arc::new(params),
            synth: Synth::new(44_100.0),
            custom_generation: 0,
        }
    }

    /// Gives the synth a custom word typed or restored since the last block. Never waits.
    fn sync_custom_word(&mut self) {
        let seen = self.custom_generation;
        if let Some((generation, utterance)) = self.params.custom_word.changed_since(seen) {
            self.synth.set_custom_word(&utterance);
            self.custom_generation = generation;
        }
    }

    fn handle_event(&mut self, event: NoteEvent<()>) {
        match event {
            NoteEvent::NoteOn { note, velocity, .. } => self.synth.note_on(note, velocity),
            NoteEvent::NoteOff { note, .. } => self.synth.note_off(note),
            NoteEvent::Choke { note, .. } => self.synth.choke(note),
            NoteEvent::MidiPitchBend { value, .. } => self.synth.pitch_bend(value * 2.0 - 1.0),
            NoteEvent::MidiCC {
                cc: ALL_NOTES_OFF, ..
            } => self.synth.release_all(),
            NoteEvent::MidiCC {
                cc: ALL_SOUND_OFF, ..
            } => self.synth.reset(),
            _ => {}
        }
    }
}

impl Plugin for TumericVox {
    const NAME: &'static str = "Tumeric Vox";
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
        // Allocates the voices, so it happens here rather than in `process`.
        self.synth = Synth::new(buffer_config.sample_rate);
        self.synth.set_patch(&self.params.patch());
        let (generation, utterance) = self.params.custom_word.current();
        self.synth.set_custom_word(&utterance);
        self.custom_generation = generation;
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
        self.sync_custom_word();

        render_between_events(
            self,
            buffer,
            context,
            Self::handle_event,
            |plugin, left, right| plugin.synth.render(left, right),
        );

        if self.synth.is_idle() {
            ProcessStatus::Normal
        } else {
            ProcessStatus::KeepAlive
        }
    }
}

impl ClapPlugin for TumericVox {
    const CLAP_ID: &'static str = "tumeric-quest.vox";
    const CLAP_DESCRIPTION: Option<&'static str> = Some(
        "A formant voice that says short things, \"oi\", \"hmm\", \"oh?\", \"moi!\": sliders for \
         gender, depth, age and mood over a source-filter voice, built-in interjections and \
         words typed in a simple spelling",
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
impl Vst3Plugin for TumericVox {
    const VST3_CLASS_ID: [u8; 16] = plugin_ui::vst3::class_id(Self::CLAP_ID);
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[
        Vst3SubCategory::Instrument,
        Vst3SubCategory::Synth,
        Vst3SubCategory::Stereo,
    ];
}

nih_export_clap!(TumericVox);
#[cfg(feature = "vst3")]
nih_export_vst3!(TumericVox);

#[cfg(test)]
mod tests {
    use vox_core::{Patch, Word};

    use super::*;

    /// How loud the plugin's synth is over the next half second after a note.
    fn says(plugin: &mut TumericVox) -> f32 {
        plugin.synth.reset();
        plugin.synth.set_patch(&plugin.params.patch());
        plugin.sync_custom_word();
        plugin.synth.note_on(60, 0.8);
        let (mut left, mut right) = (vec![0.0; 24_000], vec![0.0; 24_000]);
        plugin.synth.render(&mut left, &mut right);
        analysis::peak(&left)
    }

    /// Text typed in the editor, and text a host restores with the plugin's state, reach the
    /// synth before the next block.
    #[test]
    fn the_custom_text_reaches_the_synth_typed_and_restored() {
        let mut patch = Patch::default();
        patch.speech.word = Word::Custom;
        let mut plugin = TumericVox::with_params(VoxParams::with_defaults(&patch));
        assert_eq!(says(&mut plugin), 0.0, "nothing typed yet");

        plugin.params.custom_word.set_text("moi!");
        assert!(says(&mut plugin) > 0.05, "typed");

        let restore = |params: &VoxParams, text: &str| {
            let fields = [("custom-word".to_owned(), format!("{text:?}"))].into();
            params.deserialize_fields(&fields);
        };
        restore(&plugin.params, "");
        assert_eq!(says(&mut plugin), 0.0, "an empty text restored");
        restore(&plugin.params, "aHAA!");
        assert_eq!(plugin.params.custom_word.text(), "aHAA!");
        assert!(says(&mut plugin) > 0.05, "restored");
        let saved = plugin.params.serialize_fields();
        assert_eq!(saved["custom-word"], r#""aHAA!""#);
    }
}

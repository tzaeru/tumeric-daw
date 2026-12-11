//! Tumeric Sampler: the nih-plug CLAP wrapper and editor around `sampler-core`.
//!
//! The kit lives in the persisted `kit` field. Activation loads the kit's files on the spot, so
//! they are ready for the first block. Editor changes, and states loaded while active, load on
//! the loader thread and reach the audio thread through the kit mailbox.
//!
//! The host's song is not told about kit edits: nih-plug (at the pinned revision) never calls
//! the CLAP host's `mark_dirty` and offers no other way to; the host has to compare states.

pub mod editor;
mod params;
mod shared;

use std::sync::Arc;

use nih_plug::prelude::*;
use plugin_ui::events::{ALL_NOTES_OFF, ALL_SOUND_OFF, render_between_events};
use sampler_core::{Playback, Sampler};

pub use params::SamplerParams;
pub use shared::Shared;

pub struct TumericSampler {
    params: Arc<SamplerParams>,
    shared: Arc<Shared>,
    sampler: Sampler,
    /// The host's sample rate while the plugin is active.
    active_rate: Option<f32>,
}

impl Default for TumericSampler {
    fn default() -> Self {
        Self {
            params: Arc::new(SamplerParams::default()),
            shared: Arc::new(Shared::default()),
            sampler: Sampler::new(48_000.0),
            active_rate: None,
        }
    }
}

impl TumericSampler {
    /// Tells the loader how fast samples may play, for their band-limited copies. Two atomic
    /// stores: fine on the audio thread.
    fn publish_playback(&self, host_rate: f32) {
        self.shared.loader.set_playback(Playback {
            host_rate,
            global_tune: self.params.tune.value(),
        });
    }

    fn handle_event(&mut self, event: NoteEvent<()>) {
        match event {
            NoteEvent::NoteOn { note, velocity, .. } => self.sampler.note_on(note, velocity),
            NoteEvent::NoteOff { note, .. } => self.sampler.note_off(note),
            NoteEvent::Choke { note, .. } => self.sampler.choke_key(note),
            NoteEvent::MidiCC {
                cc: ALL_SOUND_OFF, ..
            } => self.sampler.reset(),
            NoteEvent::MidiCC {
                cc: ALL_NOTES_OFF, ..
            } => self.sampler.release_all(),
            _ => {}
        }
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.sampler.render(left, right);
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let gain = util::db_to_gain_fast(self.params.volume.smoothed.next());
            *l *= gain;
            *r *= gain;
        }
    }
}

impl Plugin for TumericSampler {
    const NAME: &'static str = "Tumeric Sampler";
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
        editor::create(self.params.clone(), self.shared.clone())
    }

    fn initialize(
        &mut self,
        _audio_io_layout: &AudioIOLayout,
        buffer_config: &BufferConfig,
        _context: &mut impl InitContext<Self>,
    ) -> bool {
        let rate = buffer_config.sample_rate;
        self.publish_playback(rate);
        if self.active_rate == Some(rate) {
            // A state loaded while active. nih-plug calls this under the lock `process` takes
            // (for a state set from the GUI even on the audio thread), so the files load in the
            // background and arrive through the mailbox; an unchanged kit does not load at all.
            self.shared.request_load(&self.params);
        } else {
            // Activating: the samples are ready before the first block.
            self.sampler.set_sample_rate(rate);
            let loaded = self.shared.load(&self.params);
            drop(self.sampler.replace_kit(loaded));
            self.active_rate = Some(rate);
        }
        true
    }

    fn deactivate(&mut self) {
        self.active_rate = None;
    }

    fn reset(&mut self) {
        self.sampler.reset();
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        self.sampler.sync_kit(self.shared.mailbox());
        self.sampler.set_tune(self.params.tune.value());
        if let Some(rate) = self.active_rate {
            self.publish_playback(rate);
        }
        self.sampler.set_tempo(context.transport().tempo);
        let sampler = &mut self.sampler;
        self.shared.audition.take(|key, velocity| match velocity {
            Some(velocity) => sampler.note_on(key, velocity),
            None => sampler.note_off(key),
        });

        render_between_events(self, buffer, context, Self::handle_event, Self::render);

        // An open editor may audition at any moment, through the shared keys rather than host
        // events, so a host must not put the plugin to sleep for being quiet.
        if self.sampler.active_voices() > 0 || self.params.editor_state.is_open() {
            ProcessStatus::KeepAlive
        } else {
            ProcessStatus::Normal
        }
    }
}

impl ClapPlugin for TumericSampler {
    const CLAP_ID: &'static str = sampler_core::state::PLUGIN_ID;
    const CLAP_DESCRIPTION: Option<&'static str> =
        Some("Multi-zone sampler: drum kits, one-shots and tempo-following audio clips");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[
        ClapFeature::Instrument,
        ClapFeature::Sampler,
        ClapFeature::Stereo,
    ];
}

nih_export_clap!(TumericSampler);

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use sampler_core::Zone;

    use super::*;

    struct NoContext;

    impl InitContext<TumericSampler> for NoContext {
        fn plugin_api(&self) -> PluginApi {
            PluginApi::Clap
        }
        fn execute(&self, _task: ()) {}
        fn set_latency_samples(&self, _samples: u32) {}
        fn set_current_voice_capacity(&self, _capacity: u32) {}
    }

    fn initialize(plugin: &mut TumericSampler) {
        let config = BufferConfig {
            sample_rate: 48_000.0,
            min_buffer_size: None,
            max_buffer_size: 512,
            process_mode: ProcessMode::Realtime,
        };
        let layout = TumericSampler::AUDIO_IO_LAYOUTS[0];
        assert!(plugin.initialize(&layout, &config, &mut NoContext));
    }

    /// A sample file from `sampler-core`'s test fixtures.
    pub(crate) fn fixture(name: &str) -> String {
        format!(
            "{}/../sampler-core/tests/fixtures/{name}",
            env!("CARGO_MANIFEST_DIR")
        )
    }

    fn zone(name: &str, key: u8) -> Zone {
        Zone {
            file: fixture(name),
            key_lo: key,
            key_hi: key,
            root: key,
            ..Zone::default()
        }
    }

    /// nih-plug re-initialises the plugin after a state load under the lock that `process`
    /// takes, so while active the files must load elsewhere and arrive through the mailbox.
    /// Nothing outlives the plugin: the loader thread holds nothing of what the plugin shares.
    #[test]
    fn a_state_loaded_while_active_loads_in_the_background() {
        let mut plugin = TumericSampler::default();
        plugin
            .params
            .edit_kit(|kit| kit.zones = vec![zone("tone.wav", 36)]);
        initialize(&mut plugin);
        assert!(
            plugin.sampler.kit().sample_of(0).is_some(),
            "the first activation loads before the first block"
        );

        plugin
            .params
            .edit_kit(|kit| kit.zones.push(zone("stereo.flac", 38)));
        initialize(&mut plugin);
        assert_eq!(
            plugin.sampler.kit().zones.len(),
            1,
            "not loaded on the spot"
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        while plugin.sampler.kit().zones.len() < 2 {
            assert!(Instant::now() < deadline, "the new kit never arrived");
            std::thread::sleep(Duration::from_millis(5));
            plugin.sampler.sync_kit(plugin.shared.mailbox());
        }
        assert!(plugin.sampler.kit().sample_of(1).is_some());

        plugin.deactivate();
        plugin.params.edit_kit(|kit| kit.zones.truncate(1));
        initialize(&mut plugin);
        assert_eq!(
            plugin.sampler.kit().zones.len(),
            1,
            "activating again loads on the spot"
        );

        plugin
            .params
            .edit_kit(|kit| kit.zones.push(zone("stereo.flac", 40)));
        plugin.shared.request_load(&plugin.params);
        let shared = Arc::downgrade(&plugin.shared);
        drop(plugin);
        assert!(
            shared.upgrade().is_none(),
            "a pending load keeps nothing alive"
        );
    }
}

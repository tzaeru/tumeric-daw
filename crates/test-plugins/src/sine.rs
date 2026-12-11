use crate::editor;
use nih_plug::prelude::*;
use nih_plug_egui::{EguiState, widgets};
use std::f32::consts::TAU;
use std::sync::Arc;

const VOICES: usize = 8;

/// Polyphonic sine instrument without an envelope.
pub struct TestSine {
    params: Arc<SineParams>,
    sample_rate: f32,
    voices: [Voice; VOICES],
    /// Increases with every note on, so the oldest voice can be stolen.
    age: u64,
}

#[derive(Clone, Copy, Default)]
struct Voice {
    key: u8,
    velocity: f32,
    phase: f32,
    started: u64,
    active: bool,
}

#[derive(Params)]
pub struct SineParams {
    #[persist = "editor-state"]
    editor_state: Arc<EguiState>,

    /// Output amplitude for a velocity 1.0 note.
    #[id = "level"]
    pub level: FloatParam,

    /// Pitch offset in semitones.
    #[id = "transpose"]
    pub transpose: IntParam,
}

impl Default for SineParams {
    fn default() -> Self {
        Self {
            editor_state: editor::default_state(),
            level: FloatParam::new("Level", 0.5, FloatRange::Linear { min: 0.0, max: 1.0 }),
            transpose: IntParam::new("Transpose", 0, IntRange::Linear { min: -12, max: 12 })
                .with_unit(" st"),
        }
    }
}

impl Default for TestSine {
    fn default() -> Self {
        Self {
            params: Arc::new(SineParams::default()),
            sample_rate: 48_000.0,
            voices: [Voice::default(); VOICES],
            age: 0,
        }
    }
}

impl TestSine {
    fn note_on(&mut self, key: u8, velocity: f32) {
        self.age += 1;
        let index = self
            .voices
            .iter()
            .position(|v| !v.active)
            .unwrap_or_else(|| {
                (0..VOICES)
                    .min_by_key(|&i| self.voices[i].started)
                    .unwrap_or(0)
            });
        self.voices[index] = Voice {
            key,
            velocity,
            phase: 0.0,
            started: self.age,
            active: true,
        };
    }

    fn note_off(&mut self, key: u8) {
        for voice in self.voices.iter_mut().filter(|v| v.key == key) {
            voice.active = false;
        }
    }

    fn next_sample(&mut self) -> f32 {
        let level = self.params.level.value();
        let transpose = self.params.transpose.value() as f32;
        let mut sum = 0.0;
        for voice in self.voices.iter_mut().filter(|v| v.active) {
            let hz = 440.0 * 2f32.powf((voice.key as f32 - 69.0 + transpose) / 12.0);
            sum += (voice.phase * TAU).sin() * voice.velocity;
            voice.phase = (voice.phase + hz / self.sample_rate).fract();
        }
        sum * level
    }
}

impl Plugin for TestSine {
    const NAME: &'static str = "Test Sine";
    const VENDOR: &'static str = "Tumeric";
    const URL: &'static str = "";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout {
        main_input_channels: None,
        main_output_channels: NonZeroU32::new(2),
        ..AudioIOLayout::const_default()
    }];

    const MIDI_INPUT: MidiConfig = MidiConfig::Basic;
    const SAMPLE_ACCURATE_AUTOMATION: bool = true;

    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn editor(&mut self, _executor: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        editor::create(
            "Test Sine",
            self.params.editor_state.clone(),
            self.params.clone(),
            |ui, setter, params| {
                ui.label("Level");
                ui.add(widgets::ParamSlider::for_param(&params.level, setter));
                ui.label("Transpose");
                ui.add(widgets::ParamSlider::for_param(&params.transpose, setter));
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
        true
    }

    fn reset(&mut self) {
        self.voices = [Voice::default(); VOICES];
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        let mut next_event = context.next_event();
        for (index, frame) in buffer.iter_samples().enumerate() {
            while let Some(event) = next_event {
                if event.timing() > index as u32 {
                    break;
                }
                match event {
                    NoteEvent::NoteOn { note, velocity, .. } => self.note_on(note, velocity),
                    NoteEvent::NoteOff { note, .. } => self.note_off(note),
                    NoteEvent::Choke { note, .. } => self.note_off(note),
                    _ => {}
                }
                next_event = context.next_event();
            }

            let sample = self.next_sample();
            for channel in frame {
                *channel = sample;
            }
        }
        ProcessStatus::Normal
    }
}

impl ClapPlugin for TestSine {
    const CLAP_ID: &'static str = "tumeric.test.sine";
    const CLAP_DESCRIPTION: Option<&'static str> = Some("Polyphonic sine test instrument");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[
        ClapFeature::Instrument,
        ClapFeature::Synthesizer,
        ClapFeature::Stereo,
    ];
}

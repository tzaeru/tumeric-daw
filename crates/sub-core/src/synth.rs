//! The synth: voices and controls behind a small note-and-render API, then the EQ, the level
//! and the speaker check on the summed output.

use fm_core::parts::{Voices, ramp};
use fx_core::effect::{StereoEffect, Transport};
use fx_core::eq::{Eq, EqSettings};
use fx_core::smoothing::Smoother;
use fx_core::svf::{FilterMode, MultiCoefficients, MultiFilter, Slope};

use crate::controls::Controls;
use crate::limits;
use crate::patch::{EqPatch, Patch};
use crate::voice::Voice;

pub use fm_core::MAX_VOICES;

pub struct Synth {
    sample_rate: f32,
    controls: Controls,
    voices: Voices<Voice>,
    /// After `new` or `reset` the next patch is applied without gliding.
    snap_next_patch: bool,
    eq: Eq,
    speaker_check: SpeakerCheck,
}

impl Synth {
    /// Starts with the init patch (`Patch::default()`).
    pub fn new(sample_rate: f32) -> Self {
        let patch = Patch::default();
        let mut eq = Eq::new(sample_rate);
        eq.set(&eq_settings(&patch.eq));
        Self {
            sample_rate,
            controls: Controls::new(&patch, sample_rate),
            voices: Voices::new(Voice::new(sample_rate)),
            snap_next_patch: true,
            eq,
            speaker_check: SpeakerCheck::new(patch.phantom.speaker_hz, sample_rate),
        }
    }

    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    /// Silences every voice at once.
    pub fn reset(&mut self) {
        self.voices.reset();
        self.controls.set_pitch_bend(0.0);
        self.eq.reset();
        self.speaker_check.clear();
        self.snap_next_patch = true;
    }

    /// Continuous values glide to the new patch; switches (waves, curves, slopes, targets,
    /// modes) take effect at once. Changing the voice mode releases every note.
    pub fn set_patch(&mut self, patch: &Patch) {
        let patch = patch.sanitized();
        let snap = std::mem::take(&mut self.snap_next_patch);
        self.voices
            .set_mode(patch.voice.mode, patch.voice.glide * self.sample_rate);
        self.controls.apply(&patch, snap);
        self.eq.set(&eq_settings(&patch.eq));
        self.speaker_check.tune(patch.phantom.speaker_hz);
    }

    /// Host tempo for tempo-synced LFOs.
    pub fn set_tempo(&mut self, bpm: f32) {
        if bpm.is_finite() {
            self.controls.set_tempo(bpm);
        }
    }

    /// Plays the output through a small speaker: a 24 dB high-pass at Phantom's speaker
    /// frequency, faded in and out. For listening only; it is not part of the patch, so it is
    /// never saved with a song or a preset.
    pub fn set_speaker_check(&mut self, on: bool) {
        self.speaker_check.set(on);
    }

    /// `velocity` is 0..1; 0 releases the key like MIDI.
    pub fn note_on(&mut self, key: u8, velocity: f32) {
        self.voices.note_on(key, velocity);
    }

    pub fn note_off(&mut self, key: u8) {
        self.voices.note_off(key);
    }

    /// The sustain pedal (MIDI CC 64): while down, released keys keep sounding.
    pub fn sustain_pedal(&mut self, down: bool) {
        self.voices.sustain_pedal(down);
    }

    pub fn release_all(&mut self) {
        self.voices.release_all();
    }

    /// `amount` is -1..1 of the patch's bend range.
    pub fn pitch_bend(&mut self, amount: f32) {
        let amount = if amount.is_nan() { 0.0 } else { amount };
        self.controls.set_pitch_bend(amount);
    }

    pub fn active_voices(&self) -> usize {
        self.voices.active_count()
    }

    /// Overwrites both buffers; renders as many samples as the shorter one holds.
    pub fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let frames = left.len().min(right.len());
        let (left, right) = (&mut left[..frames], &mut right[..frames]);
        for (left, right) in left.iter_mut().zip(right.iter_mut()) {
            self.controls.advance();
            let mut sum = [0.0f32; 2];
            for voice in self.voices.active_mut() {
                voice.render(&self.controls, &mut sum);
            }
            let level = self.controls.level.value();
            *left = sum[0] * level;
            *right = sum[1] * level;
        }
        self.eq.process(left, right, &Transport::default());
        self.speaker_check.process(left, right);
        for voice in self.voices.active_mut() {
            voice.finish_if_silent();
        }
    }
}

fn eq_settings(eq: &EqPatch) -> EqSettings {
    EqSettings {
        low_hz: eq.low_hz,
        low_db: eq.low_db,
        mid_hz: eq.mid_hz,
        mid_db: eq.mid_db,
        mid_q: limits::EQ_MID_Q,
        high_hz: eq.high_hz,
        high_db: eq.high_db,
        ..EqSettings::default()
    }
}

/// A small speaker's bass roll-off, for listening.
struct SpeakerCheck {
    mix: Smoother,
    channels: [MultiFilter; 2],
    coefficients: MultiCoefficients,
    tuned_hz: f32,
    sample_rate: f32,
}

impl SpeakerCheck {
    fn new(speaker_hz: f32, sample_rate: f32) -> Self {
        Self {
            mix: ramp(0.0, sample_rate),
            channels: [MultiFilter::default(); 2],
            coefficients: Self::coefficients(speaker_hz, sample_rate),
            tuned_hz: speaker_hz,
            sample_rate,
        }
    }

    fn coefficients(speaker_hz: f32, sample_rate: f32) -> MultiCoefficients {
        MultiCoefficients::new(
            FilterMode::HighPass,
            Slope::Db24,
            speaker_hz,
            0.0,
            sample_rate,
        )
    }

    fn set(&mut self, on: bool) {
        self.mix.set_target(if on { 1.0 } else { 0.0 });
    }

    fn tune(&mut self, speaker_hz: f32) {
        if speaker_hz != self.tuned_hz {
            self.tuned_hz = speaker_hz;
            self.coefficients = Self::coefficients(speaker_hz, self.sample_rate);
        }
    }

    fn clear(&mut self) {
        self.channels = [MultiFilter::default(); 2];
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if self.mix.value() == 0.0 && self.mix.target() == 0.0 {
            return;
        }
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let mix = self.mix.next();
            for (sample, filter) in [l, r].into_iter().zip(&mut self.channels) {
                let filtered = filter.process(*sample, &self.coefficients);
                *sample += mix * (filtered - *sample);
            }
        }
        if self.mix.value() == 0.0 {
            self.clear();
        }
    }
}

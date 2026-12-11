//! The synth: voices and controls behind a small note-and-render API.

use fm_core::parts::Voices;

use crate::controls::Controls;
use crate::patch::Patch;
use crate::voice::Voice;

pub use fm_core::MAX_VOICES;

pub struct Synth {
    sample_rate: f32,
    controls: Controls,
    voices: Voices<Voice>,
    /// After `new` or `reset` the next patch is applied without gliding.
    snap_next_patch: bool,
}

impl Synth {
    /// Starts with the init patch (`Patch::default()`).
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            controls: Controls::new(&Patch::default(), sample_rate),
            voices: Voices::new(Voice::new(sample_rate)),
            snap_next_patch: true,
        }
    }

    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    /// Silences every voice at once.
    pub fn reset(&mut self) {
        self.voices.reset();
        self.controls.set_pitch_bend(0.0);
        self.snap_next_patch = true;
    }

    /// Continuous values glide to the new patch; switches (waveforms, modes, sources, routes)
    /// take effect at once. Changing the voice mode releases every note.
    pub fn set_patch(&mut self, patch: &Patch) {
        let patch = patch.sanitized();
        let snap = std::mem::take(&mut self.snap_next_patch);
        self.voices
            .set_mode(patch.voice.mode, patch.voice.glide * self.sample_rate);
        self.controls.apply(&patch, snap);
    }

    /// Host tempo for a tempo-synced LFO.
    pub fn set_tempo(&mut self, bpm: f32) {
        if bpm.is_finite() {
            self.controls.set_tempo(bpm);
        }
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

    /// `amount` is -1..1, mapped to ±2 semitones. It bends ratio-mode operators, and the
    /// filters' ratio-mode cutoffs with them.
    pub fn pitch_bend(&mut self, amount: f32) {
        let amount = if amount.is_nan() { 0.0 } else { amount };
        self.controls.set_pitch_bend(amount);
    }

    pub fn active_voices(&self) -> usize {
        self.voices.active_count()
    }

    /// Overwrites both buffers; renders as many samples as the shorter one holds.
    pub fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (left, right) in left.iter_mut().zip(right.iter_mut()) {
            self.controls.advance();
            let mut sum = [0.0f32; 2];
            for voice in self.voices.active_mut() {
                voice.render(&self.controls, &mut sum);
            }
            let gain = self.controls.master_gain.value();
            *left = sum[0] * gain;
            *right = sum[1] * gain;
        }
        for voice in self.voices.active_mut() {
            voice.finish_if_silent();
        }
    }
}

//! The synth: voices, controls and the Vintage converter behind a small note-and-render API.

use std::sync::Arc;

use fm_core::parts::KeyStack;

use crate::allocator::{Allocation, allocate};
use crate::controls::Controls;
use crate::limits;
use crate::patch::{Patch, VoiceMode};
use crate::pcm::PcmSet;
use crate::vintage::Vintage;
use crate::voice::Voice;

pub const MAX_VOICES: usize = 16;

pub struct Synth {
    pcm: Arc<PcmSet>,
    controls: Controls,
    voices: [Voice; MAX_VOICES],
    /// Keys held in Legato, oldest first.
    held_keys: KeyStack,
    sustain_pedal: bool,
    /// Counts note-ons: voice age for stealing.
    note_count: u64,
    vintage: Vintage,
    /// After `new` or `reset` the next patch is applied without gliding.
    snap_next_patch: bool,
}

impl Synth {
    /// Starts with the init patch and the process's shared PCM set, which is generated on the
    /// first call. Create synths outside the audio thread.
    pub fn new(sample_rate: f32) -> Self {
        Self {
            pcm: PcmSet::shared(),
            controls: Controls::new(&Patch::default(), sample_rate),
            voices: [Voice::new(sample_rate); MAX_VOICES],
            held_keys: KeyStack::default(),
            sustain_pedal: false,
            note_count: 0,
            vintage: Vintage::new(sample_rate),
            snap_next_patch: true,
        }
    }

    /// Silences every voice at once.
    pub fn reset(&mut self) {
        self.voices.iter_mut().for_each(Voice::deactivate);
        self.held_keys = KeyStack::default();
        self.sustain_pedal = false;
        self.controls.common.set_bend(0.0);
        self.vintage = Vintage::new(self.controls.sample_rate);
        self.snap_next_patch = true;
    }

    /// Continuous values glide to the new patch; switches fade and choices crossfade.
    /// Changing the voice mode releases every note.
    pub fn set_patch(&mut self, patch: &Patch) {
        let patch = patch.sanitized();
        let snap = std::mem::take(&mut self.snap_next_patch);
        if patch.common.mode != self.controls.common.mode {
            self.release_all();
        }
        self.controls.apply(&patch, snap);
        self.vintage.set_amount(patch.common.vintage, snap);
    }

    /// `velocity` is 0..1; 0 releases the key like MIDI.
    pub fn note_on(&mut self, key: u8, velocity: f32) {
        if velocity.is_nan() || velocity <= 0.0 {
            self.note_off(key);
            return;
        }
        let key = key.min(127);
        let velocity = velocity.min(1.0);
        self.note_count = self.note_count.wrapping_add(1);
        let age = self.note_count;
        let (controls, pcm) = (&self.controls, &*self.pcm);
        match controls.common.mode {
            VoiceMode::Poly => match allocate(&self.voices, key, controls) {
                Allocation::Fresh(index) => {
                    self.voices[index].start(controls, pcm, key, velocity, age)
                }
                Allocation::Retrigger(index) => {
                    self.voices[index].retrigger(controls, pcm, key, velocity, age)
                }
            },
            VoiceMode::Legato => {
                self.held_keys.press(key);
                let glide = controls.common.portamento_samples;
                let voice = &mut self.voices[0];
                if !voice.is_active() {
                    voice.start(controls, pcm, key, velocity, age);
                } else if voice.is_held() {
                    voice.legato(key, glide);
                } else {
                    voice.retrigger(controls, pcm, key, velocity, age);
                }
            }
        }
    }

    pub fn note_off(&mut self, key: u8) {
        match self.controls.common.mode {
            VoiceMode::Poly => {
                let pedal = self.sustain_pedal;
                for voice in &mut self.voices {
                    if voice.is_held() && !voice.is_sustained() && voice.key() == key {
                        if pedal {
                            voice.sustain();
                        } else {
                            voice.release();
                        }
                    }
                }
            }
            VoiceMode::Legato if self.sustain_pedal => self.held_keys.sustain(key),
            VoiceMode::Legato => {
                self.held_keys.lift(key);
                self.follow_held_keys();
            }
        }
    }

    /// The sustain pedal (MIDI CC 64): while down, released keys keep sounding.
    pub fn sustain_pedal(&mut self, down: bool) {
        self.sustain_pedal = down;
        if down {
            return;
        }
        match self.controls.common.mode {
            VoiceMode::Poly => {
                for voice in &mut self.voices {
                    if voice.is_sustained() {
                        voice.release();
                    }
                }
            }
            VoiceMode::Legato => {
                self.held_keys.lift_sustained();
                self.follow_held_keys();
            }
        }
    }

    /// Legato: after a key goes up, glide back to the newest key still held, or release.
    fn follow_held_keys(&mut self) {
        let voice = &mut self.voices[0];
        if !voice.is_held() || self.held_keys.contains(voice.key()) {
            return;
        }
        match self.held_keys.newest() {
            Some(key) => voice.legato(key, self.controls.common.portamento_samples),
            None => voice.release(),
        }
    }

    pub fn release_all(&mut self) {
        for voice in &mut self.voices {
            if voice.is_held() {
                voice.release();
            }
        }
        self.held_keys = KeyStack::default();
    }

    /// The host's tempo, for a synced LFO.
    pub fn set_tempo(&mut self, bpm: f32) {
        self.controls.common.set_tempo(bpm);
    }

    /// `amount` is -1..1, mapped to ±2 semitones on every partial.
    pub fn pitch_bend(&mut self, amount: f32) {
        let amount = if amount.is_nan() { 0.0 } else { amount };
        let semitones = amount.clamp(-1.0, 1.0) * limits::PITCH_BEND_SEMITONES;
        self.controls.common.set_bend(semitones);
    }

    pub fn active_voices(&self) -> usize {
        self.voices.iter().filter(|v| v.is_active()).count()
    }

    /// Overwrites both buffers; renders as many samples as the shorter one holds.
    pub fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        if self.voices.iter().all(|v| !v.is_active()) && self.vintage.is_quiet() {
            // Nothing sounds and nothing is left in the converter: silence, without the work.
            for (left, right) in left.iter_mut().zip(right.iter_mut()) {
                *left = 0.0;
                *right = 0.0;
            }
            self.controls.settle();
            return;
        }
        for (left, right) in left.iter_mut().zip(right.iter_mut()) {
            self.controls.advance();
            let mut frame = [0.0f32; 2];
            for voice in self.voices.iter_mut().filter(|v| v.is_active()) {
                voice.render(&self.controls, &self.pcm, &mut frame);
            }
            let volume = self.controls.common.volume.value();
            [*left, *right] = self.vintage.process(frame.map(|sample| sample * volume));
        }
        for voice in &mut self.voices {
            if voice.is_active() {
                voice.finish_if_silent(&self.controls);
            }
        }
    }
}

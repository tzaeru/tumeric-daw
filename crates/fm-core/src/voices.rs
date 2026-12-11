//! Note handling shared by the synths: the note each voice plays, and the voices of a synth
//! with poly allocation, mono and legato over the held keys, and the sustain pedal.

use fx_core::smoothing::Smoother;

use crate::allocator::{Allocation, allocate};
use crate::glide::Glide;
use crate::key_stack::KeyStack;
use crate::patch::VoiceMode;

pub const MAX_VOICES: usize = 16;

/// Velocity changes glide this fast when a sounding voice is retriggered.
const VELOCITY_GLIDE_MS: f32 = 3.0;

/// A voice's note: its key and the glide there, its velocity, and whether it is held.
#[derive(Clone, Copy, Debug)]
pub struct Note {
    key: u8,
    /// The key's frequency; while gliding the pitch comes from `glide` instead.
    key_hz: f32,
    glide: Glide,
    active: bool,
    /// Held by its key or by the sustain pedal.
    held: bool,
    /// Held only by the sustain pedal.
    sustained: bool,
    /// When the voice was last (re)triggered, for stealing the oldest.
    age: u64,
    velocity: Smoother,
}

impl Note {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            key: 0,
            key_hz: 0.0,
            glide: Glide::default(),
            active: false,
            held: false,
            sustained: false,
            age: 0,
            velocity: Smoother::new(0.0, sample_rate).with_time(VELOCITY_GLIDE_MS, sample_rate),
        }
    }

    /// A note from silence: the pitch and the velocity are there at once.
    pub fn start(&mut self, key: u8, velocity: f32, age: u64) {
        self.trigger(key, age);
        self.glide.snap(key);
        self.velocity.snap(velocity);
    }

    /// A note on a sounding voice: the velocity glides, and the pitch jumps unless
    /// `glide_samples` > 0.
    pub fn retrigger(&mut self, key: u8, velocity: f32, age: u64, glide_samples: f32) {
        self.trigger(key, age);
        self.glide.to(key, glide_samples);
        self.velocity.set_target(velocity);
    }

    fn legato(&mut self, key: u8, glide_samples: f32) {
        self.hold(key);
        self.glide.to(key, glide_samples);
    }

    fn trigger(&mut self, key: u8, age: u64) {
        self.hold(key);
        self.active = true;
        self.age = age;
    }

    fn hold(&mut self, key: u8) {
        self.key = key;
        self.key_hz = key_hz(key as f32);
        self.held = true;
        self.sustained = false;
    }

    pub fn release(&mut self) {
        self.held = false;
        self.sustained = false;
    }

    pub fn deactivate(&mut self) {
        self.active = false;
        self.release();
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn is_held(&self) -> bool {
        self.held
    }

    pub fn key(&self) -> u8 {
        self.key
    }

    pub(crate) fn age(&self) -> u64 {
        self.age
    }

    /// Advances the velocity glide and returns the velocity.
    pub fn next_velocity(&mut self) -> f32 {
        self.velocity.next()
    }

    /// Advances the pitch glide and returns the key (fractional while gliding) and its
    /// frequency.
    pub fn next_pitch(&mut self) -> (f32, f32) {
        match self.glide.next() {
            Some(key) => (key, key_hz(key)),
            None => (self.key as f32, self.key_hz),
        }
    }
}

/// A synth's voice, as note handling drives it.
pub trait PlayingVoice: Copy {
    fn note(&self) -> &Note;
    fn note_mut(&mut self) -> &mut Note;
    /// Its current level, to steal the quietest released voice.
    fn loudness(&self) -> f32;
    /// Starts a note from silence. `age` counts note-ons, so it also seeds the voice's noise.
    fn start(&mut self, key: u8, velocity: f32, age: u64);
    /// Starts a note on a sounding voice without a click: the envelopes restart from where
    /// they are and the oscillators keep running.
    fn retrigger(&mut self, key: u8, velocity: f32, age: u64, glide_samples: f32);
    fn release(&mut self);
}

/// A synth's voices and the note handling that drives them.
pub struct Voices<V> {
    voices: [V; MAX_VOICES],
    mode: VoiceMode,
    glide_samples: f32,
    /// Keys held down in mono and legato modes, oldest first.
    held_keys: KeyStack,
    sustain_pedal: bool,
    /// Counts note-ons: voice age for stealing, and seeds.
    note_count: u64,
}

impl<V: PlayingVoice> Voices<V> {
    /// Every voice a copy of `voice`, in poly mode.
    pub fn new(voice: V) -> Self {
        Self {
            voices: [voice; MAX_VOICES],
            mode: VoiceMode::Poly,
            glide_samples: 0.0,
            held_keys: KeyStack::default(),
            sustain_pedal: false,
            note_count: 0,
        }
    }

    /// Changing the mode releases every note.
    pub fn set_mode(&mut self, mode: VoiceMode, glide_samples: f32) {
        if mode != self.mode {
            self.release_all();
        }
        self.mode = mode;
        self.glide_samples = glide_samples;
    }

    /// Silences every voice at once and lets go of the held keys and the pedal.
    pub fn reset(&mut self) {
        for voice in &mut self.voices {
            voice.note_mut().deactivate();
        }
        self.held_keys = KeyStack::default();
        self.sustain_pedal = false;
    }

    /// `velocity` is 0..1; 0 releases the key like MIDI.
    pub fn note_on(&mut self, key: u8, velocity: f32) {
        if velocity.is_nan() || velocity <= 0.0 {
            self.note_off(key);
            return;
        }
        let velocity = velocity.min(1.0);
        self.note_count = self.note_count.wrapping_add(1);
        let age = self.note_count;
        match self.mode {
            VoiceMode::Poly => match allocate(&self.voices, key) {
                Allocation::Fresh(index) => self.voices[index].start(key, velocity, age),
                Allocation::Retrigger(index) => {
                    self.voices[index].retrigger(key, velocity, age, 0.0)
                }
            },
            mode => {
                self.held_keys.press(key);
                let voice = &mut self.voices[0];
                if !voice.note().is_active() {
                    voice.start(key, velocity, age);
                } else if mode == VoiceMode::Legato && voice.note().is_held() {
                    voice.note_mut().legato(key, self.glide_samples);
                } else {
                    voice.retrigger(key, velocity, age, self.glide_samples);
                }
            }
        }
    }

    pub fn note_off(&mut self, key: u8) {
        if self.mode == VoiceMode::Poly {
            let pedal = self.sustain_pedal;
            for voice in &mut self.voices {
                if voice.note().is_held() && voice.note().key() == key {
                    if pedal {
                        voice.note_mut().sustained = true;
                    } else {
                        voice.release();
                    }
                }
            }
        } else if self.sustain_pedal {
            self.held_keys.sustain(key);
        } else {
            self.held_keys.lift(key);
            self.follow_held_keys();
        }
    }

    /// The sustain pedal (MIDI CC 64): while down, released keys keep sounding.
    pub fn sustain_pedal(&mut self, down: bool) {
        self.sustain_pedal = down;
        if down {
            return;
        }
        if self.mode == VoiceMode::Poly {
            for voice in &mut self.voices {
                if voice.note().sustained {
                    voice.release();
                }
            }
        } else {
            self.held_keys.lift_sustained();
            self.follow_held_keys();
        }
    }

    /// Mono and legato: after a key goes up, return to the newest key still held, or release.
    fn follow_held_keys(&mut self) {
        let voice = &mut self.voices[0];
        let note = voice.note();
        if !note.is_held() || self.held_keys.contains(note.key()) {
            return;
        }
        let glide = self.glide_samples;
        match self.held_keys.newest() {
            Some(key) if self.mode == VoiceMode::Legato => voice.note_mut().legato(key, glide),
            Some(key) => {
                self.note_count = self.note_count.wrapping_add(1);
                let velocity = note.velocity.target();
                voice.retrigger(key, velocity, self.note_count, glide);
            }
            None => voice.release(),
        }
    }

    pub fn release_all(&mut self) {
        for voice in &mut self.voices {
            if voice.note().is_held() {
                voice.release();
            }
        }
        self.held_keys = KeyStack::default();
    }

    pub fn active_count(&self) -> usize {
        self.voices.iter().filter(|v| v.note().is_active()).count()
    }

    pub fn active_mut(&mut self) -> impl Iterator<Item = &mut V> {
        self.voices.iter_mut().filter(|v| v.note().is_active())
    }
}

pub fn key_hz(key: f32) -> f32 {
    440.0 * ((key - 69.0) / 12.0).exp2()
}

/// Spreads consecutive seeds, so that neighbouring operators and voices get uncorrelated noise.
pub fn hash_seed(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^ (x >> 16)
}

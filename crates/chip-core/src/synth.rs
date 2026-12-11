//! The synth: voices, play modes, decimation and the output stage behind a small
//! note-and-render API.

use fx_core::one_pole::OnePole;

use crate::controls::Controls;
use crate::decimator::Decimator;
use crate::keys::{Allocation, KeyStack, allocate};
use crate::patch::{Chord, Patch, PlayMode};
use crate::voice::Voice;

pub const MAX_VOICES: usize = 8;
pub const MAX_OVERSAMPLING: usize = 32;
/// The oscillators run at the lowest power-of-two multiple of the host rate that reaches this.
/// See `docs/chip-synth/technical.html` for the measurements behind it.
pub const TARGET_INTERNAL_RATE: f32 = 700_000.0;

/// The DC blocker's corner, below anything musical.
const DC_BLOCK_HZ: f32 = 5.0;

/// The oversampling factor `Synth::new` picks for `sample_rate`.
pub fn oversampling_for(sample_rate: f32) -> usize {
    let mut factor = 1;
    while factor < MAX_OVERSAMPLING && sample_rate * (factor as f32) < TARGET_INTERNAL_RATE {
        factor *= 2;
    }
    factor
}

pub struct Synth {
    controls: Controls,
    voices: [Voice; MAX_VOICES],
    /// Keys held in mono and arpeggio modes.
    keys: KeyStack,
    arpeggio: Arpeggio,
    oversampling: usize,
    /// The voices' direct output at the oscillators' rate...
    direct: [f32; MAX_OVERSAMPLING],
    /// ...and their filters' output at the filter rate.
    filtered: [f32; MAX_OVERSAMPLING],
    decimator: Decimator,
    dc_blocker: OnePole,
    /// Counts note-ons: voice age for stealing, and noise seeds.
    note_count: u64,
    /// After `new` or `reset` the next patch is applied without gliding.
    snap_next_patch: bool,
}

impl Synth {
    /// Starts with the init patch and the oversampling factor for `sample_rate`. Allocates.
    pub fn new(sample_rate: f32) -> Self {
        Self::with_oversampling(sample_rate, oversampling_for(sample_rate))
    }

    /// `oversampling` is rounded up to a power of two, at most `MAX_OVERSAMPLING`.
    pub fn with_oversampling(sample_rate: f32, oversampling: usize) -> Self {
        let oversampling = oversampling.clamp(1, MAX_OVERSAMPLING).next_power_of_two();
        let decimator = Decimator::new(oversampling, sample_rate);
        Self {
            controls: Controls::new(sample_rate, oversampling),
            voices: std::array::from_fn(|_| Voice::new(decimator.filter_input(), sample_rate)),
            keys: KeyStack::default(),
            arpeggio: Arpeggio::default(),
            oversampling,
            direct: [0.0; MAX_OVERSAMPLING],
            filtered: [0.0; MAX_OVERSAMPLING],
            decimator,
            dc_blocker: OnePole::new(DC_BLOCK_HZ, sample_rate),
            note_count: 0,
            snap_next_patch: true,
        }
    }

    pub fn sample_rate(&self) -> f32 {
        self.controls.sample_rate
    }

    /// The decimation filters' delay, in whole host samples.
    pub fn latency_samples(&self) -> u32 {
        self.decimator.latency().round() as u32
    }

    /// Silences every voice and clears the filters at once.
    pub fn reset(&mut self) {
        self.voices.iter_mut().for_each(Voice::deactivate);
        self.keys = KeyStack::default();
        self.arpeggio = Arpeggio::default();
        self.decimator.reset();
        self.dc_blocker.reset();
        self.controls.set_pitch_bend(0.0);
        self.snap_next_patch = true;
    }

    /// Continuous values (levels, cutoff and its modulation depths, volume) glide to the new
    /// patch; everything else takes effect at once. Changing the play mode releases every note.
    pub fn set_patch(&mut self, patch: &Patch) {
        let patch = patch.sanitized();
        let snap = std::mem::take(&mut self.snap_next_patch);
        if patch.play.mode != self.controls.patch.play.mode {
            self.release_all();
        }
        self.controls.apply(&patch, snap);
        // A faster arpeggio takes over now, not after the current (longer) step.
        let step = self.arpeggio_step_samples();
        self.arpeggio.countdown = self.arpeggio.countdown.min(step);
    }

    /// Host tempo for a synced arpeggio.
    pub fn set_tempo(&mut self, bpm: f32) {
        self.controls.set_tempo(bpm);
    }

    /// `amount` is -1..1, mapped to ±2 semitones.
    pub fn pitch_bend(&mut self, amount: f32) {
        self.controls.set_pitch_bend(amount);
    }

    /// `velocity` is 0..1 and scales the level as far as the patch's velocity sensitivity says
    /// (not at all by default, as on the chip); 0 releases the key like MIDI.
    pub fn note_on(&mut self, key: u8, velocity: f32) {
        if velocity.is_nan() || velocity <= 0.0 {
            self.note_off(key);
            return;
        }
        let velocity = velocity.min(1.0);
        let key = key.min(127);
        self.note_count = self.note_count.wrapping_add(1);
        let age = self.note_count;
        match self.controls.patch.play.mode {
            PlayMode::Poly => match allocate(&self.voices, key, &self.controls) {
                Allocation::Fresh(index) => {
                    self.voices[index].start(key, velocity, age, noise_seed(age))
                }
                Allocation::Retrigger(index) => self.voices[index].retrigger(key, velocity, age),
            },
            PlayMode::Mono => {
                self.keys.press(key);
                let glide = self.controls.patch.play.glide;
                let sample_rate = self.controls.sample_rate;
                let voice = &mut self.voices[0];
                if !voice.is_active() {
                    voice.start(key, velocity, age, noise_seed(age));
                } else if voice.is_held() {
                    voice.legato(key, glide, sample_rate);
                } else {
                    voice.retrigger(key, velocity, age);
                }
            }
            PlayMode::Arpeggio => {
                self.keys.press(key);
                if !self.voices[0].is_held() {
                    self.arpeggio = Arpeggio {
                        step: 0,
                        countdown: self.arpeggio_step_samples(),
                    };
                    let first = self.arpeggio_key(0, key).unwrap_or(key);
                    let voice = &mut self.voices[0];
                    if voice.is_active() {
                        voice.retrigger(first, velocity, age);
                    } else {
                        voice.start(first, velocity, age, noise_seed(age));
                    }
                } else {
                    self.follow_keys();
                }
            }
        }
    }

    pub fn note_off(&mut self, key: u8) {
        match self.controls.patch.play.mode {
            PlayMode::Poly => {
                for voice in &mut self.voices {
                    if voice.is_held() && voice.key() == key {
                        voice.release();
                    }
                }
            }
            PlayMode::Mono => {
                self.keys.lift(key);
                let glide = self.controls.patch.play.glide;
                let sample_rate = self.controls.sample_rate;
                let voice = &mut self.voices[0];
                if !voice.is_held() || voice.key() != key {
                    return;
                }
                match self.keys.newest() {
                    Some(newest) => voice.legato(newest, glide, sample_rate),
                    None => voice.release(),
                }
            }
            PlayMode::Arpeggio => {
                // The sounding note plays out its step; the next step picks from the keys
                // still held.
                self.keys.lift(key);
                if self.keys.is_empty() && self.voices[0].is_held() {
                    self.voices[0].release();
                }
            }
        }
    }

    pub fn release_all(&mut self) {
        for voice in &mut self.voices {
            if voice.is_held() {
                voice.release();
            }
        }
        self.keys = KeyStack::default();
    }

    pub fn active_voices(&self) -> usize {
        self.voices.iter().filter(|v| v.is_active()).count()
    }

    /// Writes the same mono signal to both buffers; renders as many samples as the shorter one
    /// holds.
    pub fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let factor = self.oversampling;
        let filter_factor = self.decimator.filter_factor();
        for (left, right) in left.iter_mut().zip(right.iter_mut()) {
            self.controls.advance();
            self.step_arpeggio();
            let direct = &mut self.direct[..factor];
            let filtered = &mut self.filtered[..filter_factor];
            direct.fill(0.0);
            filtered.fill(0.0);
            for voice in self.voices.iter_mut().filter(|v| v.is_active()) {
                voice.render(&self.controls, direct, filtered);
            }
            let mixed = self.decimator.process(direct, filtered);
            let output = &self.controls.patch.output;
            let mut volume = self.controls.volume.value();
            if output.quantize_volume {
                volume = (volume * 15.0).round() / 15.0;
            }
            let mut out = self.dc_blocker.highpass(mixed * volume);
            // Let a decaying tail end at -200 dB instead of crawling down into denormals.
            if mixed == 0.0 && out.abs() < 1e-10 {
                self.dc_blocker.reset();
                out = 0.0;
            }
            *left = out;
            *right = out;
        }
        for voice in &mut self.voices {
            if voice.is_active() {
                voice.finish_if_silent(&self.controls);
            }
        }
    }

    fn arpeggio_step_samples(&self) -> f64 {
        let arpeggio = &self.controls.patch.play.arpeggio;
        let sample_rate = self.controls.sample_rate as f64;
        if arpeggio.sync {
            sample_rate * 60.0 / self.controls.tempo_bpm as f64 * arpeggio.beats as f64
        } else {
            sample_rate / arpeggio.hz as f64
        }
    }

    /// The key the arpeggio plays at `step`: the chord on the newest held key, or for held
    /// keys the lowest at the first step and then the next one up from `current`.
    fn arpeggio_key(&self, step: usize, current: u8) -> Option<u8> {
        let chord = self.controls.patch.play.arpeggio.chord;
        if chord == Chord::Held {
            return if step == 0 {
                self.keys.lowest()
            } else {
                self.keys.above(current)
            };
        }
        let intervals = chord.intervals();
        let root = self.keys.newest()?;
        Some(
            root.saturating_add(intervals[step % intervals.len()])
                .min(127),
        )
    }

    /// A new key takes over at once in chord mode, as the new root. Held keys join the cycle
    /// where they belong, except during the first step, so that a chord played at once starts
    /// on its lowest key.
    fn follow_keys(&mut self) {
        let held = self.controls.patch.play.arpeggio.chord == Chord::Held;
        if held && self.arpeggio.step != 0 {
            return;
        }
        let current = self.voices[0].key();
        if let Some(key) = self.arpeggio_key(self.arpeggio.step, current) {
            self.voices[0].set_key(key);
        }
    }

    fn step_arpeggio(&mut self) {
        if self.controls.patch.play.mode != PlayMode::Arpeggio || !self.voices[0].is_held() {
            return;
        }
        if self.arpeggio.countdown <= 0.0 {
            self.arpeggio.countdown += self.arpeggio_step_samples();
            self.arpeggio.step = self.arpeggio.step.wrapping_add(1).max(1);
            let current = self.voices[0].key();
            if let Some(key) = self.arpeggio_key(self.arpeggio.step, current) {
                self.voices[0].set_key(key);
            }
        }
        self.arpeggio.countdown -= 1.0;
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Arpeggio {
    step: usize,
    /// Samples until the next step.
    countdown: f64,
}

/// A different noise sequence for every note.
fn noise_seed(note: u64) -> u32 {
    let mixed = note.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    (mixed >> 40) as u32
}

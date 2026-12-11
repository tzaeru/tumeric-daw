//! A low-frequency oscillator, free-running in Hz or synced to a note division, that can be read
//! at any phase offset (stereo offsets, chorus voices) without extra state.

use std::f64::consts::TAU;

use crate::rng::hash_bipolar;
use crate::tempo::{NoteDivision, sanitize_bpm};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LfoWave {
    Sine,
    Triangle,
    Square,
    /// A new random level every cycle.
    SampleHold,
}

impl LfoWave {
    pub const ALL: [Self; 4] = [Self::Sine, Self::Triangle, Self::Square, Self::SampleHold];

    /// The contract id, as stored in plugin state.
    pub fn id(self) -> &'static str {
        match self {
            Self::Sine => "sine",
            Self::Triangle => "tri",
            Self::Square => "square",
            Self::SampleHold => "sh",
        }
    }
}

/// How fast an LFO runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LfoRate {
    Hz(f32),
    /// One cycle per division at the host tempo.
    Synced(NoteDivision),
}

impl LfoRate {
    /// Never negative; a rate that is not finite stands still.
    pub fn cycles_per_second(self, bpm: f32) -> f64 {
        match self {
            Self::Hz(hz) if hz.is_finite() => hz.max(0.0) as f64,
            Self::Hz(_) => 0.0,
            Self::Synced(division) => sanitize_bpm(bpm) as f64 / 60.0 / division.beats(),
        }
    }

    /// Cycles to advance per sample.
    pub fn increment(self, bpm: f32, sample_rate: f32) -> f64 {
        self.cycles_per_second(bpm) / sample_rate as f64
    }
}

/// The oscillator's position: whole cycles run so far plus the phase within the current one.
/// Values are -1..1; sine and triangle start at 0 and rise.
#[derive(Clone, Copy, Debug)]
pub struct Lfo {
    cycle: i64,
    /// 0..1 within the cycle.
    phase: f64,
    seed: u32,
}

impl Lfo {
    /// `seed` picks the sample-and-hold sequence.
    pub fn new(seed: u32) -> Self {
        Self {
            cycle: 0,
            phase: 0.0,
            seed,
        }
    }

    pub fn reset(&mut self) {
        self.cycle = 0;
        self.phase = 0.0;
    }

    #[inline]
    pub fn advance(&mut self, cycles: f64) {
        self.phase += cycles;
        if self.phase >= 1.0 {
            let whole = self.phase.floor();
            // Cycle counts only pick sample-and-hold levels, so wrapping is harmless.
            self.cycle = self.cycle.wrapping_add(whole as i64);
            self.phase -= whole;
        }
    }

    /// Jumps to an absolute position in cycles, such as the song position in beats divided by the
    /// beats per cycle, so a synced LFO lines up with the bar. A position that is not finite is
    /// ignored.
    pub fn set_position(&mut self, cycles: f64) {
        if !cycles.is_finite() {
            return;
        }
        let whole = cycles.floor();
        self.cycle = whole as i64;
        self.phase = cycles - whole;
    }

    /// Where it is in the current cycle, 0..1, for effects that shape their own waves.
    #[inline]
    pub fn phase(&self) -> f64 {
        self.phase
    }

    /// The value `offset` cycles ahead of the current position (0.5 is 180 degrees).
    #[inline]
    pub fn value(&self, wave: LfoWave, offset: f64) -> f32 {
        let shifted = self.phase + offset;
        let whole = shifted.floor();
        let phase = shifted - whole;
        let value = match wave {
            LfoWave::Sine => (TAU * phase).sin(),
            LfoWave::Triangle => 1.0 - 4.0 * ((phase + 0.25).fract() - 0.5).abs(),
            LfoWave::Square => {
                if phase < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            LfoWave::SampleHold => {
                hash_bipolar(self.cycle.wrapping_add(whole as i64), self.seed) as f64
            }
        };
        value as f32
    }
}

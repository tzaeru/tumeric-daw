//! The LFOs: their waves, and what their routes do to a voice this sample.
//!
//! Every wave is -1..1. The square, the saw's reset and the random steps move over
//! `EDGE_SECONDS` instead of jumping, so a square on the level or a random walk on the pan never
//! clicks; at slow rates that is still a step to the ear.

use std::f64::consts::TAU;

use fx_core::rng::Rng;

use crate::patch::LfoWave;

/// How long a wave's jumps take.
pub(crate) const EDGE_SECONDS: f32 = 0.002;

/// One LFO's position and its random levels.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LfoState {
    /// Cycles, 0..1.
    phase: f64,
    rng: Rng,
    /// The random level of this cycle and of the one before.
    current: f32,
    previous: f32,
}

impl LfoState {
    pub fn new(seed: u32) -> Self {
        let mut rng = Rng::new(seed);
        let previous = rng.next_bipolar();
        let current = rng.next_bipolar();
        Self {
            phase: 0.0,
            rng,
            current,
            previous,
        }
    }

    /// Back to the start of a cycle, gliding on from the random level it was at.
    pub fn restart(&mut self) {
        self.phase = 0.0;
        self.next_level();
    }

    pub fn advance(&mut self, increment: f64) {
        self.phase += increment;
        if self.phase >= 1.0 {
            self.phase -= self.phase.floor();
            self.next_level();
        }
    }

    fn next_level(&mut self) {
        self.previous = self.current;
        self.current = self.rng.next_bipolar();
    }

    /// The value now; `edge` is how many cycles a jump takes.
    pub fn value(&self, wave: LfoWave, edge: f32) -> f32 {
        let phase = self.phase as f32;
        let edge = edge.clamp(1e-6, 0.25);
        match wave {
            LfoWave::Sine => (TAU * self.phase).sin() as f32,
            LfoWave::Triangle => 1.0 - 4.0 * ((phase + 0.25).fract() - 0.5).abs(),
            LfoWave::Saw => {
                if phase < edge {
                    -1.0 + 2.0 * phase / edge
                } else {
                    1.0 - 2.0 * (phase - edge) / (1.0 - edge)
                }
            }
            LfoWave::Square => {
                // Signed distance to the nearer edge, in cycles: positive in the first half.
                let distance = if phase < 0.5 {
                    phase.min(0.5 - phase)
                } else {
                    -(phase - 0.5).min(1.0 - phase)
                };
                // Centred on the edges, so each takes `edge` cycles in all.
                (2.0 * distance / edge).clamp(-1.0, 1.0)
            }
            LfoWave::Random => {
                let blend = (phase / edge).min(1.0);
                self.previous + (self.current - self.previous) * blend
            }
            LfoWave::Drift => {
                let t = phase;
                self.previous + (self.current - self.previous) * t * t * (3.0 - 2.0 * t)
            }
        }
    }
}

/// The depth multiplier `seconds` after a note started for a fade-in of `fade` seconds: an
/// S-curve that lingers near zero, then rises and settles.
pub(crate) fn fade_in(seconds: f32, fade: f32) -> f32 {
    if fade <= 0.0 || seconds >= fade {
        return 1.0;
    }
    let t = (seconds / fade).max(0.0);
    t * t * (3.0 - 2.0 * t)
}

/// What the LFOs do to one voice this sample.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Modulation {
    pub semitones: f32,
    pub cutoff_octaves: f32,
    /// A gain on the voice.
    pub level: f32,
    pub pan: f32,
    pub pulse_width: f32,
    pub harmonics: f32,
    pub noise: f32,
}

impl Default for Modulation {
    fn default() -> Self {
        Self {
            semitones: 0.0,
            cutoff_octaves: 0.0,
            level: 1.0,
            pan: 0.0,
            pulse_width: 0.0,
            harmonics: 0.0,
            noise: 0.0,
        }
    }
}

//! The low-frequency oscillator: sine, triangle, square or sample-and-hold, -1..1.

use std::f64::consts::TAU;

use fx_core::rng::Rng;

use crate::patch::LfoWaveform;

#[derive(Clone, Copy, Debug)]
pub struct Lfo {
    /// Cycles, 0..1.
    phase: f64,
    held: f32,
    rng: Rng,
}

impl Lfo {
    pub fn new(seed: u32) -> Self {
        let mut rng = Rng::new(seed);
        let held = rng.next_bipolar();
        Self {
            phase: 0.0,
            held,
            rng,
        }
    }

    /// Back to the start of a cycle, with a fresh sample-and-hold value.
    pub fn restart(&mut self) {
        self.phase = 0.0;
        self.held = self.rng.next_bipolar();
    }

    /// Moves on by `increment` cycles.
    pub fn advance(&mut self, increment: f64) {
        self.phase += increment;
        if self.phase >= 1.0 {
            self.phase -= self.phase.floor();
            self.held = self.rng.next_bipolar();
        }
    }

    /// The value at the current phase. Sine and triangle start at 0 and rise.
    pub fn value(&self, waveform: LfoWaveform) -> f32 {
        let phase = self.phase;
        let value = match waveform {
            LfoWaveform::Sine => (TAU * phase).sin(),
            LfoWaveform::Triangle => 1.0 - 4.0 * ((phase + 0.25).fract() - 0.5).abs(),
            LfoWaveform::Square => {
                if phase < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            LfoWaveform::SampleHold => self.held as f64,
        };
        value as f32
    }
}

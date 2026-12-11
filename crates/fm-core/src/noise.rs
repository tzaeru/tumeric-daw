//! Pitched sample-and-hold noise: a new random value every clock tick, the clock following the
//! operator frequency. Steps are smoothed with PolyBLEP like the other waveforms.

use fx_core::rng::Rng;

use crate::blep::poly_blep;

/// Clock rate is `2^(CLOCK_OCTAVES · (1 - shape))` times the operator frequency.
const CLOCK_OCTAVES: f32 = 8.0;

#[derive(Clone, Copy, Debug)]
pub(crate) struct PitchedNoise {
    rng: Rng,
    clock: f32,
    held: f32,
    upcoming: f32,
    last_step: f32,
}

impl PitchedNoise {
    pub fn new(seed: u32) -> Self {
        let mut rng = Rng::new(seed);
        let held = rng.next_bipolar();
        let upcoming = rng.next_bipolar();
        Self {
            rng,
            clock: 0.0,
            held,
            upcoming,
            last_step: 0.0,
        }
    }

    /// `dt` is the operator's phase advance per sample.
    pub fn next(&mut self, dt: f32, shape: f32) -> f32 {
        let clock_step = dt * (CLOCK_OCTAVES * (1.0 - shape)).exp2();
        if clock_step >= 1.0 {
            self.advance();
            self.clock = 0.0;
            self.last_step = 0.0;
            return self.held;
        }

        self.clock += clock_step;
        if self.clock >= 1.0 {
            self.clock -= 1.0;
            self.advance();
        }

        let step = if self.clock < clock_step {
            self.last_step
        } else {
            self.upcoming - self.held
        };
        self.held + 0.5 * step * poly_blep(self.clock, clock_step)
    }

    fn advance(&mut self) {
        self.last_step = self.upcoming - self.held;
        self.held = self.upcoming;
        self.upcoming = self.rng.next_bipolar();
    }
}

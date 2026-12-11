//! One partial's filter in one voice: a resonant 12 dB/octave low-pass (fx-core's trapezoidal
//! state-variable filter), stable while its cutoff moves every sample.
//!
//! The coefficients cost a `tan`, so they are recomputed only when the cutoff has moved by more
//! than a cent or the Q has changed: a decaying envelope sweep recomputes every few samples, a
//! steady note never.

use fx_core::svf::{Svf, SvfCoefficients};

use crate::fast_math;
use crate::limits;

/// The output is scaled by `(MIN_Q / Q)^RESONANCE_COMPENSATION`, so raising the resonance
/// trades some level for its peak instead of only adding the peak on top.
const RESONANCE_COMPENSATION: f32 = 0.5;

/// Cutoff moves smaller than this (in octaves) reuse the coefficients.
const CENT: f32 = 1.0 / 1200.0;
/// Filter states below this are flushed to zero, so a silent tail never turns denormal.
const FLUSH_BELOW: f32 = 1e-20;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Tvf {
    svf: Svf,
    coefficients: SvfCoefficients,
    /// The output gain that goes with the Q.
    gain: f32,
    /// The cutoff (octaves, log2 Hz) and Q `coefficients` were computed for.
    computed_for: (f32, f32),
}

impl Tvf {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            svf: Svf::default(),
            coefficients: SvfCoefficients::new(1_000.0, limits::MIN_Q, sample_rate),
            gain: 1.0,
            computed_for: (f32::NAN, f32::NAN),
        }
    }

    pub fn reset(&mut self) {
        self.svf.reset();
    }

    /// Filters one sample at a cutoff of `2^octaves` Hz.
    #[inline]
    pub fn process(&mut self, input: f32, octaves: f32, q: f32, sample_rate: f32) -> f32 {
        let (computed_octaves, computed_q) = self.computed_for;
        if (octaves - computed_octaves).abs() > CENT || q != computed_q || octaves.is_nan() {
            if q != computed_q {
                self.gain = compensation(q);
            }
            self.computed_for = (octaves, q);
            self.coefficients = SvfCoefficients::new(fast_math::exp2(octaves), q, sample_rate);
        }
        let out = self.svf.process(input, &self.coefficients);
        if input == 0.0 && out.low.abs() < FLUSH_BELOW && out.band.abs() < FLUSH_BELOW {
            self.svf.reset();
        }
        out.low * self.gain
    }
}

/// The output gain for a Q: 1 without resonance, less as the peak grows.
pub(crate) fn compensation(q: f32) -> f32 {
    (limits::MIN_Q / q.max(limits::MIN_Q)).powf(RESONANCE_COMPENSATION)
}

/// The Q for a resonance of 0..1: Butterworth (no peak) at 0, rising evenly in octaves.
pub(crate) fn q_for(resonance: f32) -> f32 {
    limits::MIN_Q * (limits::MAX_Q / limits::MIN_Q).powf(resonance.clamp(0.0, 1.0))
}

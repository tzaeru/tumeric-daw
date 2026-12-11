//! Topology-preserving-transform filters (Zavalishin, "The Art of VA Filter Design"). They stay
//! stable and click-free while their cutoff moves, which suits knob sweeps and automation.

use std::f32::consts::PI;

/// States below this are flushed to zero so decaying tails never turn denormal.
const FLUSH_BELOW: f32 = 1e-20;

fn flush(state: f32) -> f32 {
    if state.abs() < FLUSH_BELOW {
        0.0
    } else {
        state
    }
}

/// The prewarped integrator gain for a cutoff, kept safely below Nyquist. A sample rate no
/// host should send (zero, negative, NaN) falls back to 48 kHz rather than panicking.
fn prewarp(cutoff_hz: f32, sample_rate: f32) -> f32 {
    let rate = if sample_rate.is_finite() && sample_rate > 0.0 {
        sample_rate
    } else {
        48_000.0
    };
    let cutoff = if cutoff_hz.is_nan() {
        1.0
    } else {
        cutoff_hz.clamp(1.0, (0.45 * rate).max(1.0))
    };
    // At rates below about 2.2 Hz even 1 Hz is above 0.45 of the rate.
    (PI * (cutoff / rate).min(0.45)).tan()
}

/// One-pole (6 dB/octave) filter, used for its high-pass output.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct OnePole {
    state: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct OnePoleCoefficients {
    gain: f32,
}

impl OnePoleCoefficients {
    pub fn new(cutoff_hz: f32, sample_rate: f32) -> Self {
        let g = prewarp(cutoff_hz, sample_rate);
        Self {
            gain: g / (1.0 + g),
        }
    }
}

impl OnePole {
    pub fn high_pass(&mut self, input: f32, coefficients: &OnePoleCoefficients) -> f32 {
        let v = (input - self.state) * coefficients.gain;
        let low = v + self.state;
        self.state = flush(low + v);
        input - low
    }
}

/// Two-pole state-variable filter (12 dB/octave), used for its low-pass output.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Svf {
    band_state: f32,
    low_state: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SvfCoefficients {
    a1: f32,
    a2: f32,
    a3: f32,
}

impl SvfCoefficients {
    /// Butterworth damping: maximally flat, no resonant bump.
    pub fn butterworth(cutoff_hz: f32, sample_rate: f32) -> Self {
        let g = prewarp(cutoff_hz, sample_rate);
        let k = std::f32::consts::SQRT_2;
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        Self { a1, a2, a3: g * a2 }
    }
}

impl Svf {
    pub fn low_pass(&mut self, input: f32, c: &SvfCoefficients) -> f32 {
        let v3 = input - self.low_state;
        let band = c.a1 * self.band_state + c.a2 * v3;
        let low = self.low_state + c.a2 * self.band_state + c.a3 * v3;
        self.band_state = flush(2.0 * band - self.band_state);
        self.low_state = flush(2.0 * low - self.low_state);
        low
    }
}

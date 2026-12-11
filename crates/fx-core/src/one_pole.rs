//! A one-pole (6 dB/oct) filter in topology-preserving form: low-pass or high-pass from one
//! state, safe to retune every sample.

use std::f32::consts::PI;

#[derive(Clone, Copy, Debug)]
pub struct OnePole {
    state: f32,
    /// g / (1 + g) with g = tan(pi * cutoff / sample rate).
    coefficient: f32,
}

impl Default for OnePole {
    fn default() -> Self {
        Self {
            state: 0.0,
            coefficient: 1.0,
        }
    }
}

impl OnePole {
    pub fn new(cutoff_hz: f32, sample_rate: f32) -> Self {
        let mut filter = Self::default();
        filter.set_cutoff(cutoff_hz, sample_rate);
        filter
    }

    /// Cutoff (-3 dB point) in Hz, clamped below Nyquist.
    pub fn set_cutoff(&mut self, cutoff_hz: f32, sample_rate: f32) {
        let hz = cutoff_hz.clamp(0.01, 0.49 * sample_rate);
        let g = (PI * hz / sample_rate).tan();
        self.coefficient = g / (1.0 + g);
    }

    /// Low-pass output for input `x`.
    #[inline]
    pub fn lowpass(&mut self, x: f32) -> f32 {
        let v = (x - self.state) * self.coefficient;
        let low = v + self.state;
        self.state = low + v;
        low
    }

    /// High-pass output for input `x` (the input minus the low-pass).
    #[inline]
    pub fn highpass(&mut self, x: f32) -> f32 {
        x - self.lowpass(x)
    }

    pub fn reset(&mut self) {
        self.state = 0.0;
    }
}

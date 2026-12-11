//! A state-variable filter (Simper's trapezoidal SVF): low-pass, high-pass or band-pass at 12 or
//! 24 dB per octave. It is stable at any resonance and any cutoff below Nyquist, and its state
//! carries over when the cutoff moves every sample, so envelope sweeps do not click.
//!
//! At 24 dB a second, Butterworth-damped stage follows the resonant one, so the resonance peak
//! stays, 3 dB lower than at 12 dB, while the slope doubles.

use std::f32::consts::{PI, SQRT_2};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FilterType {
    #[default]
    LowPass,
    HighPass,
    /// Unity gain at the cutoff; resonance narrows the band.
    BandPass,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FilterSlope {
    #[default]
    Db12,
    Db24,
}

/// Q at resonance 0 and 1. Between them Q grows exponentially, passing Butterworth (0.707)
/// near resonance 0.09.
const MIN_Q: f32 = 0.5;
const MAX_Q: f32 = 20.0;

/// States below this are flushed to zero so decaying tails never turn denormal.
const FLUSH_BELOW: f32 = 1e-20;

/// The damping (1 / Q) of the resonant stage for a resonance of 0..1.
pub(crate) fn damping(resonance: f32) -> f32 {
    1.0 / (MIN_Q * (MAX_Q / MIN_Q).powf(resonance))
}

/// Per-sample coefficients of both stages for one cutoff and damping.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FilterCoefficients {
    resonant: StageCoefficients,
    flat: StageCoefficients,
}

impl FilterCoefficients {
    /// `cutoff_hz` must lie between 0 and Nyquist.
    pub fn new(cutoff_hz: f32, damping: f32, sample_rate: f32) -> Self {
        let g = (PI * cutoff_hz / sample_rate).tan();
        Self {
            resonant: StageCoefficients::new(g, damping),
            flat: StageCoefficients::new(g, SQRT_2),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct StageCoefficients {
    k: f32,
    a1: f32,
    a2: f32,
    a3: f32,
}

impl StageCoefficients {
    fn new(g: f32, k: f32) -> Self {
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        Self {
            k,
            a1,
            a2,
            a3: g * a2,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Stage {
    ic1: f32,
    ic2: f32,
}

impl Stage {
    fn process(&mut self, input: f32, c: &StageCoefficients, kind: FilterType) -> f32 {
        let v3 = input - self.ic2;
        let v1 = c.a1 * self.ic1 + c.a2 * v3;
        let v2 = self.ic2 + c.a2 * self.ic1 + c.a3 * v3;
        self.ic1 = flush(2.0 * v1 - self.ic1);
        self.ic2 = flush(2.0 * v2 - self.ic2);
        match kind {
            FilterType::LowPass => v2,
            FilterType::BandPass => c.k * v1,
            FilterType::HighPass => input - c.k * v1 - v2,
        }
    }
}

fn flush(state: f32) -> f32 {
    if state.abs() < FLUSH_BELOW {
        0.0
    } else {
        state
    }
}

/// One channel of the filter.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Filter {
    stages: [Stage; 2],
}

impl Filter {
    pub fn process(
        &mut self,
        input: f32,
        coefficients: &FilterCoefficients,
        kind: FilterType,
        slope: FilterSlope,
    ) -> f32 {
        let once = self.stages[0].process(input, &coefficients.resonant, kind);
        match slope {
            FilterSlope::Db12 => {
                // Switching to 24 dB later starts the second stage from rest.
                self.stages[1] = Stage::default();
                once
            }
            FilterSlope::Db24 => self.stages[1].process(once, &coefficients.flat, kind),
        }
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// The filter's gain in dB at `hz`. The trapezoidal SVF is the bilinear transform of the
/// analog one with its cutoff prewarped, so its response is the analog response at the
/// prewarped frequency ratio.
pub(crate) fn response_db(
    kind: FilterType,
    slope: FilterSlope,
    cutoff_hz: f32,
    resonance: f32,
    hz: f32,
    sample_rate: f32,
) -> f32 {
    let nyquist = sample_rate / 2.0;
    let warp = |f: f32| (PI * f.clamp(0.0, 0.999 * nyquist) / sample_rate).tan();
    let ratio = warp(hz) / warp(cutoff_hz);
    let stage = |k: f32| {
        let denominator = ((1.0 - ratio * ratio).powi(2) + (k * ratio).powi(2)).sqrt();
        let numerator = match kind {
            FilterType::LowPass => 1.0,
            FilterType::BandPass => k * ratio,
            FilterType::HighPass => ratio * ratio,
        };
        numerator / denominator
    };
    let gain = match slope {
        FilterSlope::Db12 => stage(damping(resonance)),
        FilterSlope::Db24 => stage(damping(resonance)) * stage(SQRT_2),
    };
    20.0 * gain.max(1e-9).log10()
}

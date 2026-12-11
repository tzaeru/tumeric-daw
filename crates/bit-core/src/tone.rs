//! Tone: the "console" output stage of a cheap DAC. A 12 dB/octave low-pass rounds off the
//! aliasing and stair-step edges, and a 6 dB/octave high-pass blocks the DC that Normalize can
//! leave behind (or, set higher, thins the sound out like a tiny speaker).

use crate::filters::{OnePole, OnePoleCoefficients, Svf, SvfCoefficients};
use crate::{HIGH_PASS_RANGE, LOW_PASS_RANGE, ToneSettings};

/// Filter coefficients shared by every channel, recomputed only when a cutoff moves.
#[derive(Clone, Debug)]
pub(crate) struct ToneCoefficients {
    low_pass_hz: f32,
    high_pass_hz: f32,
    sample_rate: f32,
    low_pass: SvfCoefficients,
    high_pass: OnePoleCoefficients,
}

impl ToneCoefficients {
    pub fn new(settings: &ToneSettings, sample_rate: f32) -> Self {
        Self {
            low_pass_hz: settings.low_pass_hz,
            high_pass_hz: settings.high_pass_hz,
            sample_rate,
            low_pass: SvfCoefficients::butterworth(
                LOW_PASS_RANGE.clamp(settings.low_pass_hz),
                sample_rate,
            ),
            high_pass: OnePoleCoefficients::new(
                HIGH_PASS_RANGE.clamp(settings.high_pass_hz),
                sample_rate,
            ),
        }
    }

    pub fn update(&mut self, settings: &ToneSettings, sample_rate: f32) {
        let unchanged = settings.low_pass_hz == self.low_pass_hz
            && settings.high_pass_hz == self.high_pass_hz
            && sample_rate == self.sample_rate;
        if !unchanged {
            *self = Self::new(settings, sample_rate);
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Tone {
    low_pass: Svf,
    high_pass: OnePole,
}

impl Tone {
    pub fn process(&mut self, sample: f32, coefficients: &ToneCoefficients) -> f32 {
        let smoothed = self.low_pass.low_pass(sample, &coefficients.low_pass);
        self.high_pass.high_pass(smoothed, &coefficients.high_pass)
    }
}

//! Rate: sample-and-hold down-sampling. A clock running at the target rate decides when the
//! channels take a new sample; in between they repeat the last one. Nothing filters the input
//! first, so everything above half the target rate folds back down as aliasing, the sound of an
//! old sampler.

use crate::RATE_RANGE;

/// One clock for every channel, so the channels hold in step.
///
/// The phase counts down in hertz: a sample is taken when it reaches zero, which winds it up
/// by the sample rate, and each frame takes the target rate off. Whole-number ratios (8 kHz at
/// 48 kHz) then tick exactly every so many frames, with no rounding drift. The top of the
/// range, and any rate at or above the host's, takes every frame: the signal passes unchanged
/// at any host rate.
#[derive(Clone, Debug, Default)]
pub(crate) struct RateClock {
    phase: f64,
}

impl RateClock {
    /// Advances one frame. Returns whether the channels take this frame's sample; the first
    /// frame always is.
    pub fn tick(&mut self, rate_hz: f32, sample_rate: f32) -> bool {
        let sample_rate = sample_rate as f64;
        let due = self.phase <= 0.0;
        if due {
            self.phase += sample_rate;
        }
        self.phase -= clock_hz(rate_hz, sample_rate);
        due
    }
}

fn clock_hz(rate_hz: f32, sample_rate: f64) -> f64 {
    if rate_hz >= RATE_RANGE.max {
        sample_rate
    } else {
        (RATE_RANGE.clamp(rate_hz) as f64).min(sample_rate)
    }
}

/// One channel's held sample.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Hold {
    held: f32,
}

impl Hold {
    /// Takes `sample` if the clock says so, and returns the held value.
    pub fn process(&mut self, sample: f32, take: bool) -> f32 {
        if take {
            self.held = sample;
        }
        self.held
    }
}

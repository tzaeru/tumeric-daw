//! The fade of a reverb tank that has just been replaced (a new mode, rate or size): it keeps
//! ringing with its input cut while its output fades out, so the new tank, which starts empty
//! and builds up, takes over without a dip and a fading tail is not cut short.
//!
//! The fade follows a quarter sine, flat at first: the old tail falls at its own rate for most
//! of the ring-out, and the fade only finishes it off.

use std::f32::consts::FRAC_PI_2;

/// The longest a ring-out takes.
pub const LONGEST_S: f32 = 2.0;
/// How fast a ring-out finishes when another switch is waiting for it.
pub const HURRY_S: f32 = 0.03;

/// The new and the old tank's shares of the input `progress` (0..1) through a handover, at equal
/// power: two different tanks' outputs add in power, not in amplitude.
#[inline]
pub fn equal_power(progress: f32) -> (f32, f32) {
    let angle = FRAC_PI_2 * progress.clamp(0.0, 1.0);
    (angle.sin(), angle.cos())
}

#[derive(Clone, Copy, Debug)]
pub struct RingOut {
    /// 1 at the start, 0 when done.
    remaining: f32,
    step: f32,
    sample_rate: f32,
}

impl RingOut {
    /// Idle.
    pub fn new(sample_rate: f32) -> Self {
        Self {
            remaining: 0.0,
            step: 0.0,
            sample_rate,
        }
    }

    /// How long the old tank of a reverb that falls 60 dB in `decay_s` rings out: a third of
    /// the decay (the tail falls 20 dB meanwhile), at most [`LONGEST_S`].
    pub fn seconds_for(decay_s: f32) -> f32 {
        (decay_s / 3.0).min(LONGEST_S)
    }

    /// Starts a ring-out of `seconds`.
    pub fn start(&mut self, seconds: f32) {
        self.remaining = 1.0;
        self.step = 1.0 / (seconds * self.sample_rate).max(1.0);
    }

    /// Finishes a running ring-out within [`HURRY_S`].
    pub fn hurry(&mut self) {
        let hurried = self.remaining / (HURRY_S * self.sample_rate).max(1.0);
        self.step = self.step.max(hurried);
    }

    pub fn stop(&mut self) {
        self.remaining = 0.0;
    }

    pub fn is_running(&self) -> bool {
        self.remaining > 0.0
    }

    /// The old tank's output gain for this sample, then one sample on.
    #[inline]
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> f32 {
        let gain = (FRAC_PI_2 * self.remaining).sin();
        self.remaining = (self.remaining - self.step).max(0.0);
        gain
    }
}

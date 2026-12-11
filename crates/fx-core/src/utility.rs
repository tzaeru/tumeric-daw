//! Tumeric Utility: gain, balance and stereo width.
//!
//! Width scales the side signal (0 = mono, 1 = unchanged, 2 = twice as wide). Pan is a balance
//! with the host's track law: the centre leaves both channels at unity and panning attenuates
//! the opposite channel linearly.

use std::ops::RangeInclusive;

use crate::effect::{StereoEffect, Transport, clamp, finite};
use crate::gain::db_to_gain;
use crate::smoothing::Smoother;

pub const GAIN_DB: RangeInclusive<f32> = -60.0..=24.0;
/// -1 (left) ..1 (right).
pub const PAN: RangeInclusive<f32> = -1.0..=1.0;
/// 0 = mono, 1 = unchanged, 2 = extra wide.
pub const WIDTH: RangeInclusive<f32> = 0.0..=2.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UtilitySettings {
    pub gain_db: f32,
    pub pan: f32,
    pub width: f32,
}

impl Default for UtilitySettings {
    fn default() -> Self {
        Self {
            gain_db: 0.0,
            pan: 0.0,
            width: 1.0,
        }
    }
}

/// Left and right gains for a balance `pan` of -1..1.
pub fn balance_gains(pan: f32) -> (f32, f32) {
    let pan = clamp(pan, &PAN);
    (1.0 - pan.max(0.0), 1.0 + pan.min(0.0))
}

pub struct Utility {
    /// Linear gain.
    gain: Smoother,
    pan: Smoother,
    width: Smoother,
    primed: bool,
}

impl StereoEffect for Utility {
    type Settings = UtilitySettings;

    fn new(sample_rate: f32) -> Self {
        Self {
            gain: Smoother::new(1.0, sample_rate),
            pan: Smoother::new(0.0, sample_rate),
            width: Smoother::new(1.0, sample_rate),
            primed: false,
        }
    }

    fn reset(&mut self) {
        self.primed = false;
    }

    fn set(&mut self, settings: &UtilitySettings) {
        let snap = !self.primed;
        self.primed = true;
        self.gain
            .set(db_to_gain(clamp(settings.gain_db, &GAIN_DB)), snap);
        self.pan.set(clamp(settings.pan, &PAN), snap);
        self.width.set(clamp(settings.width, &WIDTH), snap);
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _transport: &Transport) {
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let gain = self.gain.next();
            let (pan_l, pan_r) = balance_gains(self.pan.next());
            let width = self.width.next();
            let (in_l, in_r) = (finite(*l), finite(*r));
            let mid = 0.5 * (in_l + in_r);
            let side = 0.5 * (in_l - in_r) * width;
            *l = (mid + side) * pan_l * gain;
            *r = (mid - side) * pan_r * gain;
        }
    }
}

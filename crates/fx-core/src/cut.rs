//! The low- and high-cut controls of the EQ and the delay are off at the outer ends of their
//! ranges. Off covers a hair (2.5%) past the end too, which a knob shows as the end value
//! anyway, so whatever reads "Off" is off. Moving into or out of off fades the filter instead of
//! switching it, so it never clicks.

use std::ops::RangeInclusive;

use crate::smoothing::Engagement;

const OFF_MARGIN: f32 = 1.025;
/// How long a cut takes to fade in or out at the end of its range.
const ENGAGE_MS: f32 = 10.0;

/// Whether a high-pass corner is low enough in `range` to be off (NaN is off).
pub fn lowcut_is_off(hz: f32, range: &RangeInclusive<f32>) -> bool {
    hz.is_nan() || hz <= range.start() * OFF_MARGIN
}

/// Whether a low-pass corner is high enough in `range` to be off (NaN is off).
pub fn highcut_is_off(hz: f32, range: &RangeInclusive<f32>) -> bool {
    hz.is_nan() || hz >= range.end() / OFF_MARGIN
}

/// How much of a cut filter's output to use: 0 while its corner sits at the off end of its
/// range, 1 elsewhere, fading in between. The effect runs the filter and blends with this.
#[derive(Clone, Debug)]
pub struct Cut {
    range: RangeInclusive<f32>,
    is_off: fn(f32, &RangeInclusive<f32>) -> bool,
    engaged: Engagement,
}

impl Cut {
    /// A high-pass, off at the bottom of `range`. Starts off.
    pub fn lowcut(range: RangeInclusive<f32>, sample_rate: f32) -> Self {
        Self::new(range, lowcut_is_off, sample_rate)
    }

    /// A low-pass, off at the top of `range`. Starts off.
    pub fn highcut(range: RangeInclusive<f32>, sample_rate: f32) -> Self {
        Self::new(range, highcut_is_off, sample_rate)
    }

    fn new(
        range: RangeInclusive<f32>,
        is_off: fn(f32, &RangeInclusive<f32>) -> bool,
        sample_rate: f32,
    ) -> Self {
        Self {
            range,
            is_off,
            engaged: Engagement::new(ENGAGE_MS, sample_rate),
        }
    }

    /// Follows a new corner frequency; jumps instead of fading when `snap` is set.
    pub fn set(&mut self, hz: f32, snap: bool) {
        self.engaged.set(!(self.is_off)(hz, &self.range), snap);
    }

    /// Advances one sample and returns the filtered signal's share, 0..1.
    #[inline]
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> f32 {
        self.engaged.next()
    }
}

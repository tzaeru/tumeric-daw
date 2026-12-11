//! Bloom: the input reaches the tank through taps spread over the bloom time with rising
//! gains, so the energy in the tank swells in over that time instead of arriving at once as
//! sharp early reflections.
//!
//! There are [`TAPS_PER_LINE`] taps per tank line, interleaved across the window: consecutive
//! taps feed consecutive lines, so even a two-second bloom has a tap every 31 ms and a pluck's
//! swell stays smooth instead of breaking into separate bursts. The taps' energies follow a half
//! sine over the window, so the injected energy rises along a raised cosine: softly at first,
//! fastest half way, settling at the end. Their squares sum to one, so the tank receives the
//! same energy whatever the bloom.

use super::network::LINES;
use crate::rng::hash_bipolar;

pub(super) const TAPS_PER_LINE: usize = 4;
pub(super) const TAPS: usize = LINES * TAPS_PER_LINE;
/// How far each tap is nudged from its even place, as a share of the spacing, so the taps never
/// fall into a regular rhythm.
const JITTER: f32 = 0.35;
const SEED: u32 = 0xB100;

/// The line tap `tap` feeds.
pub(super) fn line_of(tap: usize) -> usize {
    tap % LINES
}

/// Where each tap sits in the bloom window, 0..1, in order.
pub(super) fn positions() -> [f32; TAPS] {
    std::array::from_fn(|tap| {
        let nudge = JITTER * hash_bipolar(tap as i64, SEED);
        (tap as f32 + 0.5 + nudge) / TAPS as f32
    })
}

/// Each tap's signed gain: random signs, so the tank receives decorrelated copies.
pub(super) fn gains() -> [f32; TAPS] {
    let energy = positions().map(|u| (std::f32::consts::PI * u).sin());
    let total: f32 = energy.iter().sum();
    std::array::from_fn(|tap| {
        let sign = if hash_bipolar(tap as i64, SEED + 1) < 0.0 {
            -1.0
        } else {
            1.0
        };
        sign * (energy[tap] / total).sqrt()
    })
}

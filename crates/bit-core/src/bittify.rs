//! Bittify: rounds samples to the levels of a signed converter with fewer bits.

use crate::{BITS_RANGE, blend};

/// Quantisation levels per unit of amplitude for a converter with `bits` bits.
///
/// `bits` may be fractional, so the step size changes smoothly while the knob sweeps. A signed
/// N-bit range [-1, 1] holds 2^N steps of size 2^(1-N), which puts levels at k / 2^(N-1).
pub(crate) fn levels_per_unit(bits: f32) -> f32 {
    (BITS_RANGE.clamp(bits) - 1.0).exp2()
}

/// Rounds to the nearest level, halves away from zero. Zero is a level ("mid-tread"), so quiet
/// passages fall silent instead of buzzing between the two levels around zero.
pub(crate) fn quantise(sample: f32, levels_per_unit: f32) -> f32 {
    (sample * levels_per_unit).round() / levels_per_unit
}

pub(crate) fn apply(sample: f32, levels_per_unit: f32, strength: f32) -> f32 {
    blend(sample, quantise(sample, levels_per_unit), strength)
}

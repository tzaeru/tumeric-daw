//! Level conversions and the dry/wet crossfade behind every effect's `mix`.

use std::ops::RangeInclusive;

/// Every effect's `mix`: 0 is all dry, 1 all wet.
pub const MIX: RangeInclusive<f32> = 0.0..=1.0;

/// Decibels to a linear gain factor.
#[inline]
pub fn db_to_gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// A linear gain factor to decibels; silence reads as -200 dB instead of -inf.
#[inline]
pub fn gain_to_db(gain: f32) -> f32 {
    20.0 * gain.max(1e-10).log10()
}

/// Linear dry/wet crossfade: `mix` 0 is all dry, 1 all wet.
#[inline]
pub fn dry_wet(dry: f32, wet: f32, mix: f32) -> f32 {
    dry + (wet - dry) * mix
}

/// The gain a loop of `frames` must have to lose 60 dB in `decay_s` seconds, at `sample_rate`
/// frames a second: the loss per pass in dB is proportional to the loop's length, so every path
/// through a network of such loops falls 60 dB in `decay_s`.
#[inline]
pub fn loop_gain(frames: f32, decay_s: f32, sample_rate: f32) -> f32 {
    10f32.powf(-3.0 * frames / (decay_s * sample_rate))
}

/// Passes through a feedback loop of gain `feedback` until a sound has fallen 60 dB; at least
/// one. Effects use it for their tail length.
pub fn repeats_to_fade(feedback: f32) -> f32 {
    const FLOOR: f32 = 0.001;
    let feedback = feedback.abs();
    if feedback > FLOOR {
        (FLOOR.ln() / feedback.ln()).ceil() + 1.0
    } else {
        1.0
    }
}

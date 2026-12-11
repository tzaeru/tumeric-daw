//! Bit SFX DSP: a lo-fi bit crusher in plain Rust, with no plugin or GUI dependencies.
//!
//! Signal flow: Normalize → Rate → Bittify → Tone → Mix → Output. See
//! `docs/bit-sfx/technical.html`.

mod bittify;
mod filters;
mod history;
mod normalize;
mod processor;
mod rate;
mod settings;
mod tone;

pub use normalize::NormalizeMode;
pub use processor::BitSfx;
pub use settings::{
    BITS_RANGE, BREADTH_RANGE, BittifySettings, HIGH_PASS_RANGE, LOW_PASS_RANGE, NormalizeSettings,
    RATE_RANGE, Range, RateSettings, Settings, ToneSettings, UNIT_RANGE,
};

pub const MAX_CHANNELS: usize = 2;

/// The longest Normalize window, in samples.
pub const MAX_BREADTH: usize = 64;

/// Input samples are limited to ±this (about +24 dBFS) before anything else, and non-finite
/// ones become silence. Real audio never comes near it; a broken sample (say `f32::MAX`) would
/// otherwise wind the Tone filters up so far that they ring for seconds.
pub const INPUT_LIMIT: f32 = 16.0;

/// Frames between input and output. Peak-keep must see a whole window before it can output the
/// window's first sample, so the latency is the longest window less one. It is the same for
/// every setting, so the host never has to re-align anything.
pub const LATENCY: usize = MAX_BREADTH - 1;

/// Moves `amount` of the way from `from` to `to`, returning either end exactly at 0 and 1 so
/// zero strength is a true bypass and full strength hits the target value.
pub(crate) fn blend(from: f32, to: f32, amount: f32) -> f32 {
    if amount <= 0.0 {
        from
    } else if amount >= 1.0 {
        to
    } else {
        from + (to - from) * amount
    }
}

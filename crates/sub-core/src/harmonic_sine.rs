//! The sine with harmonics: `Σ a^(k-1) · sin(kθ)` for k = 1 … M, every harmonic that fits below
//! the band limit, in closed form (Moorer, "The synthesis of complex audio spectra by means of
//! discrete summation formulas", JAES 1976):
//!
//! ```text
//! Σ_{k=1}^{M} a^(k-1) sin(kθ) = (sin θ − a^M · (sin((M+1)θ) − a · sin(Mθ))) / (1 + a² − 2a cos θ)
//! ```
//!
//! Two sines and cosines a sample, however many harmonics there are. `a` is 0 for a pure sine
//! and at most `HARMONICS_MAX_RATIO`, where each harmonic is 1.4 dB below the one beneath it
//! (a saw falls 6 dB per octave instead, so this ends brighter in the low harmonics and darker in
//! the high ones). The sum is scaled by its RMS so that every setting is as loud as the sine.
//!
//! The harmonic that would fit next fades in as the note falls, by how close it is to fitting,
//! so the count changes without a step while the pitch glides. Below about a tenth of the sample
//! rate that harmonic stays under Nyquist, so nothing aliases.

use std::f32::consts::TAU;

use crate::limits;

/// Harmonics up to this fraction of the sample rate (19.2 kHz at 48 kHz).
const BAND_LIMIT: f64 = 0.4;
/// Below this ratio the sum is a plain sine.
const MIN_RATIO: f32 = 1e-4;
/// Past this many harmonics `a^M` is far below audibility for every ratio allowed.
const MAX_HARMONICS: f64 = 512.0;

/// The ratio between neighbouring harmonics for a Harmonics knob value 0..1.
pub fn ratio(harmonics: f32) -> f32 {
    limits::HARMONICS_MAX_RATIO * harmonics.clamp(0.0, 1.0)
}

/// One sample at `phase` (cycles) for a fundamental of `increment` cycles per sample.
pub fn sample(phase: f64, increment: f64, ratio: f32) -> f32 {
    let theta = TAU * phase.rem_euclid(1.0) as f32;
    let fitting = BAND_LIMIT / increment.max(1e-9);
    if ratio < MIN_RATIO || fitting < 2.0 {
        return theta.sin();
    }
    let a = ratio.min(limits::HARMONICS_MAX_RATIO);
    let count = fitting.min(MAX_HARMONICS).floor();
    // The (count + 1)th harmonic's share: 0 when it has only just stopped fitting, 1 when it is
    // about to fit.
    let fade = if count >= MAX_HARMONICS {
        0.0
    } else {
        (fitting - count) as f32
    };
    let m = count as i32;
    let a_m = a.powi(m);
    let (sin, cos) = theta.sin_cos();
    let (sin_m, cos_m) = (TAU * (count * phase).rem_euclid(1.0) as f32).sin_cos();
    let sin_next = sin_m * cos + cos_m * sin;

    let sum = (sin - a_m * (sin_next - a * sin_m)) / (1.0 + a * a - 2.0 * a * cos);
    let top = fade * a_m;
    let power = (1.0 - a_m * a_m) / (1.0 - a * a) + top * top;
    (sum + top * sin_next) / power.sqrt()
}

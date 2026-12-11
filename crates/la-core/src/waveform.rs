//! The synth partial's band-limited waves, as pure functions of the phase `t` (0..1), the phase
//! advance per sample `dt` and the pulse width `width` (0..1).
//!
//! Steps are smoothed with PolyBLEP and corners with PolyBLAMP: polynomial residuals that are
//! non-zero only within one sample either side of the discontinuity.
//! - A step of height `h` (after minus before) gets `h / 2 · poly_blep(t, dt)` added.
//! - A corner where the slope (per unit phase) changes by `Δ` gets `Δ / 2 · dt · poly_blamp`.
//!
//! Both waves are zero-mean at every width.

use crate::limits;
use crate::patch::Wave;

/// One sample of `wave`.
pub(crate) fn sample(wave: Wave, t: f32, dt: f32, width: f32) -> f32 {
    match wave {
        Wave::Square => pulse(t, dt, width),
        Wave::Saw => saw(t, dt, width),
    }
}

/// High for the first part of the cycle: half of it at width 0, `NARROWEST_SQUARE` at 1.
pub(crate) fn pulse(t: f32, dt: f32, width: f32) -> f32 {
    let high = narrowed(0.5, limits::NARROWEST_SQUARE, width).max((2.0 * dt).min(0.5));
    let naive = if t < high { 1.0 } else { -1.0 };
    let band_limited = naive + poly_blep(t, dt) - poly_blep(wrap(t - high), dt);
    band_limited - (2.0 * high - 1.0)
}

/// Rises from -1 to 1 over the first part of the cycle, then drops to -1 and rests there: the
/// whole cycle at width 0 (a plain saw), `NARROWEST_SAW` of it at 1.
pub(crate) fn saw(t: f32, dt: f32, width: f32) -> f32 {
    let rise = narrowed(1.0, limits::NARROWEST_SAW, width).max((2.0 * dt).min(1.0));
    let naive = if t < rise {
        -1.0 + 2.0 * t / rise
    } else {
        -1.0
    };
    let top = wrap(t - rise);
    // The drop of 2 at the end of the rise, and the slope changing by ±2 / rise at both ends.
    let corner = dt / rise;
    let band_limited =
        naive - poly_blep(top, dt) + corner * (poly_blamp(t, dt) - poly_blamp(top, dt));
    band_limited + (1.0 - rise)
}

/// Linear from `widest` at width 0 to `narrowest` at width 1.
fn narrowed(widest: f32, narrowest: f32, width: f32) -> f32 {
    widest + (narrowest - widest) * width.clamp(0.0, 1.0)
}

#[inline]
fn poly_blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        let x = t / dt;
        2.0 * x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + 2.0 * x + 1.0
    } else {
        0.0
    }
}

/// The integral of `poly_blep` over the same window.
#[inline]
fn poly_blamp(t: f32, dt: f32) -> f32 {
    if t < dt {
        let x = 1.0 - t / dt;
        x * x * x / 3.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt + 1.0;
        x * x * x / 3.0
    } else {
        0.0
    }
}

/// Into 0..1, for `x` within one cycle of it (a plain comparison, not a library `floor`).
#[inline]
fn wrap(x: f32) -> f32 {
    if x < 0.0 {
        x + 1.0
    } else if x >= 1.0 {
        x - 1.0
    } else {
        x
    }
}

//! Polynomial band-limiting residuals (PolyBLEP for steps, PolyBLAMP for corners).
//!
//! `t` is the phase (0..1) relative to the discontinuity, `dt` the phase advance per sample. The
//! residuals are non-zero only within one sample on either side of the discontinuity.
//! - A step of height `h` (value after minus value before) is corrected by adding
//!   `h / 2 · poly_blep(t, dt)`.
//! - A corner where the slope (per unit phase) changes by `Δ` is corrected by adding
//!   `Δ / 2 · dt · poly_blamp(t, dt)`.

#[inline]
pub(crate) fn poly_blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        blep_after(t / dt)
    } else if t > 1.0 - dt {
        blep_before((t - 1.0) / dt)
    } else {
        0.0
    }
}

/// Residual just after a step, `x` in 0..1 samples.
#[inline]
pub(crate) fn blep_after(x: f32) -> f32 {
    2.0 * x - x * x - 1.0
}

/// Residual just before a step, `x` in -1..0 samples.
#[inline]
pub(crate) fn blep_before(x: f32) -> f32 {
    x * x + 2.0 * x + 1.0
}

/// The integral of `poly_blep` over the same window.
#[inline]
pub(crate) fn poly_blamp(t: f32, dt: f32) -> f32 {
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

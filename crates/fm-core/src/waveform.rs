//! Band-limited periodic waveforms with a shape control.
//!
//! Each function takes the lookup phase `t` (0..1), the phase advance per sample `dt` (0..0.5)
//! and the shape (0..1). At shape 0 every waveform is the plain textbook wave with its
//! fundamental in phase with the sine, and every wave is zero-mean. Shape sweeps exponentially,
//! so equal steps change the brightness about equally.

use std::f32::consts::TAU;

use crate::blep::{blep_after, blep_before, poly_blamp, poly_blep};

/// Shape-1 extremes, as fractions of the cycle (or the sync ratio for the saw).
const SINE_NARROWEST: f32 = 0.02;
const TRIANGLE_NARROWEST: f32 = 0.02;
const SAW_MAX_SYNC: f32 = 8.0;
const PULSE_NARROWEST: f32 = 0.01;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Waveform {
    /// Shape: phase distortion (Casio CZ style). The rising half of the cycle is squeezed from
    /// 50 % to 2 % of the period, turning the sine into a bright saw-like wave without corners.
    /// Each shape step narrows it by the same factor; likewise for the other waveforms.
    #[default]
    Sine,
    /// Shape: skew. The falling part shrinks from 50 % to 2 % of the period: triangle to ramp.
    Triangle,
    /// Shape: hard sync to the operator's own cycle. The synced saw runs at 1× to 8× the
    /// operator frequency (one octave per third of the range) and restarts every cycle.
    Saw,
    /// Shape: pulse width, from 50 % down to 1 %.
    Square,
    /// Sample-and-hold noise clocked at 256× the operator frequency at shape 0, down to 1× at
    /// shape 1, so it follows the note like NES-style pitched noise.
    Noise,
}

impl Waveform {
    pub const ALL: [Self; 5] = [
        Self::Sine,
        Self::Triangle,
        Self::Saw,
        Self::Square,
        Self::Noise,
    ];
}

pub(crate) fn sine(t: f32, dt: f32, shape: f32) -> f32 {
    let rise = sweep(0.5, SINE_NARROWEST, shape).max((2.0 * dt).min(0.5));
    let q = wrap(t + 0.25);
    let warped = if q < rise {
        0.5 * q / rise
    } else {
        0.5 + 0.5 * (q - rise) / (1.0 - rise)
    };
    -(TAU * warped).cos()
}

pub(crate) fn triangle(t: f32, dt: f32, shape: f32) -> f32 {
    let fall = sweep(0.5, TRIANGLE_NARROWEST, shape).max((2.0 * dt).min(0.5));
    let rise = 1.0 - fall;
    let t = wrap(t + 0.25);
    let naive = if t < rise {
        -1.0 + 2.0 * t / rise
    } else {
        1.0 - 2.0 * (t - rise) / (1.0 - rise)
    };
    // Slope changes by ±2 / (rise · (1 - rise)) at the trough (t = 0) and the peak (t = rise).
    let corner = dt / (rise * (1.0 - rise));
    naive + corner * (poly_blamp(t, dt) - poly_blamp(wrap(t - rise), dt))
}

pub(crate) fn saw(t: f32, dt: f32, shape: f32) -> f32 {
    let ratio = sweep(1.0, SAW_MAX_SYNC, shape);
    let master = wrap(t + 0.5);
    let slave_phase = master * ratio;
    let cycles = slave_phase.floor();
    let slave = slave_phase - cycles;
    let slave_dt = dt * ratio;
    let mut out = 2.0 * slave - 1.0;

    // The synced saw's own resets inside the operator cycle drop by 2.
    if cycles >= 1.0 && slave < slave_dt {
        out -= blep_after(slave / slave_dt);
    }
    if cycles + 1.0 < ratio && slave > 1.0 - slave_dt {
        out -= blep_before((slave - 1.0) / slave_dt);
    }

    // At the operator's cycle start the wave drops from where the synced saw got to back to -1.
    let end = ratio - ratio.ceil() + 1.0;
    out -= end * poly_blep(master, dt);

    // The last, partial synced cycle carries a DC offset.
    out - end * (end - 1.0) / ratio
}

pub(crate) fn pulse(t: f32, dt: f32, shape: f32) -> f32 {
    let width = sweep(0.5, PULSE_NARROWEST, shape).max((2.0 * dt).min(0.5));
    let naive = if t < width { 1.0 } else { -1.0 };
    let band_limited = naive + poly_blep(t, dt) - poly_blep(wrap(t - width), dt);
    // Remove the DC offset, as if AC-coupled, so a narrow pulse does not detune true FM.
    band_limited - (2.0 * width - 1.0)
}

/// Exponential from `from` (shape 0) to `to` (shape 1). Brightness follows the inverse of a
/// segment's width, so equal shape steps give roughly equal steps in brightness.
fn sweep(from: f32, to: f32, shape: f32) -> f32 {
    from * (to / from).powf(shape)
}

#[inline]
pub(crate) fn wrap(x: f32) -> f32 {
    x - x.floor()
}

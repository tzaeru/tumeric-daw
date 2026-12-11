//! Stiffness: a chain of identical first-order allpass sections whose delay falls with
//! frequency, so the string's partials stretch upwards like a stiff string's,
//! `f_n = n f √(1 + B n²) / √(1 + B)` with the fundamental held at the note.
//!
//! The coefficient is found by bisection so that the loop's partial at a reference harmonic
//! (the eighth, or the last below 8 kHz) lands where B puts it, with the fundamental
//! tuned exactly. Below it the partials follow within a few cents for the B range offered (B
//! fitted to the first eight partials is within 5 % of the setting); well above it the chain
//! stretches less than an ideal stiff string would.

use std::f64::consts::{PI, TAU};

/// Allpass sections in the chain.
pub const SECTIONS: usize = 6;
/// The reference harmonic is the highest up to this one...
const REFERENCE_HARMONIC: f64 = 8.0;
/// ...and below this frequency.
const REFERENCE_HZ: f64 = 8_000.0;
/// Enough for an f32 coefficient.
const BISECTION_STEPS: usize = 26;

/// Phase lag in radians of one section `(a + z⁻¹) / (1 + a z⁻¹)` at `omega`.
pub fn section_lag(omega: f64, coefficient: f64) -> f64 {
    omega - 2.0 * (coefficient * omega.sin()).atan2(1.0 + coefficient * omega.cos())
}

/// The chain's phase delay in samples at `omega`; a coefficient of 0 bypasses it.
pub fn chain_delay(omega: f32, coefficient: f32) -> f32 {
    if coefficient == 0.0 {
        return 0.0;
    }
    let omega = omega.max(1e-6) as f64;
    (SECTIONS as f64 * section_lag(omega, coefficient as f64) / omega) as f32
}

/// Where stiffness `b` puts partial `n` of a note, as a multiple of the note's frequency.
pub fn partial_ratio(n: f64, b: f64) -> f64 {
    n * (1.0 + b * n * n).sqrt() / (1.0 + b).sqrt()
}

/// The section coefficient (-1..0) for stiffness `b` on a note at `frequency`, given the lag
/// of the rest of the loop (`other_lag`, radians at any frequency, without the delay line).
/// The chain's delay at the fundamental stays within `max_delay` samples, which limits the
/// stretch on the highest notes.
pub fn design(
    frequency: f32,
    b: f32,
    sample_rate: f32,
    max_delay: f32,
    other_lag: impl Fn(f64) -> f64,
) -> f32 {
    let b = b as f64;
    if b <= 0.0 {
        return 0.0;
    }
    let omega0 = TAU * frequency as f64 / sample_rate as f64;
    let harmonic = (REFERENCE_HZ / frequency as f64)
        .floor()
        .min(REFERENCE_HARMONIC);
    let harmonic = (2..=harmonic as usize)
        .rev()
        .map(|n| n as f64)
        .find(|&n| omega0 * partial_ratio(n, b) < 0.9 * PI);
    let Some(harmonic) = harmonic else {
        return 0.0;
    };
    let omega_k = omega0 * partial_ratio(harmonic, b);
    let sections = SECTIONS as f64;
    // The whole loop's lag at the reference partial, with the delay line set so that the
    // fundamental's lag is one cycle: a whole number of cycles there means the partial sits
    // at omega_k. Positive while the chain stretches too little.
    let (other0, other_k) = (other_lag(omega0), other_lag(omega_k));
    let excess = |a: f64| {
        let line = (TAU - other0 - sections * section_lag(omega0, a)) / omega0;
        omega_k * line + other_k + sections * section_lag(omega_k, a) - TAU * harmonic
    };
    let (mut low, mut high) = (-0.9995, 0.0);
    if excess(low) > 0.0 {
        high = low;
    }
    for _ in 0..BISECTION_STEPS {
        let middle = 0.5 * (low + high);
        if excess(middle) < 0.0 {
            low = middle;
        } else {
            high = middle;
        }
    }
    let coefficient = 0.5 * (low + high);
    // Too long for the note: the coefficient whose chain delay is exactly the most allowed.
    let allowed = (max_delay as f64 / sections).max(1.0);
    if section_lag(omega0, coefficient) / omega0 > allowed {
        return coefficient_for_delay(allowed, omega0) as f32;
    }
    coefficient as f32
}

/// The first-order allpass coefficient with phase delay `delay` samples at `omega`.
pub fn coefficient_for_delay(delay: f64, omega: f64) -> f64 {
    ((1.0 - delay) * omega / 2.0).sin() / ((1.0 + delay) * omega / 2.0).sin()
}

/// The running chain.
#[derive(Clone, Copy, Debug, Default)]
pub struct Dispersion {
    coefficient: f32,
    /// Each section's previous input and output.
    state: [(f32, f32); SECTIONS],
}

impl Dispersion {
    pub fn set_coefficient(&mut self, coefficient: f32) {
        self.coefficient = coefficient;
    }

    #[inline]
    pub fn process(&mut self, mut x: f32) -> f32 {
        let a = self.coefficient;
        if a == 0.0 {
            return x;
        }
        for (x1, y1) in &mut self.state {
            let y = a * (x - *y1) + *x1;
            *x1 = x;
            *y1 = y;
            x = y;
        }
        x
    }

    pub fn reset(&mut self) {
        self.state = [(0.0, 0.0); SECTIONS];
    }
}

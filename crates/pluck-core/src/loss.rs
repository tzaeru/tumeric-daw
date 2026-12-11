//! The loop's loss filter: a one-pole low-pass `b / (1 - p z⁻¹)` that sets how fast each
//! partial decays.
//!
//! The design follows a decay rate that grows with the square of frequency, as viscous and
//! air damping do: partial `f` loses `β (1 + (f² − f₀²) / f_d²)` dB a second, where `β = 60 /
//! T60` and `f_d`, the damping frequency, is where the highs decay twice as fast as the
//! fundamental. The pole matches the quadratic term at low frequencies; the gain then puts the
//! fundamental's decay exactly at T60, whatever the pitch.
//!
//! A low-pass gains more at DC than at the fundamental, and the loop's DC mode decays at the DC
//! gain. That is held to a T60 of at most [`DC_DECAY_FACTOR`] times the fundamental's, so no
//! design leaves a DC offset ringing for long after the note.

use std::f64::consts::{LN_10, PI};

/// The loop's DC mode decays at least this fraction as fast as the fundamental: its T60 is at
/// most this many times the design's.
pub const DC_DECAY_FACTOR: f64 = 3.0;
/// The damping frequency at Damping 0 and 1.
const DAMPING_HZ_LOW: f64 = 150.0;
const DAMPING_HZ_HIGH: f64 = 25_000.0;

/// One design: the filter coefficients and its phase delay at the fundamental.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LossDesign {
    pub gain: f32,
    pub pole: f32,
    /// Phase delay at the fundamental, in samples.
    pub delay: f32,
}

impl LossDesign {
    pub const LOSSLESS: Self = Self {
        gain: 1.0,
        pole: 0.0,
        delay: 0.0,
    };

    /// `t60` is the fundamental's decay time; `damping_hz` where the highs decay twice as fast.
    /// `extra_gain` (≥ 1) makes up for other losses in the loop at the fundamental, and
    /// `max_delay` caps the filter's phase delay.
    pub fn new(
        frequency: f32,
        t60: f32,
        damping_hz: f32,
        sample_rate: f32,
        extra_gain: f32,
        max_delay: f32,
    ) -> Self {
        let (f0, fs) = (frequency as f64, sample_rate as f64);
        let omega = 2.0 * PI * f0 / fs;
        let rate = 60.0 / t60.max(1e-3) as f64;
        let quadratic = rate / (damping_hz as f64).powi(2);
        // a/(1+a)² = -c for the pole a = -p, from the series of |H|² near DC.
        let c = quadratic * fs * fs * LN_10 / (40.0 * PI * PI * f0);
        let mut pole = if c < 1e-6 {
            c
        } else {
            ((2.0 * c + 1.0) - (4.0 * c + 1.0).sqrt()) / (2.0 * c)
        };
        // Phase delay at DC is p / (1 - p), the most it reaches.
        let max_delay = max_delay.max(0.0) as f64;
        pole = pole.min(max_delay / (1.0 + max_delay));
        let dc_most = 10f64.powf(-rate / (20.0 * f0 * DC_DECAY_FACTOR));
        let target = (10f64.powf(-rate / (20.0 * f0)) * extra_gain as f64).min(dc_most);
        let response = |p: f64| (1.0 - 2.0 * p * omega.cos() + p * p).sqrt();
        if target * response(pole) / (1.0 - pole) > dc_most {
            pole = largest_pole(target, dc_most, omega);
        }
        let b = target * response(pole);
        Self {
            gain: b as f32,
            pole: pole as f32,
            delay: phase_delay(pole, omega) as f32,
        }
    }

    /// Phase delay at `omega` radians per sample.
    pub fn delay_at(&self, omega: f32) -> f32 {
        phase_delay(self.pole as f64, omega as f64) as f32
    }

    /// Gain at `omega` radians per sample.
    pub fn magnitude(&self, omega: f32) -> f32 {
        let (p, w) = (self.pole as f64, omega as f64);
        (self.gain as f64 / (1.0 - 2.0 * p * w.cos() + p * p).sqrt()) as f32
    }
}

/// The damping frequency for Damping 0..1, evenly in octaves from 25 kHz down to 150 Hz.
pub fn damping_hz(damping: f32) -> f32 {
    let damping = damping.clamp(0.0, 1.0) as f64;
    (DAMPING_HZ_HIGH * (DAMPING_HZ_LOW / DAMPING_HZ_HIGH).powf(damping)) as f32
}

/// The pole at which a filter with gain `target` at `omega` has a DC gain of exactly `dc`: the
/// strongest low-pass the loop can take without its DC mode outlasting the note.
fn largest_pole(target: f64, dc: f64, omega: f64) -> f64 {
    let (g2, t2) = (dc * dc, target * target);
    let a = g2 - t2;
    let b = g2 - t2 * omega.cos();
    if a <= 0.0 {
        return 0.0;
    }
    ((b - (b * b - a * a).max(0.0).sqrt()) / a).clamp(0.0, 0.999)
}

fn phase_delay(pole: f64, omega: f64) -> f64 {
    if omega <= 0.0 {
        return pole / (1.0 - pole);
    }
    (pole * omega.sin()).atan2(1.0 - pole * omega.cos()) / omega
}

/// The running filter.
#[derive(Clone, Copy, Debug, Default)]
pub struct LossFilter {
    state: f32,
}

impl LossFilter {
    #[inline]
    pub fn process(&mut self, x: f32, gain: f32, pole: f32) -> f32 {
        self.state = gain * x + pole * self.state;
        self.state
    }

    pub fn reset(&mut self) {
        self.state = 0.0;
    }
}

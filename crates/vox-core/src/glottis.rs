//! The vocal folds: one glottal pulse per period, after the Liljencrants-Fant model.
//!
//! The pulse is the derivative of the air flow through the folds, which is what the mouth
//! radiates. One number shapes it, Fant's Rd (1995): a low Rd is a pressed voice, the folds
//! shut long and hard and the sound bright; a high one a lax voice, nearly a sine. Each period
//! can differ a little from the last (jitter, shimmer), and creak weakens and delays every
//! other pulse, which at its extreme drops the voice an octave into vocal fry.

use std::f32::consts::TAU;

use fx_core::rng::Rng;

pub const RD_MIN: f32 = 0.3;
pub const RD_MAX: f32 = 2.7;
/// A new pulse shape is solved when Rd has moved this far.
const RD_STEP: f32 = 0.01;
/// Fant's regression gives the return phase (how gently the folds finish closing) of an
/// average speaker's relaxed voice, which leaves the upper formants some 15 dB weaker than
/// in measured vowels. A voice that carries closes more sharply: up to this Rd the return
/// phase is this share of the regression's, growing to all of it for the laxest voice.
const SHARP_RETURN: f64 = 0.35;
/// The return phase never gets shorter than this many samples.
const SHORTEST_RETURN_SAMPLES: f32 = 0.5;
const SHARP_UP_TO_RD: f64 = 0.8;
/// At full creak the weak pulse of each pair is this much quieter...
const CREAK_DEPTH: f32 = 0.9;
/// ...and the two periods of a pair differ by this share of their length.
const CREAK_SKEW: f32 = 0.2;

/// One period of the LF pulse over time 0..1, its closing spike at -1.
#[derive(Clone, Copy, Debug)]
pub struct LfPulse {
    /// The end of the open phase, where the folds snap shut.
    te: f32,
    /// The open phase is a growing sine: `-exp(growth * (t - te)) * sin(omega * t) / sin(omega * te)`.
    growth: f32,
    omega: f32,
    over_sin_te: f32,
    /// The return phase decays as `exp(-decay * (t - te))`, offset and scaled to end at 0.
    decay: f32,
    return_offset: f32,
    return_scale: f32,
}

impl LfPulse {
    pub fn new(rd: f32) -> Self {
        Self::with_shortest_return(rd, 0.0)
    }

    /// The return phase's time constant as a share of the period, at least `shortest`.
    pub fn return_time(rd: f32, shortest: f32) -> f32 {
        let rd = clamp_rd(rd);
        let sharpness = ((rd - SHARP_UP_TO_RD) / (RD_MAX as f64 - SHARP_UP_TO_RD)).clamp(0.0, 1.0);
        let share = SHARP_RETURN + (1.0 - SHARP_RETURN) * sharpness;
        (share * regression_ra(rd)).max(shortest as f64).min(0.15) as f32
    }

    /// A pulse whose return phase lasts at least `shortest` of the period: at high pitches a
    /// sharper closure than about half a sample would only alias.
    pub fn with_shortest_return(rd: f32, shortest: f32) -> Self {
        let ta = Self::return_time(rd, shortest) as f64;
        let rd = clamp_rd(rd);
        // Fant's regressions from Rd to the pulse's timing ratios.
        let ra = regression_ra(rd);
        let rk = (22.4 + 11.8 * rd) / 100.0;
        let rg = rk / (4.0 * (0.11 * rd / (0.5 + 1.2 * rk) - ra));
        let tp = 1.0 / (2.0 * rg);
        let te = tp * (1.0 + rk);
        let closing = 1.0 - te;

        // decay * ta = 1 - exp(-decay * closing)
        let mut decay = 1.0 / ta;
        for _ in 0..40 {
            decay = (1.0 - (-decay * closing).exp()) / ta;
        }
        let end = (-decay * closing).exp();
        let return_area = -((1.0 - end) / decay - closing * end) / (decay * ta);

        // The growth that makes the whole period's flow return to where it started.
        let omega = std::f64::consts::PI / tp;
        let (sin_te, cos_te) = (omega * te).sin_cos();
        let open_area = |growth: f64| {
            -(growth * sin_te - omega * cos_te + omega * (-growth * te).exp())
                / ((growth * growth + omega * omega) * sin_te)
        };
        let (mut low, mut high) = (-60.0, 400.0);
        for _ in 0..60 {
            let middle = 0.5 * (low + high);
            if open_area(middle) + return_area > 0.0 {
                low = middle;
            } else {
                high = middle;
            }
        }

        Self {
            te: te as f32,
            growth: (0.5 * (low + high)) as f32,
            omega: omega as f32,
            over_sin_te: (1.0 / sin_te) as f32,
            decay: decay as f32,
            return_offset: end as f32,
            return_scale: (1.0 / (decay * ta)) as f32,
        }
    }

    /// The pulse at `phase` 0..1.
    #[inline]
    pub fn at(&self, phase: f32) -> f32 {
        if phase < self.te {
            -(self.growth * (phase - self.te)).exp() * (self.omega * phase).sin() * self.over_sin_te
        } else {
            -self.return_scale * ((-self.decay * (phase - self.te)).exp() - self.return_offset)
        }
    }

    /// How open the folds are at `phase`, 0..1: breath noise is loudest mid-opening.
    #[inline]
    pub fn opening(&self, phase: f32) -> f32 {
        if phase < self.te {
            0.5 - 0.5 * (TAU * phase / self.te).cos()
        } else {
            0.0
        }
    }

    /// The open phase as a share of the period.
    pub fn open_quotient(&self) -> f32 {
        self.te
    }
}

fn clamp_rd(rd: f32) -> f64 {
    if rd.is_nan() {
        1.0
    } else {
        rd.clamp(RD_MIN, RD_MAX) as f64
    }
}

fn regression_ra(rd: f64) -> f64 {
    (-1.0 + 4.8 * rd) / 100.0
}

/// How the folds vibrate at the moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Folds {
    pub rd: f32,
    /// Random period variation, as a share of the period.
    pub jitter: f32,
    /// Random level variation between periods.
    pub shimmer: f32,
    /// 0..1.
    pub creak: f32,
}

pub struct Glottis {
    pulse: LfPulse,
    built_rd: f32,
    built_return: f32,
    phase: f32,
    /// This period's length relative to the nominal one, and its level.
    stretch: f32,
    level: f32,
    weak: bool,
    rng: Rng,
}

impl Glottis {
    pub fn new(seed: u32) -> Self {
        Self {
            pulse: LfPulse::new(1.0),
            built_rd: 1.0,
            built_return: LfPulse::return_time(1.0, 0.0),
            phase: 0.0,
            stretch: 1.0,
            level: 1.0,
            weak: false,
            rng: Rng::new(seed),
        }
    }

    /// Starts over at the beginning of a period.
    pub fn restart(&mut self, seed: u32) {
        self.phase = 0.0;
        self.stretch = 1.0;
        self.level = 1.0;
        self.weak = false;
        self.rng = Rng::new(seed);
    }

    /// One sample of the pulse and of the folds' opening; `cycles` is the fundamental in
    /// cycles per sample.
    #[inline]
    pub fn next(&mut self, cycles: f32, folds: &Folds) -> (f32, f32) {
        self.phase += cycles / self.stretch;
        if self.phase >= 1.0 {
            self.phase -= self.phase.floor();
            self.begin_period(cycles, folds);
        }
        (
            self.level * self.pulse.at(self.phase),
            self.pulse.opening(self.phase),
        )
    }

    fn begin_period(&mut self, cycles: f32, folds: &Folds) {
        // Creaky folds are pressed together.
        let rd = folds.rd + (0.5 - folds.rd).min(0.0) * 0.6 * folds.creak;
        let shortest = SHORTEST_RETURN_SAMPLES * cycles;
        let return_time = LfPulse::return_time(rd, shortest);
        let moved = (return_time - self.built_return).abs() > 0.1 * self.built_return;
        if (rd - self.built_rd).abs() >= RD_STEP || moved {
            self.pulse = LfPulse::with_shortest_return(rd, shortest);
            self.built_rd = rd;
            self.built_return = return_time;
        }
        self.weak = !self.weak;
        let side = if self.weak { 1.0 } else { -1.0 };
        let stretch =
            1.0 + folds.jitter * self.rng.next_bipolar() + side * CREAK_SKEW * folds.creak;
        self.stretch = stretch.max(0.25);
        let shimmer = 1.0 + folds.shimmer * self.rng.next_bipolar();
        let creak = if self.weak {
            1.0 - CREAK_DEPTH * folds.creak
        } else {
            1.0
        };
        self.level = (shimmer * creak).max(0.0);
    }
}

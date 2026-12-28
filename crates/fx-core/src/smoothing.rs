//! Parameter smoothing: a linear glide to each new target over a fixed time, so knob moves and
//! automation never step the signal.

use crate::gain::db_to_gain;
use crate::tempo::ms_to_samples;

/// Glide time for most parameters.
pub const SMOOTHING_MS: f32 = 20.0;

#[derive(Clone, Copy, Debug)]
pub struct Smoother {
    current: f32,
    target: f32,
    step: f32,
    remaining: u32,
    length: u32,
}

impl Smoother {
    /// Starts settled at `value`, gliding over [`SMOOTHING_MS`] at `sample_rate`.
    pub fn new(value: f32, sample_rate: f32) -> Self {
        Self {
            current: value,
            target: value,
            step: 0.0,
            remaining: 0,
            length: 1,
        }
        .with_time(SMOOTHING_MS, sample_rate)
    }

    /// A different glide time.
    pub fn with_time(mut self, ms: f32, sample_rate: f32) -> Self {
        self.length = ms_to_samples(ms, sample_rate).round().max(1.0) as u32;
        self
    }

    /// Glides from the current value to `target`.
    pub fn set_target(&mut self, target: f32) {
        if target == self.target {
            return;
        }
        self.target = target;
        self.remaining = self.length;
        self.step = (target - self.current) / self.length as f32;
    }

    /// Jumps to `value` at once.
    pub fn snap(&mut self, value: f32) {
        self.current = value;
        self.target = value;
        self.step = 0.0;
        self.remaining = 0;
    }

    /// Glides to `target`, or jumps there when `snap` is set.
    pub fn set(&mut self, target: f32, snap: bool) {
        if snap {
            self.snap(target);
        } else {
            self.set_target(target);
        }
    }

    /// Advances one sample and returns the value.
    #[inline]
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> f32 {
        if self.remaining > 0 {
            self.remaining -= 1;
            self.current = if self.remaining == 0 {
                self.target
            } else {
                self.current + self.step
            };
        }
        self.current
    }

    #[inline]
    pub fn value(&self) -> f32 {
        self.current
    }

    pub fn target(&self) -> f32 {
        self.target
    }

    pub fn is_moving(&self) -> bool {
        self.remaining > 0
    }
}

/// A level in decibels that glides like a [`Smoother`], read as a gain. The gain is only worked
/// out again when the level has moved: a power per sample costs more than most of what an
/// effect does with it.
#[derive(Clone, Copy, Debug)]
pub struct GainSmoother {
    db: Smoother,
    /// The level `gain` is of.
    at: f32,
    gain: f32,
}

impl GainSmoother {
    /// Starts settled at `db`.
    pub fn new(db: f32, sample_rate: f32) -> Self {
        Self {
            db: Smoother::new(db, sample_rate),
            at: db,
            gain: db_to_gain(db),
        }
    }

    /// Glides to `db`, or jumps there when `snap` is set.
    pub fn set(&mut self, db: f32, snap: bool) {
        self.db.set(db, snap);
    }

    /// Advances one sample and returns the gain.
    #[inline]
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> f32 {
        let db = self.db.next();
        if db != self.at {
            self.at = db;
            self.gain = db_to_gain(db);
        }
        self.gain
    }
}

/// The coefficient of a one-pole follower that covers 63 % of a step (one time constant) in
/// `ms`: `value = target + (value - target) * coefficient` each sample. The compressor's and
/// the ducker's attack and release.
pub fn time_constant(ms: f32, sample_rate: f32) -> f32 {
    (-1000.0 / (ms * sample_rate)).exp()
}

/// An on/off switch that fades between 0 and 1 over a fixed time instead of jumping, for
/// bypassing a filter at the end of its range without a click.
#[derive(Clone, Copy, Debug)]
pub struct Engagement {
    on: bool,
    amount: f32,
    step: f32,
}

impl Engagement {
    /// Starts settled off, fading over `ms` at `sample_rate`.
    pub fn new(ms: f32, sample_rate: f32) -> Self {
        Self {
            on: false,
            amount: 0.0,
            step: 1.0 / ms_to_samples(ms, sample_rate).max(1.0),
        }
    }

    /// Fades on or off, or jumps there when `snap` is set.
    pub fn set(&mut self, on: bool, snap: bool) {
        self.on = on;
        if snap {
            self.amount = if on { 1.0 } else { 0.0 };
        }
    }

    /// Advances one sample and returns how far on it is, 0..1.
    #[inline]
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> f32 {
        self.amount = if self.on {
            (self.amount + self.step).min(1.0)
        } else {
            (self.amount - self.step).max(0.0)
        };
        self.amount
    }
}

//! Tumeric Compressor: peak-sensing and stereo-linked, with a soft-knee gain computer in dB.
//!
//! The louder channel's peak sets one gain for both channels, so the stereo image holds still.
//! The gain computer follows Giannoulis, Massberg and Reiss, "Digital Dynamic Range Compressor
//! Design" (JAES 2012): the static curve is computed from the instantaneous level and the gain
//! reduction is then smoothed with separate attack and release time constants. `attack` and
//! `release` are those time constants: after a step the gain covers 63 % of the way.
//!
//! With `sidechain` on it detects from the sidechain key instead of its own input (classic
//! sidechain compression); without a key it then leaves the input alone.

use std::ops::RangeInclusive;

use crate::effect::{StereoEffect, Transport, clamp, finite, key_sample};
use crate::gain::{MIX, db_to_gain, dry_wet, gain_to_db};
use crate::smoothing::{Smoother, time_constant};

pub const THRESHOLD_DB: RangeInclusive<f32> = -60.0..=0.0;
/// At its maximum the ratio is infinite: the compressor limits.
pub const RATIO: RangeInclusive<f32> = 1.0..=20.0;
pub const ATTACK_MS: RangeInclusive<f32> = 0.1..=200.0;
pub const RELEASE_MS: RangeInclusive<f32> = 5.0..=2_000.0;
pub const KNEE_DB: RangeInclusive<f32> = 0.0..=12.0;
pub const MAKEUP_DB: RangeInclusive<f32> = 0.0..=24.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompressorSettings {
    pub threshold_db: f32,
    pub ratio: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    pub knee_db: f32,
    pub makeup_db: f32,
    /// 0 is the dry input, 1 fully compressed; in between is parallel compression.
    pub mix: f32,
    /// Detect from the sidechain key instead of the input.
    pub sidechain: bool,
}

impl Default for CompressorSettings {
    fn default() -> Self {
        Self {
            threshold_db: -18.0,
            ratio: 4.0,
            attack_ms: 10.0,
            release_ms: 150.0,
            knee_db: 3.0,
            makeup_db: 0.0,
            mix: 1.0,
            sidechain: false,
        }
    }
}

/// Whether `ratio` is at the top of its range, where the compressor limits. The top covers what
/// a one-decimal display rounds to it, so whatever reads as the top limits.
pub fn ratio_limits(ratio: f32) -> bool {
    ratio >= RATIO.end() - 0.05
}

/// The static curve: the output level for an input level, both in dB.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GainComputer {
    threshold_db: f32,
    /// 1/ratio: 0 at the top of the ratio range, where the compressor limits.
    slope: f32,
    knee_db: f32,
}

impl GainComputer {
    pub fn new(threshold_db: f32, ratio: f32, knee_db: f32) -> Self {
        let ratio = clamp(ratio, &RATIO);
        Self {
            threshold_db: clamp(threshold_db, &THRESHOLD_DB),
            slope: if ratio_limits(ratio) {
                0.0
            } else {
                1.0 / ratio
            },
            knee_db: clamp(knee_db, &KNEE_DB),
        }
    }

    pub fn output_db(&self, input_db: f32) -> f32 {
        let over = input_db - self.threshold_db;
        let half_knee = self.knee_db / 2.0;
        if over <= -half_knee {
            input_db
        } else if over < half_knee {
            // Quadratic through the knee, meeting both straight lines with matching slope.
            let into_knee = over + half_knee;
            input_db + (self.slope - 1.0) * into_knee * into_knee / (2.0 * self.knee_db)
        } else {
            self.threshold_db + over * self.slope
        }
    }

    /// Gain change in dB (zero or negative) for an input level.
    pub fn gain_db(&self, input_db: f32) -> f32 {
        self.output_db(input_db) - input_db
    }
}

/// One-pole coefficients for the attack and release.
#[derive(Clone, Copy, PartialEq)]
struct Timing {
    attack: f32,
    release: f32,
}

impl Timing {
    fn new(attack_ms: f32, release_ms: f32, sample_rate: f32) -> Self {
        Self {
            attack: time_constant(clamp(attack_ms, &ATTACK_MS), sample_rate),
            release: time_constant(clamp(release_ms, &RELEASE_MS), sample_rate),
        }
    }
}

/// Tumeric Compressor for one stereo pair. Never allocates, locks or panics.
pub struct Compressor {
    sample_rate: f32,
    settings: CompressorSettings,
    timing: Timing,
    threshold_db: Smoother,
    ratio: Smoother,
    knee_db: Smoother,
    makeup_db: Smoother,
    mix: Smoother,
    primed: bool,
    /// Smoothed gain change in dB, zero or negative.
    gain_db: f32,
}

impl Compressor {
    /// The current gain reduction in dB, as a positive number, for a meter.
    pub fn gain_reduction_db(&self) -> f32 {
        -self.gain_db
    }

    /// Compresses `left` and `right`, detecting from the key while `sidechain` is on.
    fn compress(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        key_left: &[f32],
        key_right: &[f32],
    ) {
        let sidechain = self.settings.sidechain;
        for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
            (*l, *r) = (finite(*l), finite(*r));
            let computer = GainComputer::new(
                self.threshold_db.next(),
                self.ratio.next(),
                self.knee_db.next(),
            );
            let peak = if sidechain {
                key_sample(key_left, i)
                    .abs()
                    .max(key_sample(key_right, i).abs())
            } else {
                l.abs().max(r.abs())
            };
            let level_db = gain_to_db(peak);
            let target_db = computer.gain_db(level_db);

            let coefficient = if target_db < self.gain_db {
                self.timing.attack
            } else {
                self.timing.release
            };
            self.gain_db = target_db + (self.gain_db - target_db) * coefficient;
            if self.gain_db > -1e-6 {
                self.gain_db = 0.0;
            }

            let wet_gain = db_to_gain(self.gain_db + self.makeup_db.next());
            let gain = dry_wet(1.0, wet_gain, self.mix.next());
            *l *= gain;
            *r *= gain;
        }
    }
}

impl StereoEffect for Compressor {
    type Settings = CompressorSettings;

    fn new(sample_rate: f32) -> Self {
        let defaults = CompressorSettings::default();
        let smoother = |value| Smoother::new(value, sample_rate);
        Self {
            sample_rate,
            settings: defaults,
            timing: Timing::new(defaults.attack_ms, defaults.release_ms, sample_rate),
            threshold_db: smoother(defaults.threshold_db),
            ratio: smoother(defaults.ratio),
            knee_db: smoother(defaults.knee_db),
            makeup_db: smoother(defaults.makeup_db),
            mix: smoother(defaults.mix),
            primed: false,
            gain_db: 0.0,
        }
    }

    fn reset(&mut self) {
        self.gain_db = 0.0;
        self.primed = false;
    }

    fn set(&mut self, settings: &CompressorSettings) {
        let snap = !self.primed;
        self.primed = true;
        if settings.attack_ms != self.settings.attack_ms
            || settings.release_ms != self.settings.release_ms
        {
            self.timing = Timing::new(settings.attack_ms, settings.release_ms, self.sample_rate);
        }
        self.settings = *settings;
        self.threshold_db
            .set(clamp(settings.threshold_db, &THRESHOLD_DB), snap);
        self.ratio.set(clamp(settings.ratio, &RATIO), snap);
        self.knee_db.set(clamp(settings.knee_db, &KNEE_DB), snap);
        self.makeup_db
            .set(clamp(settings.makeup_db, &MAKEUP_DB), snap);
        self.mix.set(clamp(settings.mix, &MIX), snap);
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _transport: &Transport) {
        self.compress(left, right, &[], &[]);
    }

    fn process_keyed(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        key_left: &[f32],
        key_right: &[f32],
        _transport: &Transport,
    ) {
        self.compress(left, right, key_left, key_right);
    }
}

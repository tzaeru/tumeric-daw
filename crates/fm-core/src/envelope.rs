//! ADSR envelope.
//!
//! Attack is a linear ramp to 1. Decay and release are exponential curves aimed slightly past
//! their target, so that they fall 60 dB in their set time and land exactly on the target then.
//! Every stage starts from the current level, so retriggering never jumps.
//!
//! The level and the rates are `f64`: a 30 s segment at 192 kHz, slowed down further by Key
//! Rate, moves the level by a millionth of itself per sample or less, which `f32` would round
//! off, stalling decays short of the sustain level and bending long attacks.

use crate::patch::EnvelopePatch;

/// Overshoot past the target, relative to the segment height. 0.001 is 60 dB.
pub(crate) const OVERSHOOT: f64 = 0.001;

/// Per-sample rates for one operator, shared by all voices.
#[derive(Clone, Copy, Debug)]
pub struct EnvelopeRates {
    attack_step: f64,
    decay_coefficient: f64,
    release_coefficient: f64,
}

impl EnvelopeRates {
    pub fn new(patch: &EnvelopePatch, sample_rate: f32) -> Self {
        Self {
            attack_step: linear_step(patch.attack, sample_rate),
            decay_coefficient: exponential_coefficient(patch.decay, sample_rate),
            release_coefficient: exponential_coefficient(patch.release, sample_rate),
        }
    }

    /// The same envelope running `speed` times faster.
    pub fn scaled(&self, speed: f32) -> Self {
        let speed = speed as f64;
        Self {
            attack_step: (self.attack_step * speed).min(1.0),
            decay_coefficient: self.decay_coefficient.powf(speed),
            release_coefficient: self.release_coefficient.powf(speed),
        }
    }
}

/// Per-sample step of a linear rise from 0 to 1 in `seconds` (1 for instant).
pub(crate) fn linear_step(seconds: f32, sample_rate: f32) -> f64 {
    (1.0 / (seconds as f64 * sample_rate as f64)).min(1.0)
}

/// Per-sample factor of an exponential segment that falls 60 dB in `seconds` (0 for instant).
pub(crate) fn exponential_coefficient(seconds: f32, sample_rate: f32) -> f64 {
    let samples = seconds as f64 * sample_rate as f64;
    if samples < 1.0 {
        return 0.0;
    }
    let log_ratio = ((1.0 + OVERSHOOT) / OVERSHOOT).ln();
    (-log_ratio / samples).exp()
}

/// One step of an exponential segment from `level` toward `floor`, or `None` once the step is
/// too small to change the level, which happens only within about 1e-9 of the floor.
pub(crate) fn approach(level: f64, floor: f64, coefficient: f64) -> Option<f64> {
    let next = floor + (level - floor) * coefficient;
    (next != level).then_some(next)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Idle,
    Attack,
    Decay,
    Sustain,
    Release,
}

#[derive(Clone, Copy, Debug)]
pub struct Envelope {
    stage: Stage,
    level: f64,
    release_floor: f64,
}

impl Envelope {
    pub const IDLE: Self = Self {
        stage: Stage::Idle,
        level: 0.0,
        release_floor: 0.0,
    };

    pub fn start(&mut self) {
        self.level = 0.0;
        self.stage = Stage::Attack;
    }

    pub fn retrigger(&mut self) {
        self.stage = Stage::Attack;
    }

    pub fn release(&mut self) {
        if self.stage != Stage::Idle {
            self.stage = Stage::Release;
            self.release_floor = -OVERSHOOT * self.level;
        }
    }

    pub fn is_idle(&self) -> bool {
        self.stage == Stage::Idle
    }

    pub fn level(&self) -> f32 {
        self.level as f32
    }

    pub fn next(&mut self, rates: &EnvelopeRates, sustain: f32) -> f32 {
        match self.stage {
            Stage::Idle => {}
            Stage::Attack => {
                self.level += rates.attack_step;
                if self.level >= 1.0 {
                    self.level = 1.0;
                    self.stage = Stage::Decay;
                }
            }
            Stage::Decay => {
                let sustain = sustain as f64;
                let floor = sustain - OVERSHOOT * (1.0 - sustain);
                match approach(self.level, floor, rates.decay_coefficient) {
                    Some(level) if level > sustain => self.level = level,
                    _ => {
                        self.level = sustain;
                        self.stage = Stage::Sustain;
                    }
                }
            }
            Stage::Sustain => self.level = sustain as f64,
            Stage::Release => {
                match approach(self.level, self.release_floor, rates.release_coefficient) {
                    Some(level) if level > 0.0 => self.level = level,
                    _ => {
                        self.level = 0.0;
                        self.stage = Stage::Idle;
                    }
                }
            }
        }
        self.level as f32
    }
}

//! The voice's pitch envelope: a linear rise to full amount, then an exponential fall that
//! lands back on zero in the decay time (like the operator envelopes' decay). It runs once per
//! note; legato notes do not restart it. Its level is `f64` for the same reason as theirs.

use crate::envelope::{OVERSHOOT, approach, exponential_coefficient, linear_step};
use crate::patch::PitchEnvelopePatch;

/// Per-sample rates, shared by all voices.
#[derive(Clone, Copy, Debug)]
pub struct PitchEnvelopeRates {
    attack_step: f64,
    decay_coefficient: f64,
}

impl PitchEnvelopeRates {
    pub fn new(patch: &PitchEnvelopePatch, sample_rate: f32) -> Self {
        Self {
            attack_step: linear_step(patch.attack, sample_rate),
            decay_coefficient: exponential_coefficient(patch.decay, sample_rate),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Attack,
    Decay,
    Done,
}

#[derive(Clone, Copy, Debug)]
pub struct PitchEnvelope {
    stage: Stage,
    level: f64,
}

impl PitchEnvelope {
    pub const DONE: Self = Self {
        stage: Stage::Done,
        level: 0.0,
    };

    pub fn start(&mut self) {
        *self = Self {
            stage: Stage::Attack,
            level: 0.0,
        };
    }

    /// 0..1 of the envelope's amount.
    pub fn next(&mut self, rates: &PitchEnvelopeRates) -> f32 {
        match self.stage {
            Stage::Attack => {
                self.level += rates.attack_step;
                if self.level >= 1.0 {
                    self.level = 1.0;
                    self.stage = Stage::Decay;
                }
            }
            Stage::Decay => match approach(self.level, -OVERSHOOT, rates.decay_coefficient) {
                Some(level) if level > 0.0 => self.level = level,
                _ => {
                    self.level = 0.0;
                    self.stage = Stage::Done;
                }
            },
            Stage::Done => {}
        }
        self.level as f32
    }
}

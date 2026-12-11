//! How a modulator's output drives the operator it feeds.
//!
//! A modulator produces `m = wave · envelope · level · velocity gain` for every sample. Its
//! depths turn that into offsets for the next operator in the chain, all targets at once.

use std::f32::consts::TAU;

use fx_core::smoothing::Smoother;

use crate::smoothing::ramp;

/// Depth per modulation target. Every target is applied at the same time.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ModDepths {
    /// Phase modulation index in radians: the target's lookup phase moves by `phase · m` radians.
    /// A full-level sine modulator at depth β gives the classic Bessel sidebands Jₙ(β).
    pub phase: f32,
    /// True FM: the target's phase increment is scaled by `1 + frequency · m`, so 1.0 swings the
    /// frequency between 0 and twice its own value. Above 1 it goes through zero.
    pub frequency: f32,
    /// The target's gain is scaled by `1 + amplitude · m`; 1.0 is 100 % AM.
    pub amplitude: f32,
    /// Added to the target's shape as `shape · m`, clamped to 0..1.
    pub shape: f32,
}

/// What one operator receives from its modulator for one sample.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ModInput {
    /// Offset added to the lookup phase, in cycles.
    pub phase_cycles: f32,
    /// Relative change of the phase increment.
    pub frequency: f32,
    /// Relative change of the output gain.
    pub amplitude: f32,
    /// Offset added to the shape control.
    pub shape: f32,
}

impl ModInput {
    pub const NONE: Self = Self {
        phase_cycles: 0.0,
        frequency: 0.0,
        amplitude: 0.0,
        shape: 0.0,
    };

    /// Every offset multiplied by `factor`, as if every depth were.
    pub fn scaled(self, factor: f32) -> Self {
        Self {
            phase_cycles: self.phase_cycles * factor,
            frequency: self.frequency * factor,
            amplitude: self.amplitude * factor,
            shape: self.shape * factor,
        }
    }
}

impl ModDepths {
    pub fn drive(&self, m: f32) -> ModInput {
        ModInput {
            phase_cycles: self.phase * m / TAU,
            frequency: self.frequency * m,
            amplitude: self.amplitude * m,
            shape: self.shape * m,
        }
    }
}

/// Depths that glide to each new setting.
pub struct DepthRamps {
    phase: Smoother,
    frequency: Smoother,
    amplitude: Smoother,
    shape: Smoother,
}

impl DepthRamps {
    pub fn new(depths: &ModDepths, sample_rate: f32) -> Self {
        Self {
            phase: ramp(depths.phase, sample_rate),
            frequency: ramp(depths.frequency, sample_rate),
            amplitude: ramp(depths.amplitude, sample_rate),
            shape: ramp(depths.shape, sample_rate),
        }
    }

    pub fn apply(&mut self, depths: &ModDepths, snap: bool) {
        self.phase.set(depths.phase, snap);
        self.frequency.set(depths.frequency, snap);
        self.amplitude.set(depths.amplitude, snap);
        self.shape.set(depths.shape, snap);
    }

    pub fn current(&self) -> ModDepths {
        ModDepths {
            phase: self.phase.value(),
            frequency: self.frequency.value(),
            amplitude: self.amplitude.value(),
            shape: self.shape.value(),
        }
    }

    pub fn advance(&mut self) {
        self.phase.next();
        self.frequency.next();
        self.amplitude.next();
        self.shape.next();
    }
}

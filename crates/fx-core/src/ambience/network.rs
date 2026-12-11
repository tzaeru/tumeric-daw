//! The tank: a 16-line feedback delay network (Jot and Chaigne, 1991) with warmth damping in
//! every loop.
//!
//! Each line's output passes an absorption shelf whose gains are set from the line's length:
//! at low frequencies every path loses 60 dB in `decay` seconds, above the shelf in the shorter
//! high decay, so the tail darkens as it fades without colouring the decay of the mids. The
//! lines are mixed by a 16×16 Hadamard matrix, which moves energy between them without adding or
//! losing any, and fed back.

use crate::delay_line::DelayLine;
use crate::effect::flush_denormal;
use crate::hadamard::{self, hadamard};
use crate::ramp::Ramp;
use crate::svf::{Svf, SvfCoefficients};

pub(super) const LINES: usize = 16;

/// Line lengths in ms at size scale 1: spread over about 1.6 octaves, none a simple ratio of
/// another.
pub(super) const LENGTHS_MS: [f32; LINES] = [
    31.3, 34.1, 37.9, 41.1, 44.9, 48.7, 52.1, 56.9, 60.7, 65.3, 69.7, 74.9, 79.3, 85.1, 91.3, 97.9,
];
/// Where the absorption shelf turns from the low to the high decay.
pub(super) const WARMTH_HZ: f32 = 2_000.0;
/// Output signs per line: rows 5 and 10 of the Hadamard matrix, so left and right hear
/// orthogonal mixes of the same tank.
const LEFT_ROW: usize = 5;
const RIGHT_ROW: usize = 10;
const OUTPUT_GAIN: f32 = 0.5;
/// 1/√16: makes the Hadamard matrix orthogonal.
const HADAMARD_SCALE: f32 = 0.25;

/// The tank's per-line controls at the end of one control period, in samples and plain gains.
#[derive(Clone, Copy, Debug)]
pub(super) struct Targets {
    /// Read positions, drift included.
    pub delays: [f32; LINES],
    /// Loop gain below the shelf.
    pub low_gains: [f32; LINES],
    /// Loop gain above the shelf.
    pub high_gains: [f32; LINES],
}

#[derive(Clone, Debug)]
pub(super) struct Network {
    lines: [DelayLine; LINES],
    absorption: [Svf; LINES],
    absorption_coefficients: SvfCoefficients,
    delays: [Ramp; LINES],
    low_gains: [Ramp; LINES],
    high_gains: [Ramp; LINES],
    left_signs: [f32; LINES],
    right_signs: [f32; LINES],
}

impl Network {
    /// Lines of up to `max_delay` samples. Allocates.
    pub fn new(max_delay: usize, sample_rate: f32) -> Self {
        Self {
            lines: std::array::from_fn(|_| DelayLine::new(max_delay)),
            absorption: [Svf::default(); LINES],
            absorption_coefficients: SvfCoefficients::butterworth(WARMTH_HZ, sample_rate),
            delays: [Ramp::default(); LINES],
            low_gains: [Ramp::default(); LINES],
            high_gains: [Ramp::default(); LINES],
            left_signs: std::array::from_fn(|i| hadamard::sign(LEFT_ROW, i)),
            right_signs: std::array::from_fn(|i| hadamard::sign(RIGHT_ROW, i)),
        }
    }

    pub fn clear(&mut self) {
        for line in &mut self.lines {
            line.clear();
        }
        for filter in &mut self.absorption {
            filter.reset();
        }
    }

    /// Starts ramping towards `targets` over `frames` frames, or jumps there when `snap`.
    pub fn retarget(&mut self, targets: &Targets, frames: usize, snap: bool) {
        for i in 0..LINES {
            self.delays[i].retarget(targets.delays[i], frames, snap);
            self.low_gains[i].retarget(targets.low_gains[i], frames, snap);
            self.high_gains[i].retarget(targets.high_gains[i], frames, snap);
        }
    }

    /// One sample: `input` holds what enters each line; returns the left and right outputs.
    #[inline]
    pub fn process(&mut self, input: &[f32; LINES]) -> [f32; 2] {
        let mut outputs = [0.0; LINES];
        let mut feedback = [0.0; LINES];
        for i in 0..LINES {
            let delay = self.delays[i].advance();
            let low = self.low_gains[i].advance();
            let high = self.high_gains[i].advance();
            outputs[i] = self.lines[i].read(delay);
            let below = self.absorption[i]
                .process(outputs[i], &self.absorption_coefficients)
                .low;
            feedback[i] = high * outputs[i] + (low - high) * below;
        }
        hadamard(&mut feedback, HADAMARD_SCALE);
        for (i, line) in self.lines.iter_mut().enumerate() {
            line.push(flush_denormal(feedback[i] + input[i]));
        }
        let tap = |signs: &[f32; LINES]| {
            OUTPUT_GAIN * outputs.iter().zip(signs).map(|(o, s)| o * s).sum::<f32>()
        };
        [tap(&self.left_signs), tap(&self.right_signs)]
    }
}

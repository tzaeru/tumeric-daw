//! The tank: an 8-line feedback delay network (Jot and Chaigne, 1991).
//!
//! Each line's output is attenuated by a gain set from its length so that every path loses
//! 60 dB in `decay` seconds, low-passed (the damping), mixed with an 8×8 Hadamard matrix and
//! fed back. The matrix is orthogonal, so it moves energy between lines without adding or
//! losing any: the gains alone set the decay. A slow, small wobble on every line's length
//! breaks up the regular echoes that make a long tail ring metallic.

use crate::delay_line::DelayLine;
use crate::effect::flush_denormal;
use crate::hadamard::hadamard;
use crate::one_pole::OnePole;
use crate::ramp::Ramp;

pub(super) const LINES: usize = 8;

/// Line lengths in ms at size scale 1: spread over about an octave, none a simple ratio of
/// another.
pub(super) const LENGTHS_MS: [f32; LINES] = [30.1, 33.7, 37.3, 41.9, 46.3, 52.6, 58.1, 65.3];
/// Depth of the length wobble, in ms either way.
pub(super) const WOBBLE_MS: f32 = 0.25;
const WOBBLE_HZ: [f32; LINES] = [0.21, 0.29, 0.37, 0.43, 0.53, 0.61, 0.71, 0.83];

/// Output signs per line: two orthogonal patterns, so left and right hear different mixes of
/// the same tank.
const LEFT_TAPS: [f32; LINES] = [1.0, 1.0, -1.0, 1.0, -1.0, -1.0, 1.0, -1.0];
const RIGHT_TAPS: [f32; LINES] = [1.0, -1.0, 1.0, 1.0, -1.0, 1.0, -1.0, -1.0];
const INPUT_GAIN: f32 = 0.5;
const OUTPUT_GAIN: f32 = 0.5;
/// 1/√8: makes the Hadamard matrix orthogonal.
const HADAMARD_SCALE: f32 = 0.353_553_4;

/// The tank's per-line controls for one control period, in samples and plain gains.
#[derive(Clone, Copy, Debug)]
pub(super) struct Targets {
    /// Read positions at the end of the period, wobble included.
    pub delays: [f32; LINES],
    pub gains: [f32; LINES],
    /// Corner of the damping low-pass in every line.
    pub damp_hz: f32,
    pub sample_rate: f32,
}

#[derive(Clone, Debug)]
pub(super) struct Network {
    lines: [DelayLine; LINES],
    damping: [OnePole; LINES],
    delays: [Ramp; LINES],
    gains: [Ramp; LINES],
    wobble_phase: [f32; LINES],
}

impl Network {
    pub fn new(max_delay: usize) -> Self {
        Self {
            lines: std::array::from_fn(|_| DelayLine::new(max_delay)),
            damping: [OnePole::default(); LINES],
            delays: [Ramp::default(); LINES],
            gains: [Ramp::default(); LINES],
            wobble_phase: Self::wobble_start(),
        }
    }

    fn wobble_start() -> [f32; LINES] {
        std::array::from_fn(|i| i as f32 / LINES as f32)
    }

    /// Back to the state of a new network, so a render after a reset repeats exactly.
    pub fn clear(&mut self) {
        for line in &mut self.lines {
            line.clear();
        }
        for filter in &mut self.damping {
            filter.reset();
        }
        self.wobble_phase = Self::wobble_start();
    }

    /// The wobble offset of each line, in ms, after advancing the wobble by `seconds`.
    pub fn advance_wobble(&mut self, seconds: f32) -> [f32; LINES] {
        std::array::from_fn(|i| {
            let phase = (self.wobble_phase[i] + WOBBLE_HZ[i] * seconds).fract();
            self.wobble_phase[i] = phase;
            WOBBLE_MS * (std::f32::consts::TAU * phase).sin()
        })
    }

    /// Starts ramping towards `targets` over `frames` frames, or jumps there when `snap`.
    pub fn retarget(&mut self, targets: &Targets, frames: usize, snap: bool) {
        for i in 0..LINES {
            self.delays[i].retarget(targets.delays[i], frames, snap);
            self.gains[i].retarget(targets.gains[i], frames, snap);
            self.damping[i].set_cutoff(targets.damp_hz, targets.sample_rate);
        }
    }

    pub fn process(&mut self, input: [f32; 2]) -> [f32; 2] {
        let mut outputs = [0.0; LINES];
        let mut feedback = [0.0; LINES];
        for i in 0..LINES {
            let delay = self.delays[i].advance();
            let gain = self.gains[i].advance();
            outputs[i] = self.lines[i].read(delay);
            feedback[i] = self.damping[i].lowpass(outputs[i] * gain);
        }
        hadamard(&mut feedback, HADAMARD_SCALE);
        for (i, line) in self.lines.iter_mut().enumerate() {
            line.push(flush_denormal(feedback[i] + input[i % 2] * INPUT_GAIN));
        }
        let tap = |signs: &[f32; LINES]| {
            OUTPUT_GAIN * outputs.iter().zip(signs).map(|(o, s)| o * s).sum::<f32>()
        };
        [tap(&LEFT_TAPS), tap(&RIGHT_TAPS)]
    }
}

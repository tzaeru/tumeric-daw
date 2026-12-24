//! The diode ladder: four capacitors in a chain of diodes, each stage loading the one before it,
//! which is why it is softer than a transistor ladder and squelches rather than whistles. The
//! first capacitor is half the size of the others. With the cutoff at 1 the stages are
//!
//! ```text
//! y1' = 2 (u - y1 + y2)      y3' = y2 - 2 y3 + y4
//! y2' =    y1 - 2 y2 + y3    y4' = y3 - 2 y4
//! ```
//!
//! so `y4 / u` is `2 / (p^4 - 4 p^2 + 2)` with `p = s + 2`. It turns the phase around at `√2`,
//! where feedback of 17 would make it oscillate. The feedback passes a high-pass, which keeps
//! the lows when the resonance is up.
//!
//! Solved with trapezoidal integrators and no delay in the feedback, so the cutoff can move
//! every sample; the input difference then goes through a `tanh`, the ladder's transistor pair.

use std::f32::consts::{FRAC_1_SQRT_2, PI, TAU};

/// Just short of oscillating by itself, as the original's full resonance is.
const MAX_FEEDBACK: f32 = 16.7;
/// The high-pass in the feedback.
const FEEDBACK_HIGH_PASS_HZ: f32 = 60.0;
/// How far the bend of the resonance knob is towards its low end: most of what is heard happens
/// near full feedback.
const KNOB_BEND: f32 = 1.0;
/// How much of the level the feedback takes is given back, so that a squelchy sound stays in the
/// song. The original gets quieter still.
const MAKEUP: f32 = 0.3;

/// The feedback a resonance of 0..1 gives.
fn feedback(resonance: f32) -> f32 {
    MAX_FEEDBACK * (1.0 - (-KNOB_BEND * resonance).exp()) / (1.0 - (-KNOB_BEND).exp())
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Coefficients {
    g: f32,
    feedback: f32,
    /// The feedback high-pass's `g`, and what of the signal passes it at once.
    high_pass_g: f32,
    high_pass: f32,
    makeup: f32,
}

impl Coefficients {
    /// For a cutoff (the resonance's frequency) at the `rate` the filter runs at.
    pub fn new(cutoff_hz: f32, resonance: f32, rate: f32) -> Self {
        let hz = cutoff_hz.clamp(5.0, 0.4 * rate);
        let high_pass_g = (PI * FEEDBACK_HIGH_PASS_HZ / rate).tan();
        let feedback = feedback(resonance.clamp(0.0, 1.0));
        Self {
            g: (PI * hz / rate).tan() * FRAC_1_SQRT_2,
            feedback,
            makeup: 1.0 + MAKEUP * feedback,
            high_pass_g,
            high_pass: 1.0 / (1.0 + high_pass_g),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct DiodeLadder {
    states: [f32; 4],
    high_pass_state: f32,
}

impl DiodeLadder {
    #[inline]
    pub fn process(&mut self, c: &Coefficients, input: f32) -> f32 {
        let [s1, s2, s3, s4] = self.states;
        let g = c.g;
        let stage = 1.0 + 2.0 * g;
        // Each stage in terms of the next, then of the ladder's input u: y = d + e u + f next.
        let m1 = 1.0 / stage;
        let (d1, e1, f1) = (s1 * m1, 2.0 * g * m1, 2.0 * g * m1);
        let m2 = 1.0 / (stage - g * f1);
        let (d2, e2, f2) = ((s2 + g * d1) * m2, g * e1 * m2, g * m2);
        let m3 = 1.0 / (stage - g * f2);
        let (d3, e3, f3) = ((s3 + g * d2) * m3, g * e2 * m3, g * m3);
        let m4 = 1.0 / (stage - g * f3);
        let (d4, e4) = ((s4 + g * d3) * m4, g * e3 * m4);

        let loop_gain = c.feedback * c.high_pass;
        let u = (input - loop_gain * (d4 - self.high_pass_state)) / (1.0 + loop_gain * e4);
        let u = u.tanh();

        let y4 = d4 + e4 * u;
        let y3 = d3 + e3 * u + f3 * y4;
        let y2 = d2 + e2 * u + f2 * y3;
        let y1 = d1 + e1 * u + f1 * y2;
        self.states = [2.0 * y1 - s1, 2.0 * y2 - s2, 2.0 * y3 - s3, 2.0 * y4 - s4];
        let v = (y4 - self.high_pass_state) * c.high_pass_g * c.high_pass;
        self.high_pass_state += 2.0 * v;
        y4 * c.makeup
    }
}

/// The filter's response in dB at `hz` for quiet signals: for drawing the curve.
pub fn response_db(cutoff_hz: f32, resonance: f32, hz: f32) -> f32 {
    let w = TAU * cutoff_hz * FRAC_1_SQRT_2;
    let s = Complex(0.0, TAU * hz / w);
    let p = Complex(2.0, s.1);
    let p2 = p.times(p);
    let p4 = p2.times(p2);
    let ladder = Complex(2.0, 0.0).over(Complex(p4.0 - 4.0 * p2.0 + 2.0, p4.1 - 4.0 * p2.1));
    let ratio = hz / FEEDBACK_HIGH_PASS_HZ;
    let high_pass = Complex(0.0, ratio).over(Complex(1.0, ratio));
    let around = ladder.times(high_pass);
    let k = feedback(resonance.clamp(0.0, 1.0));
    let closed = ladder.over(Complex(1.0 + k * around.0, k * around.1));
    let level = closed.0.hypot(closed.1) * (1.0 + MAKEUP * k);
    20.0 * level.max(1e-9).log10()
}

#[derive(Clone, Copy)]
struct Complex(f32, f32);

impl Complex {
    fn times(self, other: Self) -> Self {
        Self(
            self.0 * other.0 - self.1 * other.1,
            self.0 * other.1 + self.1 * other.0,
        )
    }

    fn over(self, other: Self) -> Self {
        let size = other.0 * other.0 + other.1 * other.1;
        let top = self.times(Self(other.0, -other.1));
        Self(top.0 / size, top.1 / size)
    }
}

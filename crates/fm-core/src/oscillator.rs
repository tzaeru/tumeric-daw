//! Phase accumulator and waveform lookup.
//!
//! The lookup phase is the accumulated phase plus an offset (phase modulation and feedback). The
//! band-limiting needs to know how fast the lookup phase moves, so that is measured from one
//! lookup to the next: it then accounts for FM, PM and feedback alike.

use crate::noise::PitchedNoise;
use crate::waveform::{self, Waveform};

/// Bounds for the measured phase advance. Below the minimum the corrections vanish anyway;
/// above half a cycle per sample the wave is aliasing regardless.
const MIN_STEP: f32 = 1e-9;
const MAX_STEP: f32 = 0.5;

#[derive(Clone, Copy, Debug)]
pub struct Oscillator {
    /// f64 so that sub-hertz fixed frequencies still advance evenly.
    phase: f64,
    last_lookup: Option<f64>,
    last_step: f32,
    noise: PitchedNoise,
}

impl Oscillator {
    pub fn new(seed: u32) -> Self {
        Self {
            phase: 0.0,
            last_lookup: None,
            last_step: MIN_STEP,
            noise: PitchedNoise::new(seed),
        }
    }

    /// `increment` is in cycles per sample, `phase_offset` in cycles.
    pub fn next(
        &mut self,
        waveform: Waveform,
        increment: f64,
        phase_offset: f64,
        shape: f32,
    ) -> f32 {
        let lookup = self.phase + phase_offset;
        let dt = step(self.last_lookup, lookup, increment);
        self.last_lookup = Some(lookup);
        self.last_step = dt;
        self.phase = wrap(self.phase + increment);
        match periodic(waveform, lookup, dt, shape) {
            Some(wave) => wave,
            None => self.noise.next(dt, shape),
        }
    }

    /// The lookup phase and phase step of the latest sample, if there was one.
    pub fn last(&self) -> Option<(f64, f32)> {
        self.last_lookup.map(|lookup| (lookup, self.last_step))
    }
}

/// The phase advance from `previous` to `lookup`, for band-limiting; `fallback` when there is
/// no previous lookup.
pub fn step(previous: Option<f64>, lookup: f64, fallback: f64) -> f32 {
    let travelled = match previous {
        Some(last) => wrap_signed(lookup - last),
        None => fallback,
    };
    (travelled.abs() as f32).clamp(MIN_STEP, MAX_STEP)
}

/// A periodic waveform at `lookup`; `None` for noise, which has no phase.
pub fn periodic(waveform: Waveform, lookup: f64, dt: f32, shape: f32) -> Option<f32> {
    let t = wrap(lookup) as f32;
    match waveform {
        Waveform::Sine => Some(waveform::sine(t, dt, shape)),
        Waveform::Triangle => Some(waveform::triangle(t, dt, shape)),
        Waveform::Saw => Some(waveform::saw(t, dt, shape)),
        Waveform::Square => Some(waveform::pulse(t, dt, shape)),
        Waveform::Noise => None,
    }
}

fn wrap(x: f64) -> f64 {
    x - x.floor()
}

/// Wraps a phase difference to -0.5..0.5.
fn wrap_signed(x: f64) -> f64 {
    x - x.round()
}

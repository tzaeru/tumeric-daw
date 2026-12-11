//! Decimation from the oversampled rate back to the host rate: a cascade of halving stages,
//! each a linear-phase halfband FIR (a Kaiser-windowed sinc, every other tap zero).
//!
//! Every stage keeps the audible band (`PASSBAND_HZ`, or 0.45 of the host rate if lower) flat
//! and removes what would fold into it when the rate halves. The early stages, far above the
//! host rate, get away with a handful of taps; the last one is the steep one.
//!
//! The chain is split at the filter rate. The oscillators' direct output enters at the top;
//! each voice brings its filter's input down to the filter rate with its own copy of the upper
//! stages, filters it there, and its output joins the chain in the middle. Both paths pass the
//! same stages, so they stay aligned.

use std::f64::consts::PI;

use crate::synth::MAX_OVERSAMPLING;

/// Flat up to here, at host rates that allow it.
pub const PASSBAND_HZ: f32 = 20_000.0;
/// Stop-band attenuation of every stage.
const ATTENUATION_DB: f64 = 100.0;
/// The filters run at the lowest power-of-two multiple of the host rate that reaches this:
/// high enough that a resonant 12 kHz cutoff stays within 0.5 dB of its analogue shape up to
/// 20 kHz (at 192 kHz the bilinear warping reaches 0.5 dB at 19 kHz) and the 6581's saturation
/// stays clean, low enough to be cheap.
pub const TARGET_FILTER_RATE: f32 = 352_800.0;

/// The factor the filters run at for an oscillator `factor` at `sample_rate`.
pub fn filter_factor(factor: usize, sample_rate: f32) -> usize {
    let mut filter = 1;
    while filter < factor && sample_rate * (filter as f32) < TARGET_FILTER_RATE {
        filter *= 2;
    }
    filter
}

pub struct Decimator {
    /// From the oscillators' rate to the filter rate.
    upper: Cascade,
    /// From the filter rate to the host rate.
    lower: Cascade,
    middle: Vec<f32>,
    latency: f32,
}

impl Decimator {
    /// Decimates by `factor` (a power of two) down to `sample_rate`.
    pub fn new(factor: usize, sample_rate: f32) -> Self {
        assert!(factor.is_power_of_two(), "factor {factor}");
        let passband = PASSBAND_HZ.min(0.45 * sample_rate) as f64;
        let host = sample_rate as f64;
        let filter_rate = host * filter_factor(factor, sample_rate) as f64;
        let upper = Cascade::new(host * factor as f64, filter_rate, passband);
        let lower = Cascade::new(filter_rate, host, passband);
        let latency = ((upper.delay_seconds + lower.delay_seconds) * host) as f32;
        Self {
            middle: vec![0.0; filter_rate as usize / sample_rate as usize],
            upper,
            lower,
            latency,
        }
    }

    /// The filters' oversampling factor.
    pub fn filter_factor(&self) -> usize {
        self.middle.len()
    }

    /// A fresh copy of the upper stages, for one voice's filter input.
    pub(crate) fn filter_input(&self) -> Cascade {
        let mut cascade = self.upper.clone();
        cascade.reset();
        cascade
    }

    /// One host sample from the oscillators' oversampled output and the filters' output at
    /// the filter rate.
    #[inline]
    pub fn process(&mut self, oversampled: &[f32], filtered: &[f32]) -> f32 {
        self.upper.process(oversampled, &mut self.middle);
        for (sample, filtered) in self.middle.iter_mut().zip(filtered) {
            *sample += filtered;
        }
        let mut out = [0.0];
        self.lower.process(&self.middle, &mut out);
        out[0]
    }

    /// Delay through the filters, in host samples.
    pub fn latency(&self) -> f32 {
        self.latency
    }

    pub fn reset(&mut self) {
        self.upper.reset();
        self.lower.reset();
    }
}

/// Halving stages from one rate down to another.
#[derive(Clone)]
pub(crate) struct Cascade {
    stages: Vec<Halfband>,
    scratch: [f32; MAX_OVERSAMPLING],
    delay_seconds: f64,
}

impl Cascade {
    fn new(input_rate: f64, output_rate: f64, passband: f64) -> Self {
        let mut stages = Vec::new();
        let mut rate = input_rate;
        let mut delay_seconds = 0.0;
        while rate > output_rate * 1.5 {
            rate /= 2.0;
            let stage = Halfband::new(passband, rate);
            // An output lines up with the newest of its inputs, `centre - 1` after the one
            // its centre tap weighs.
            delay_seconds += (stage.centre - 1) as f64 / (2.0 * rate);
            stages.push(stage);
        }
        Self {
            stages,
            scratch: [0.0; MAX_OVERSAMPLING],
            delay_seconds,
        }
    }

    /// Fills `output` from `input`, which holds `2^stages` times as many samples.
    #[inline]
    pub fn process(&mut self, input: &[f32], output: &mut [f32]) {
        if self.stages.is_empty() {
            output.copy_from_slice(input);
            return;
        }
        let scratch = &mut self.scratch;
        let mut len = input.len();
        scratch[..len].copy_from_slice(input);
        for stage in &mut self.stages {
            let half = len / 2;
            for i in 0..half {
                scratch[i] = stage.process(scratch[2 * i], scratch[2 * i + 1]);
            }
            len = half;
        }
        output.copy_from_slice(&scratch[..len]);
    }

    pub fn reset(&mut self) {
        for stage in &mut self.stages {
            stage.reset();
        }
    }
}

/// One 2:1 stage.
#[derive(Clone)]
struct Halfband {
    /// The non-zero taps beside the centre, `taps[j]` at offsets ±(2j + 1).
    taps: Vec<f32>,
    /// Index of the centre tap: the history spans `2 * centre + 1` samples.
    centre: usize,
    /// The newest `2 * centre + 1` inputs, written twice so a window is always contiguous.
    history: Vec<f32>,
    position: usize,
}

impl Halfband {
    /// A stage whose output runs at `output_rate`, flat to `passband` and down by
    /// `ATTENUATION_DB` from `output_rate - passband` (what would alias into the passband).
    fn new(passband: f64, output_rate: f64) -> Self {
        let input_rate = 2.0 * output_rate;
        let transition = 2.0 * PI * (output_rate - 2.0 * passband) / input_rate;
        // Kaiser's estimate of the length for this attenuation and transition width.
        let length = ((ATTENUATION_DB - 8.0) / (2.285 * transition)).ceil() as usize + 1;
        // Odd half-length, so the outermost taps are non-zero.
        let mut centre = length / 2;
        if centre.is_multiple_of(2) {
            centre += 1;
        }
        let beta = 0.1102 * (ATTENUATION_DB - 8.7);
        let window_norm = bessel_i0(beta);
        let taps = (0..centre.div_ceil(2))
            .map(|j| {
                let offset = (2 * j + 1) as f64;
                let sinc = (PI * offset / 2.0).sin() / (PI * offset);
                let ratio = offset / centre as f64;
                let window = bessel_i0(beta * (1.0 - ratio * ratio).max(0.0).sqrt()) / window_norm;
                (sinc * window) as f32
            })
            .collect();
        let span = 2 * centre + 1;
        Self {
            taps,
            centre,
            history: vec![0.0; 2 * span],
            position: 0,
        }
    }

    #[inline]
    fn push(&mut self, x: f32) {
        let span = 2 * self.centre + 1;
        self.history[self.position] = x;
        self.history[self.position + span] = x;
        self.position += 1;
        if self.position == span {
            self.position = 0;
        }
    }

    #[inline]
    fn process(&mut self, first: f32, second: f32) -> f32 {
        self.push(first);
        self.push(second);
        let span = 2 * self.centre + 1;
        // Oldest first: window[0] is `centre` samples before the centre tap.
        let window = &self.history[self.position..self.position + span];
        let (before, rest) = window.split_at(self.centre);
        let (centre, after) = rest.split_first().unwrap_or((&0.0, &[]));
        // The taps sit at odd offsets either side of the centre.
        let earlier = before.iter().rev().step_by(2);
        let later = after.iter().step_by(2);
        let pairs = self.taps.iter().zip(earlier.zip(later));
        pairs.fold(0.5 * centre, |sum, (tap, (a, b))| sum + tap * (a + b))
    }

    fn reset(&mut self) {
        self.history.fill(0.0);
        self.position = 0;
    }
}

/// The modified Bessel function of the first kind, order 0, by its power series.
fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let half = x / 2.0;
    for k in 1..50 {
        term *= (half / k as f64).powi(2);
        sum += term;
        if term < sum * 1e-17 {
            break;
        }
    }
    sum
}

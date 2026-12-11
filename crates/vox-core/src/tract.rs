//! The vocal tract: resonators in series, as in Klatt's cascade synthesizer, and beside them
//! the hiss of a narrowing in the mouth.
//!
//! Each formant is a two-pole low-pass with its peak at the formant and unity gain below it,
//! so a chain of them has the levels a real tube gives its resonances, with no mixing to tune.
//! Five formants follow the articulation and three more sit at fixed places above them. A tube
//! has resonances without end, and every one that is left out takes a little from all the
//! frequencies below it; a gentle rise stands for those (Klatt's higher-pole correction).
//! A pole and a zero add the nose: apart, they make the murmur of m and n; together they
//! cancel.

use std::f32::consts::PI;

use fx_core::svf::{Svf, SvfCoefficients};

use crate::phone::{FORMANTS, Hiss, Shape};

/// Resonances above the articulated ones, in a man's mouth: (Hz, bandwidth).
const UPPER: [(f32, f32); 3] = [(5300.0, 350.0), (6400.0, 450.0), (7500.0, 550.0)];
const STAGES: usize = FORMANTS + UPPER.len();
/// The nose's own resonance and its bandwidth; the zero sits at the pole when the velum is
/// shut and this much higher for a murmur.
const NASAL_POLE_HZ: f32 = 270.0;
const NASAL_BANDWIDTH: f32 = 100.0;
const NASAL_ZERO_RISE: f32 = 0.67;
/// The resonances above the modelled ones would lift a frequency `f` by about
/// `1 + (f / RISE_FROM_HZ)²` in a man's mouth (the first term of their product, for a uniform
/// tube with its ninth resonance at 8.5 kHz). The rise levels off towards `RISE_TO_HZ`, where
/// the plane-wave picture of the mouth ends anyway.
const RISE_FROM_HZ: f32 = 2830.0;
const RISE_TO_HZ: f32 = 9000.0;
/// Formants above this share of the sample rate are left out.
const HIGHEST: f32 = 0.45;

pub struct Tract {
    sample_rate: f32,
    stages: [Svf; STAGES],
    coefficients: [Option<SvfCoefficients>; STAGES],
    nose: Svf,
    nose_coefficients: SvfCoefficients,
    /// The zero as a mix of the nose filter's outputs: (high, band).
    nose_mix: (f32, f32),
    rise: [Shelf; 2],
}

/// A first-order high shelf: unity at the bottom, rising from its zero to its pole.
#[derive(Clone, Copy, Debug, Default)]
struct Shelf {
    b0: f32,
    b1: f32,
    a1: f32,
    last_in: f32,
    last_out: f32,
}

impl Shelf {
    fn set(&mut self, zero_hz: f32, pole_hz: f32, sample_rate: f32) {
        let warp = |hz: f32| 1.0 / (PI * hz / sample_rate).tan();
        let (zero, pole) = (warp(zero_hz), warp(pole_hz));
        self.b0 = (1.0 + zero) / (1.0 + pole);
        self.b1 = (1.0 - zero) / (1.0 + pole);
        self.a1 = (1.0 - pole) / (1.0 + pole);
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.b1 * self.last_in - self.a1 * self.last_out;
        self.last_in = x;
        self.last_out = y;
        y
    }

    fn reset(&mut self) {
        self.last_in = 0.0;
        self.last_out = 0.0;
    }
}

impl Tract {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            stages: [Svf::default(); STAGES],
            coefficients: [None; STAGES],
            nose: Svf::default(),
            nose_coefficients: SvfCoefficients::new(NASAL_POLE_HZ, 2.7, sample_rate),
            nose_mix: (1.0, NASAL_BANDWIDTH / NASAL_POLE_HZ),
            rise: [Shelf::default(); 2],
        }
    }

    pub fn reset(&mut self) {
        self.stages.iter_mut().for_each(Svf::reset);
        self.nose.reset();
        self.rise.iter_mut().for_each(Shelf::reset);
    }

    /// Takes a shape whose frequencies are already those of this mouth; `size` scales the
    /// fixed resonances to it.
    pub fn set_shape(&mut self, shape: &Shape, size: f32) {
        for index in 0..STAGES {
            let (hz, bandwidth) = match index.checked_sub(FORMANTS) {
                None => (shape.formants[index], shape.bandwidths[index]),
                Some(upper) => (UPPER[upper].0 * size, UPPER[upper].1 * size),
            };
            self.coefficients[index] = self.resonator(hz, bandwidth);
        }
        let pole = NASAL_POLE_HZ * size;
        let zero = pole * (1.0 + NASAL_ZERO_RISE * shape.nasal.clamp(0.0, 1.0));
        let bandwidth = NASAL_BANDWIDTH * size;
        if let Some(coefficients) = self.resonator(pole, bandwidth) {
            self.nose_coefficients = coefficients;
        }
        self.nose_mix = ((pole / zero).powi(2), pole * bandwidth / (zero * zero));
        let top = HIGHEST * self.sample_rate;
        let (from, to) = (RISE_FROM_HZ * size, (RISE_TO_HZ * size).min(top));
        for shelf in &mut self.rise {
            shelf.set(from.min(to), to, self.sample_rate);
        }
    }

    /// A resonator `bandwidth` wide at `hz`, or none above the usable range. The filter's
    /// frequency warping narrows high resonances; the Q is corrected for it.
    fn resonator(&self, hz: f32, bandwidth: f32) -> Option<SvfCoefficients> {
        if hz > HIGHEST * self.sample_rate {
            return None;
        }
        let hz = hz.max(60.0);
        let warp = (PI * hz / self.sample_rate).cos().powi(2);
        Some(SvfCoefficients::new(
            hz,
            hz / bandwidth.max(20.0) * warp,
            self.sample_rate,
        ))
    }

    #[inline]
    pub fn process(&mut self, source: f32) -> f32 {
        let nose = self.nose.process(source, &self.nose_coefficients);
        let mut signal = nose.low + self.nose_mix.0 * nose.high + self.nose_mix.1 * nose.band;
        for (stage, coefficients) in self.stages.iter_mut().zip(&self.coefficients) {
            if let Some(coefficients) = coefficients {
                signal = stage.process(signal, coefficients).low;
            }
        }
        self.rise
            .iter_mut()
            .fold(signal, |signal, shelf| shelf.process(signal))
    }
}

/// Noise shaped by a narrowing: a resonant peak beside a share of the plain noise.
pub struct Narrowing {
    sample_rate: f32,
    filter: Svf,
    coefficients: SvfCoefficients,
    flat: f32,
}

impl Narrowing {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            filter: Svf::default(),
            coefficients: SvfCoefficients::new(Hiss::NONE.peak_hz, 1.0, sample_rate),
            flat: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.filter.reset();
    }

    pub fn set(&mut self, peak_hz: f32, q: f32, flat: f32) {
        let peak_hz = peak_hz.clamp(200.0, HIGHEST * self.sample_rate);
        self.coefficients = SvfCoefficients::new(peak_hz, q.clamp(0.3, 12.0), self.sample_rate);
        self.flat = flat.clamp(0.0, 1.0);
    }

    #[inline]
    pub fn process(&mut self, noise: f32) -> f32 {
        let peak = self.coefficients.k * self.filter.process(noise, &self.coefficients).band;
        peak + self.flat * (noise - peak)
    }
}

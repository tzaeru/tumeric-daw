//! One voice of the reverb: a tank with its own conversion filters and clock. Two voices let a
//! mode or rate change start afresh on one while the other rings out at its own rate.

use super::clock::Clock;
use super::modes::VintageMode;
use super::tank::{Reach, Tank};
use super::word::{TANK_GAIN, Word};
use super::{SILENT, SLIDE_OCTAVES};
use crate::smoothing::Smoother;
use crate::svf::{FilterMode, MultiCoefficients, MultiFilter, Slope};

/// The conversion filters' corner as a fraction of the internal rate: 12 kHz at 32 kHz. Their
/// 24 dB/octave slope is the era's cheap conversion; a little of what lies above the internal
/// Nyquist still folds back.
const CONVERSION_RATIO: f32 = 0.375;
/// A rate slide re-reads everything in the tank at the new rate, bending it by the slide's
/// share of each line per glide time: over 300 ms a semitone slide bends by under 1%.
const RATE_GLIDE_MS: f32 = 300.0;

/// The anti-alias and reconstruction low-pass for an internal `rate`.
fn conversion_filter(rate: f32, sample_rate: f32) -> MultiCoefficients {
    MultiCoefficients::new(
        FilterMode::LowPass,
        Slope::Db24,
        CONVERSION_RATIO * rate,
        0.0,
        sample_rate,
    )
}

pub(super) struct Voice {
    antialias: MultiFilter,
    clock: Clock,
    tank: Tank,
    reconstruction: [MultiFilter; 2],
    conversion: MultiCoefficients,
    /// The internal rate, gliding in octaves.
    rate_octaves: Smoother,
    /// The rate it started at, in octaves: it slides only within [`SLIDE_OCTAVES`] of this.
    start_octaves: f32,
    sample_rate: f32,
}

impl Voice {
    /// Allocates the tank's lines for rates up to `max_rate`.
    pub fn new(max_rate: f32, reach: &Reach, sample_rate: f32) -> Self {
        let rate = max_rate.min(sample_rate);
        Self {
            antialias: MultiFilter::default(),
            clock: Clock::default(),
            tank: Tank::new(max_rate, reach),
            reconstruction: [MultiFilter::default(); 2],
            conversion: conversion_filter(rate, sample_rate),
            rate_octaves: Smoother::new(rate.log2(), sample_rate)
                .with_time(RATE_GLIDE_MS, sample_rate),
            start_octaves: rate.log2(),
            sample_rate,
        }
    }

    pub fn mode(&self) -> VintageMode {
        self.tank.mode()
    }

    /// Whether `rate` is near enough the rate it started at to slide there.
    pub fn slides_to(&self, rate: f32) -> bool {
        (rate.log2() - self.start_octaves).abs() <= SLIDE_OCTAVES
    }

    /// Silences the voice and starts it on `mode` at `rate`. Costs only what was pushed since the
    /// last clear.
    pub fn restart(&mut self, mode: VintageMode, rate: f32) {
        self.clear();
        self.tank.restart(mode);
        self.rate_octaves.snap(rate.log2());
        self.start_octaves = rate.log2();
        self.conversion = conversion_filter(rate, self.sample_rate);
    }

    pub fn clear(&mut self) {
        self.tank.clear();
        self.clock.reset();
        self.antialias.reset();
        self.reconstruction = [MultiFilter::default(); 2];
    }

    /// Glides to a nearby `rate`.
    pub fn slide_to(&mut self, rate: f32) {
        self.rate_octaves.set_target(rate.log2());
    }

    /// One host sample through the voice.
    #[inline]
    pub fn advance(&mut self, input: f32, time_s: f32, word: &Word) -> [f32; 2] {
        let moving = self.rate_octaves.is_moving();
        // exp2(log2(x)) can round a hair above x: never let the tank run faster than the host.
        let rate = self.rate_octaves.next().exp2().min(self.sample_rate);
        if moving {
            self.conversion = conversion_filter(rate, self.sample_rate);
        }
        let mut limited = self.antialias.process(input, &self.conversion);
        if input == 0.0 && limited.abs() < SILENT {
            self.antialias.reset();
            limited = 0.0;
        }
        let tank = &mut self.tank;
        let ratio = (rate / self.sample_rate) as f64;
        let out = self.clock.advance(limited, ratio, |x| {
            tank.tune(time_s, rate);
            tank.step(word.apply(TANK_GAIN * x), word)
        });
        std::array::from_fn(|channel| {
            let level = out[channel] / TANK_GAIN;
            self.reconstruction[channel].process(level, &self.conversion)
        })
    }

    /// Whether the voice has fallen silent: nothing left but what the reconstruction filters
    /// still ring with, below `floor`.
    pub fn silent_below(&self, last_output: [f32; 2], floor: f32) -> bool {
        self.clock.is_silent() && last_output.iter().all(|s| s.abs() < floor)
    }

    /// Sets the reconstruction filters, ringing out on silence, to exact silence.
    pub fn settle(&mut self) {
        self.reconstruction = [MultiFilter::default(); 2];
    }
}

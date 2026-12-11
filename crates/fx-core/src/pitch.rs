//! Tumeric Pitch: a granular pitch shifter with an optional delay before it and feedback of the
//! shifted signal, for thickening, harmonies a fixed interval away, and echoes that climb or
//! fall in pitch.
//!
//! Signal flow per channel: input + feedback × shifted → anti-alias low-pass (shifting up only)
//! → one delay line → grains ([`grains`]) → shifted. The delay is where the grains read from:
//! it is the shortest delay a grain reads, so it needs no line of its own, and a new delay time
//! takes over grain by grain, crossfading instead of clicking.
//!
//! The line cannot be read closer than [`MIN_DELAY`] samples to its write position, so the dry
//! signal is delayed by as much and the effect reports it as latency: at no shift and no delay
//! the shifted signal lines up with the dry one and any mix of the two is flat. Beyond that,
//! the shifted signal lags by the delay plus up to a grain's worth of shift
//! (`|ratio - 1| × grain`) and the match search.

mod grains;

use std::ops::RangeInclusive;

use grains::{GrainSettings, Grains};

use crate::delay_line::{DelayLine, MIN_DELAY};
use crate::effect::{StereoEffect, Transport, clamp, finite, flush_denormal};
use crate::gain::{MIX, dry_wet, repeats_to_fade};
use crate::smoothing::{Engagement, Smoother};
use crate::svf::{FilterMode, MultiCoefficients, MultiFilter, Slope};
use crate::tempo::{MAX_DELAY_SECONDS, NoteDivision, delay_samples, ms_to_samples};

pub const SEMITONES: RangeInclusive<f32> = -24.0..=24.0;
pub const CENTS: RangeInclusive<f32> = -100.0..=100.0;
pub const GRAIN_MS: RangeInclusive<f32> = 10.0..=200.0;
pub const SPRAY: RangeInclusive<f32> = 0.0..=1.0;
pub const DELAY_MS: RangeInclusive<f32> = 0.0..=2000.0;
pub const FEEDBACK: RangeInclusive<f32> = 0.0..=0.95;
/// How late the output is, dry signal included: the shortest delay the grains can read.
pub const LATENCY: usize = MIN_DELAY as usize;
/// Corner of the anti-alias low-pass as a fraction of the sample rate, divided by the ratio:
/// what would land above Nyquist after shifting up is filtered out first.
const ANTI_ALIAS: f32 = 0.4;
/// How long the anti-alias filter takes to fade in or out when the shift crosses zero.
const ENGAGE_MS: f32 = 10.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PitchSettings {
    /// Shift in semitones, fractions allowed.
    pub semitones: f32,
    /// Fine shift on top, in cents.
    pub cents: f32,
    /// Grain length in ms: longer is smoother, shorter is tighter.
    pub grain_ms: f32,
    /// 0..1: random grain timing, from clean to grainy.
    pub spray: f32,
    /// Delay in steps of a note value instead of ms.
    pub sync: bool,
    /// Delay in steps, when synced.
    pub steps: u32,
    /// The note value of one step: a sixteenth unless set finer or to triplets.
    pub step: NoteDivision,
    /// Delay in ms, when not synced.
    pub ms: f32,
    /// Shifted output fed back into the shifter's input.
    pub feedback: f32,
    pub mix: f32,
}

impl Default for PitchSettings {
    fn default() -> Self {
        Self {
            semitones: 0.0,
            cents: 0.0,
            grain_ms: 60.0,
            spray: 0.0,
            sync: false,
            steps: 2,
            step: NoteDivision::Sixteenth,
            ms: 0.0,
            feedback: 0.0,
            mix: 0.5,
        }
    }
}

pub struct Pitch {
    sample_rate: f32,
    settings: PitchSettings,
    lines: [DelayLine; 2],
    /// The dry signal, [`LATENCY`] samples late.
    dry: [DelayLine; 2],
    grains: Grains,
    /// The delay before the shifter in samples, as of the last block.
    delay: f32,
    /// Semitones including the cents; glides, and sets `ratio`.
    shift: Smoother,
    ratio: f32,
    anti_alias: [MultiFilter; 2],
    anti_alias_coefficients: MultiCoefficients,
    anti_alias_engaged: Engagement,
    feedback: Smoother,
    mix: Smoother,
    primed: bool,
}

impl Pitch {
    fn delay_samples(&self, bpm: f32) -> f32 {
        let settings = &self.settings;
        let steps = settings.sync.then_some(settings.steps);
        let ms = clamp(settings.ms, &DELAY_MS);
        delay_samples(steps, settings.step, ms, bpm, self.sample_rate)
    }

    /// How the grains run at the current settings.
    fn grain_settings(&self, ratio: f32) -> GrainSettings {
        GrainSettings {
            ratio,
            length: ms_to_samples(clamp(self.settings.grain_ms, &GRAIN_MS), self.sample_rate),
            delay: LATENCY as f32 + self.delay,
            spray: clamp(self.settings.spray, &SPRAY),
        }
    }

    fn update_ratio(&mut self) {
        self.ratio = (self.shift.value() / 12.0).exp2();
        self.anti_alias_coefficients = anti_alias(self.ratio, self.sample_rate);
    }
}

/// A Butterworth 24 dB/oct low-pass below where shifting up by `ratio` would fold back.
fn anti_alias(ratio: f32, sample_rate: f32) -> MultiCoefficients {
    let cutoff = ANTI_ALIAS * sample_rate / ratio.max(1.0);
    MultiCoefficients::new(FilterMode::LowPass, Slope::Db24, cutoff, 0.0, sample_rate)
}

impl StereoEffect for Pitch {
    type Settings = PitchSettings;

    fn new(sample_rate: f32) -> Self {
        let defaults = PitchSettings::default();
        let smoother = |value| Smoother::new(value, sample_rate);
        let longest = max_delay_samples(sample_rate);
        Self {
            sample_rate,
            settings: defaults,
            lines: [DelayLine::new(longest), DelayLine::new(longest)],
            dry: [DelayLine::new(LATENCY), DelayLine::new(LATENCY)],
            grains: Grains::new(sample_rate),
            delay: 0.0,
            shift: smoother(0.0),
            ratio: 1.0,
            anti_alias: Default::default(),
            anti_alias_coefficients: anti_alias(1.0, sample_rate),
            anti_alias_engaged: Engagement::new(ENGAGE_MS, sample_rate),
            feedback: smoother(defaults.feedback),
            mix: smoother(defaults.mix),
            primed: false,
        }
    }

    fn reset(&mut self) {
        for line in self.lines.iter_mut().chain(&mut self.dry) {
            line.clear();
        }
        self.grains.reset();
        for filter in &mut self.anti_alias {
            filter.reset();
        }
        self.primed = false;
    }

    fn set(&mut self, settings: &PitchSettings) {
        let snap = !self.primed;
        self.primed = true;
        self.settings = *settings;
        let shift = clamp(settings.semitones, &SEMITONES) + clamp(settings.cents, &CENTS) / 100.0;
        self.shift.set(shift, snap);
        self.anti_alias_engaged.set(shift > 0.0, snap);
        self.feedback.set(clamp(settings.feedback, &FEEDBACK), snap);
        self.mix.set(clamp(settings.mix, &MIX), snap);
        if snap {
            self.update_ratio();
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], transport: &Transport) {
        self.delay = self.delay_samples(transport.bpm);
        let mut grains = self.grain_settings(self.ratio);
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let gliding = self.shift.is_moving();
            self.shift.next();
            if gliding {
                self.update_ratio();
            }
            let feedback = self.feedback.next();
            let mix = self.mix.next();
            let anti_alias = self.anti_alias_engaged.next();
            grains.ratio = self.ratio;
            let shifted = self.grains.next(&self.lines, &grains);

            for (channel, sample) in [l, r].into_iter().enumerate() {
                let input = finite(*sample);
                let into = input + feedback * shifted[channel];
                let filtered =
                    self.anti_alias[channel].process(into, &self.anti_alias_coefficients);
                let into = dry_wet(into, filtered, anti_alias);
                self.lines[channel].push(flush_denormal(into));
                let dry = &mut self.dry[channel];
                let late = dry.at(LATENCY);
                dry.push(input);
                *sample = dry_wet(late, shifted[channel], mix);
            }
        }
    }

    fn tail_samples(&self) -> u32 {
        let ratio = (self.shift.value().abs().max(self.shift.target().abs()) / 12.0).exp2();
        let grains = self.grain_settings(ratio);
        let pass = grains.reach(self.sample_rate) + grains.length;
        let passes = repeats_to_fade(self.feedback.value().max(self.feedback.target()));
        (pass * passes).min(u32::MAX as f32) as u32
    }

    fn latency_samples(&self) -> u32 {
        LATENCY as u32
    }
}

/// Room for the longest delay plus the farthest a grain reads past it.
fn max_delay_samples(sample_rate: f32) -> usize {
    let widest = (SEMITONES.end() + CENTS.end() / 100.0) / 12.0;
    let grains = GrainSettings {
        ratio: widest.exp2(),
        length: ms_to_samples(*GRAIN_MS.end(), sample_rate),
        delay: LATENCY as f32 + MAX_DELAY_SECONDS * sample_rate,
        spray: 1.0,
    };
    grains.reach(sample_rate).ceil() as usize + Grains::margin(sample_rate)
}

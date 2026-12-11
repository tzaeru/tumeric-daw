//! Tumeric Tape: a worn tape machine, to make a part sound like a memory.
//!
//! Signal flow per channel: saturation → the tape, a delay line read at a delay the transport's
//! wow and flutter move → + hiss → high roll-off and head bump → output gain → mix with the dry
//! signal.
//!
//! - **Wow and flutter** move the read position of the tape, and the pitch bends with how fast it
//!   moves. Both are random walks ([`RandomWalk`]) smoothed into gentle swells, not sines, so the
//!   drift never settles into a regular warble: wow wanders around 0.3–2 Hz, flutter around
//!   6–15 Hz. Both channels share them, as they would share one transport.
//! - **Saturation** is the Drive's soft curve (tanh with antiderivative anti-aliasing) at four
//!   times the sample rate, with a make-up gain that keeps the usual range of levels close to
//!   where it was: loud peaks round off and come down a little, quieter parts come up a little.
//! - **Tone** is a 12 dB/octave roll-off, off at the top of its range; the head bump is a fixed
//!   gentle lift in the low end.
//! - **Hiss** is high-passed white noise, different in each channel, and passes the roll-off. It
//!   runs with the tape: it fades in while the input sounds, and out once the input has been
//!   silent a while, so a song's tail ends instead of hissing on.
//!
//! The saturation's filters and the tape's centre delay together make the effect [`latency`]
//! samples late, which it reports; the dry signal is delayed by as much, so Mix 0 is the input
//! exactly, and any mix lines up.

use std::ops::RangeInclusive;

use crate::cut::Cut;
use crate::delay_line::{DelayLine, MIN_DELAY};
use crate::drive::oversampling::{DELAY as SATURATION_DELAY, Oversampler, Pad};
use crate::drive::{Curve, Shaper};
use crate::effect::{StereoEffect, Transport, clamp, finite, flush_denormal};
use crate::gain::{MIX, db_to_gain, dry_wet};
use crate::one_pole::OnePole;
use crate::random_walk::RandomWalk;
use crate::rng::Rng;
use crate::smoothing::Smoother;
use crate::svf::{Svf, SvfCoefficients};
use crate::tempo::ms_to_samples;

pub const WOW: RangeInclusive<f32> = 0.0..=1.0;
pub const FLUTTER: RangeInclusive<f32> = 0.0..=1.0;
pub const SATURATION: RangeInclusive<f32> = 0.0..=1.0;
/// The roll-off's corner; off at the top.
pub const TONE_HZ: RangeInclusive<f32> = 1_500.0..=20_000.0;
pub const HISS: RangeInclusive<f32> = 0.0..=1.0;
pub const OUT_DB: RangeInclusive<f32> = -24.0..=12.0;

/// How far wow at 100% moves the tape, either way at most. Calibrated so the pitch deviates
/// about [`WOW_CENTS`] RMS.
pub const WOW_MS: f32 = 6.8;
pub const WOW_CENTS: f32 = 12.0;
/// Wow's wander: a new level every 0.3–1.2 s, smoothed four times at 1.5 Hz.
const WOW_HOLD_S: f32 = 0.3;
const WOW_HOLD_SPREAD_S: f32 = 0.9;
const WOW_SMOOTHING_HZ: f32 = 1.5;
/// As for wow, for flutter at 100%.
pub const FLUTTER_MS: f32 = 0.36;
pub const FLUTTER_CENTS: f32 = 6.0;
/// Flutter's wander: a new level every 40–100 ms, smoothed four times at 12 Hz.
const FLUTTER_HOLD_S: f32 = 0.04;
const FLUTTER_HOLD_SPREAD_S: f32 = 0.06;
const FLUTTER_SMOOTHING_HZ: f32 = 12.0;
/// Wow and flutter depths glide this slowly: the tape moves with them, and a quick move would
/// bend the pitch.
const DEPTH_GLIDE_MS: f32 = 500.0;

/// Drive into the curve at 100% saturation: a full-scale sine's peaks go this far into it.
const SATURATION_DB: f32 = 7.5;
/// The curve blends in over the first quarter of the knob, so 0 is clean.
const SATURATION_BLEND: f32 = 0.25;

/// Make-up gain for `drive_db` of drive: the mean of what the curve takes from a sine at
/// −18 dBFS and at 0 dBFS (fitted within 0.02 dB), so that range keeps its level within ±1.4 dB
/// at the default saturation and ±3 dB at 100%, quieter material rising and louder falling.
fn makeup_db(drive_db: f32) -> f32 {
    0.900 + drive_db * (0.186 + 0.0141 * drive_db)
}

const BUMP_HZ: f32 = 90.0;
const BUMP_DB: f32 = 2.5;
const BUMP_Q: f32 = 1.0;

/// Hiss at 100%, in dB RMS with Tone open; the level follows the square of the knob.
pub const HISS_DB: f32 = -40.0;
const HISS_HIGHPASS_HZ: f32 = 1_000.0;
/// Input below this (−80 dBFS) counts as silence for the hiss.
const HISS_GATE_THRESHOLD: f32 = 1e-4;
/// How long the hiss runs on after the input falls silent, before it fades out.
const HISS_HOLD_S: f32 = 2.0;
const HISS_FADE_IN_S: f32 = 0.05;
const HISS_FADE_OUT_S: f32 = 1.0;
const HISS_SEEDS: [u32; 2] = [0x7A9E_0001, 0x7A9E_0002];
const WOW_SEED: u32 = 0x0057_0717;
const FLUTTER_SEED: u32 = 0x0F17_7E12;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TapeSettings {
    /// 0..1, slow irregular pitch drift.
    pub wow: f32,
    /// 0..1, a faster, smaller wobble.
    pub flutter: f32,
    /// 0..1, from clean to rounded off.
    pub saturation: f32,
    /// Corner of the high roll-off; off at the top of [`TONE_HZ`].
    pub tone_hz: f32,
    /// 0..1; 0 is off.
    pub hiss: f32,
    /// Gain on the tape's output; the dry signal keeps its level.
    pub out_db: f32,
    pub mix: f32,
}

impl Default for TapeSettings {
    fn default() -> Self {
        Self {
            wow: 0.3,
            flutter: 0.2,
            saturation: 0.3,
            tone_hz: 7_000.0,
            hiss: 0.0,
            out_db: 0.0,
            mix: 1.0,
        }
    }
}

/// The effect's latency at `sample_rate`: the saturation's delay plus the tape's centre delay,
/// which leaves room for wow and flutter at their widest either way above the delay line's
/// shortest read.
pub fn latency(sample_rate: f32) -> usize {
    let swing = ms_to_samples(WOW_MS + FLUTTER_MS, sample_rate);
    (SATURATION_DELAY + swing + MIN_DELAY).ceil() as usize
}

/// One channel's saturation at four times the rate.
#[derive(Clone, Copy)]
struct Saturator {
    oversampler: Oversampler,
    shaper: Shaper,
    previous: f32,
    /// Makes the saturation [`SATURATION_DELAY`] whole samples late, so the tape reads whole
    /// samples while wow and flutter rest. The tape reads that much sooner, so the wet signal
    /// lines up with the dry one.
    pad: Pad,
}

impl Saturator {
    fn new() -> Self {
        Self {
            oversampler: Oversampler::new(),
            shaper: Shaper::default(),
            previous: 0.0,
            pad: Pad::default(),
        }
    }

    /// `tanh(gain·x) / gain` blended in by `blend`.
    #[inline]
    fn process(&mut self, input: f32, gain: f32, blend: f32) -> f32 {
        self.oversampler.process(input, |y| {
            let shaped = self.shaper.process(Curve::Soft, gain * y) / gain;
            // The shaper averages over one step, which delays by half a sample; so does this.
            let clean = 0.5 * (y + self.previous);
            self.previous = y;
            self.pad.process(clean + (shaped - clean) * blend)
        })
    }
}

#[derive(Clone, Copy, Default)]
struct ToneFilters {
    rolloff: Svf,
    bump: Svf,
}

pub struct Tape {
    sample_rate: f32,
    latency: usize,
    tape: [DelayLine; 2],
    /// The dry signal, [`latency`] samples late.
    dry: [DelayLine; 2],
    saturators: [Saturator; 2],
    /// A saturator at rest, to reset to: its half-band designs are too costly to redo on the
    /// audio thread.
    silent: Saturator,
    tone: [ToneFilters; 2],
    rolloff_coefficients: SvfCoefficients,
    bump_coefficients: SvfCoefficients,
    bump_gain: f32,
    rolloff: Cut,
    hiss_rng: [Rng; 2],
    hiss_highpass: [OnePole; 2],
    hiss_gate: HissGate,
    wow_drift: Drift,
    flutter_drift: Drift,
    wow: Smoother,
    flutter: Smoother,
    saturation: Smoother,
    /// Gain into the curve for the current saturation.
    saturation_gain: f32,
    /// How much of the curve is heard, and the make-up after it.
    saturation_blend: f32,
    saturation_makeup: f32,
    /// log2 of the corner, so sweeps glide evenly in pitch.
    tone_octaves: Smoother,
    /// Noise amplitude.
    hiss: Smoother,
    hiss_on: bool,
    /// Linear gain.
    out: Smoother,
    mix: Smoother,
    primed: bool,
}

impl Tape {
    fn update_rolloff(&mut self) {
        let hz = self.tone_octaves.value().exp2();
        self.rolloff_coefficients = SvfCoefficients::butterworth(hz, self.sample_rate);
    }

    fn update_saturation_gain(&mut self) {
        let saturation = self.saturation.value();
        let drive_db = SATURATION_DB * saturation;
        self.saturation_gain = db_to_gain(drive_db);
        self.saturation_blend = (saturation / SATURATION_BLEND).min(1.0);
        self.saturation_makeup = db_to_gain(self.saturation_blend * makeup_db(drive_db));
    }
}

/// A [`RandomWalk`] smoothed by two more one-pole low-passes, four in all, so the tape's speed
/// (the walk's slope, which the pitch follows) swells and fades instead of lurching at each new
/// level.
#[derive(Clone, Copy)]
struct Drift {
    walk: RandomWalk,
    smoothing: [OnePole; 2],
}

impl Drift {
    fn reset(&mut self) {
        self.walk.reset();
        for filter in &mut self.smoothing {
            filter.reset();
        }
    }

    #[inline]
    fn next(&mut self) -> f32 {
        let once = self.smoothing[0].lowpass(self.walk.next());
        self.smoothing[1].lowpass(once)
    }
}

/// How much of the hiss sounds: all of it while the input plays, fading to none once the input
/// has been silent for [`HISS_HOLD_S`].
#[derive(Clone, Copy)]
struct HissGate {
    open: f32,
    /// Samples since the input last sounded.
    quiet: u32,
    hold: u32,
    rise: f32,
    fall: f32,
}

impl HissGate {
    fn new(sample_rate: f32) -> Self {
        let hold = (HISS_HOLD_S * sample_rate) as u32;
        Self {
            open: 0.0,
            quiet: hold,
            hold,
            rise: 1.0 / (HISS_FADE_IN_S * sample_rate),
            fall: 1.0 / (HISS_FADE_OUT_S * sample_rate),
        }
    }

    fn reset(&mut self) {
        self.open = 0.0;
        self.quiet = self.hold;
    }

    #[inline]
    fn next(&mut self, input_level: f32) -> f32 {
        self.quiet = if input_level > HISS_GATE_THRESHOLD {
            0
        } else {
            self.quiet.saturating_add(1)
        };
        self.open = if self.quiet < self.hold {
            (self.open + self.rise).min(1.0)
        } else {
            (self.open - self.fall).max(0.0)
        };
        self.open
    }
}

fn drift(seed: u32, hold_s: f32, spread_s: f32, smoothing_hz: f32, rate: f32) -> Drift {
    Drift {
        walk: RandomWalk::new(seed, hold_s, spread_s, smoothing_hz, rate),
        smoothing: [OnePole::new(smoothing_hz, rate); 2],
    }
}

impl StereoEffect for Tape {
    type Settings = TapeSettings;

    fn new(sample_rate: f32) -> Self {
        let defaults = TapeSettings::default();
        let smoother = |value| Smoother::new(value, sample_rate);
        let latency = latency(sample_rate);
        let longest = 2 * latency + 4;
        let silent = Saturator::new();
        let mut tape = Self {
            sample_rate,
            latency,
            tape: [DelayLine::new(longest), DelayLine::new(longest)],
            dry: [DelayLine::new(latency), DelayLine::new(latency)],
            saturators: [silent; 2],
            silent,
            tone: Default::default(),
            rolloff_coefficients: SvfCoefficients::butterworth(1_000.0, sample_rate),
            bump_coefficients: SvfCoefficients::new(BUMP_HZ, BUMP_Q, sample_rate),
            bump_gain: db_to_gain(BUMP_DB),
            rolloff: Cut::highcut(TONE_HZ, sample_rate),
            hiss_rng: HISS_SEEDS.map(Rng::new),
            hiss_highpass: [OnePole::new(HISS_HIGHPASS_HZ, sample_rate); 2],
            hiss_gate: HissGate::new(sample_rate),
            wow_drift: drift(
                WOW_SEED,
                WOW_HOLD_S,
                WOW_HOLD_SPREAD_S,
                WOW_SMOOTHING_HZ,
                sample_rate,
            ),
            flutter_drift: drift(
                FLUTTER_SEED,
                FLUTTER_HOLD_S,
                FLUTTER_HOLD_SPREAD_S,
                FLUTTER_SMOOTHING_HZ,
                sample_rate,
            ),
            wow: smoother(defaults.wow).with_time(DEPTH_GLIDE_MS, sample_rate),
            flutter: smoother(defaults.flutter).with_time(DEPTH_GLIDE_MS, sample_rate),
            saturation: smoother(defaults.saturation),
            saturation_gain: 1.0,
            saturation_blend: 0.0,
            saturation_makeup: 1.0,
            tone_octaves: smoother(defaults.tone_hz.log2()),
            hiss: smoother(0.0),
            hiss_on: false,
            out: smoother(1.0),
            mix: smoother(defaults.mix),
            primed: false,
        };
        tape.update_rolloff();
        tape.update_saturation_gain();
        tape
    }

    fn reset(&mut self) {
        for line in self.tape.iter_mut().chain(&mut self.dry) {
            line.clear();
        }
        self.saturators = [self.silent; 2];
        self.tone = Default::default();
        self.hiss_rng = HISS_SEEDS.map(Rng::new);
        for filter in &mut self.hiss_highpass {
            filter.reset();
        }
        self.wow_drift.reset();
        self.flutter_drift.reset();
        self.hiss_gate.reset();
        self.primed = false;
    }

    fn set(&mut self, settings: &TapeSettings) {
        let snap = !self.primed;
        self.primed = true;
        self.wow.set(clamp(settings.wow, &WOW), snap);
        self.flutter.set(clamp(settings.flutter, &FLUTTER), snap);
        self.saturation
            .set(clamp(settings.saturation, &SATURATION), snap);
        let tone = clamp(settings.tone_hz, &TONE_HZ);
        self.tone_octaves.set(tone.log2(), snap);
        self.rolloff.set(tone, snap);
        let hiss = clamp(settings.hiss, &HISS);
        let hiss_amplitude = db_to_gain(HISS_DB) * 3f32.sqrt() * hiss * hiss;
        self.hiss.set(hiss_amplitude, snap);
        self.hiss_on = hiss > 0.0;
        self.out
            .set(db_to_gain(clamp(settings.out_db, &OUT_DB)), snap);
        self.mix.set(clamp(settings.mix, &MIX), snap);
        if snap {
            self.update_rolloff();
            self.update_saturation_gain();
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _transport: &Transport) {
        let wow_swing = ms_to_samples(WOW_MS, self.sample_rate);
        let flutter_swing = ms_to_samples(FLUTTER_MS, self.sample_rate);
        let centre = self.latency as f32 - SATURATION_DELAY;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let input_level = finite(*l).abs().max(finite(*r).abs());
            let wow = self.wow.next() * wow_swing * self.wow_drift.next();
            let flutter = self.flutter.next() * flutter_swing * self.flutter_drift.next();
            let delay = centre + wow + flutter;

            if self.saturation.is_moving() {
                self.saturation.next();
                self.update_saturation_gain();
            }
            if self.tone_octaves.is_moving() {
                self.tone_octaves.next();
                self.update_rolloff();
            }
            let rolloff = self.rolloff.next();
            let hiss = self.hiss.next() * self.hiss_gate.next(input_level);
            let out = self.out.next();
            let mix = self.mix.next();

            for (channel, sample) in [l, r].into_iter().enumerate() {
                let input = finite(*sample);
                let saturated = self.saturators[channel].process(
                    input,
                    self.saturation_gain,
                    self.saturation_blend,
                ) * self.saturation_makeup;
                let line = &mut self.tape[channel];
                let mut x = line.read(delay);
                line.push(flush_denormal(saturated));

                if hiss > 0.0 {
                    let noise = self.hiss_rng[channel].next_bipolar();
                    x += hiss * self.hiss_highpass[channel].highpass(noise);
                }
                let filters = &mut self.tone[channel];
                let dark = filters.rolloff.process(x, &self.rolloff_coefficients).low;
                let x = dry_wet(x, dark, rolloff);
                let band = filters.bump.process(x, &self.bump_coefficients).band;
                let wet = x + (self.bump_gain - 1.0) * self.bump_coefficients.k * band;

                let dry = &mut self.dry[channel];
                let late = dry.at(self.latency);
                dry.push(input);
                *sample = dry_wet(late, out * wet, mix);
            }
        }
    }

    /// The tape's longest delay and the filters' ring, and the hiss running on and fading out.
    fn tail_samples(&self) -> u32 {
        let tape = (2 * self.latency) as u32 + ms_to_samples(50.0, self.sample_rate) as u32;
        let hiss = if self.hiss_on {
            ((HISS_HOLD_S + HISS_FADE_OUT_S) * self.sample_rate) as u32
        } else {
            0
        };
        tape + hiss
    }

    fn latency_samples(&self) -> u32 {
        self.latency as u32
    }
}

//! One string: a digital waveguide loop (extended Karplus-Strong) of a delay line read at a
//! fractional delay, the stiffness chain and the loss filter.
//!
//! The loop's phase delay at the fundamental is exactly one period: the delay line makes up
//! whatever the filters do not, so tuning holds whatever the damping and stiffness. On note-off
//! the loss filter glides to a damped design (the release damper) while the read delay moves
//! with it, so the pitch stays put as the string is muted.

use std::f32::consts::TAU;

use crate::delay::{DelayLine, Lagrange, MIN_DELAY};
use crate::dispersion::{self, Dispersion};
use crate::loss::{self, LossDesign, LossFilter};

/// Everything one string needs to play one note.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StringTuning {
    pub frequency: f32,
    /// The period in samples.
    pub period: f32,
    pub ringing: LossDesign,
    /// The loss while the damper mutes the string.
    pub damped: LossDesign,
    pub dispersion: f32,
}

/// What shapes a string's tuning besides its pitch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StringShape {
    pub decay: f32,
    pub damping: f32,
    pub stiffness: f32,
    /// The damper's T60.
    pub release: f32,
    /// The highest pitch factor the note may be bent to (pitch wheel and vibrato), ≥ 1: the
    /// filters leave room in the shortest period it makes.
    pub highest_bend: f32,
}

/// The damped string's highs decay twice as fast as its fundamental this many harmonics up, at
/// the most.
const DAMPED_HARMONIC: f32 = 3.0;

impl StringTuning {
    /// `frequency` is clamped to what the delay line and the sample rate allow.
    pub fn new(frequency: f32, shape: &StringShape, sample_rate: f32, longest: f32) -> Self {
        Self::with_stiffness(frequency, shape, sample_rate, longest, None)
    }

    /// As [`StringTuning::new`], with the stiffness chain's coefficient given (`Some`) rather
    /// than designed: the strings of a course, a few cents apart, share one design.
    pub fn with_stiffness(
        frequency: f32,
        shape: &StringShape,
        sample_rate: f32,
        longest: f32,
        dispersion: Option<f32>,
    ) -> Self {
        let frequency = frequency.clamp(sample_rate / longest, sample_rate / 3.0);
        let period = sample_rate / frequency;
        let room = filter_room(period, shape);
        let ringing = LossDesign::new(
            frequency,
            shape.decay,
            loss::damping_hz(shape.damping),
            sample_rate,
            1.0,
            0.5 * room,
        );
        let dispersion = dispersion.unwrap_or_else(|| {
            let pole = ringing.pole as f64;
            let lag = move |w: f64| (pole * w.sin()).atan2(1.0 - pole * w.cos());
            dispersion::design(
                frequency,
                shape.stiffness,
                sample_rate,
                0.75 * (room - ringing.delay),
                lag,
            )
        });
        let mut tuning = Self {
            frequency,
            period,
            ringing,
            damped: ringing,
            dispersion,
        };
        tuning.reshape(shape, sample_rate);
        tuning
    }

    /// New decay, damping and release time for the same pitch and stiffness.
    pub fn reshape(&mut self, shape: &StringShape, sample_rate: f32) {
        let (frequency, period) = (self.frequency, self.period);
        let omega = TAU / period;
        let room = filter_room(period, shape);
        let chain = dispersion::chain_delay(omega, self.dispersion);
        // The interpolator loses a little at the fundamental between whole delays: made up
        // for in the loop gain, measured on a first design.
        let design = |t60: f32, damping_hz: f32, room: f32| {
            let first = LossDesign::new(frequency, t60, damping_hz, sample_rate, 1.0, room);
            let lagrange = Lagrange::new(period - first.delay - chain).magnitude(omega);
            LossDesign::new(
                frequency,
                t60,
                damping_hz,
                sample_rate,
                1.0 / lagrange.max(0.5),
                room,
            )
        };
        let damping_hz = loss::damping_hz(shape.damping);
        self.ringing = design(shape.decay, damping_hz, (0.5 * room).min(room - chain));
        let damped_hz = damping_hz.min(DAMPED_HARMONIC * frequency);
        self.damped = design(shape.release.min(shape.decay), damped_hz, room - chain);
    }
}

/// The phase delay the loop's filters may take in a period, leaving the line's read delay at
/// least [`MIN_DELAY`] in the shortest period the note may be bent to. The filters' delays only
/// fall as the pitch rises, so their delays at the fundamental are the most they take.
fn filter_room(period: f32, shape: &StringShape) -> f32 {
    (period / shape.highest_bend.max(1.0) - MIN_DELAY - 0.25).max(0.0)
}

/// One partial of a string: where it sits as a multiple of the fundamental, and its T60.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Partial {
    pub ratio: f32,
    pub t60: f32,
}

/// The first `count` partials of a ringing string at `frequency`: their stretch from the
/// stiffness and their decay from the loss filter. Allocates: for editors and charts.
pub fn partials(
    frequency: f32,
    shape: &StringShape,
    sample_rate: f32,
    count: usize,
) -> Vec<Partial> {
    let tuning = StringTuning::new(frequency, shape, sample_rate, sample_rate / 10.0);
    (1..=count)
        .map(|n| {
            let ratio = dispersion::partial_ratio(n as f64, shape.stiffness as f64) as f32;
            let omega = TAU * frequency * ratio / sample_rate;
            let gain = tuning.ringing.magnitude(omega.min(std::f32::consts::PI));
            let db_per_second = -20.0 * gain.log10() * frequency;
            let t60 = if db_per_second > 0.0 {
                60.0 / db_per_second
            } else {
                f32::INFINITY
            };
            Partial { ratio, t60 }
        })
        .collect()
}

pub struct Waveguide {
    line: DelayLine,
    taps: Lagrange,
    tuning: StringTuning,
    /// The period at the current bend.
    bent_period: f32,
    /// Read delays at the current bend for the ringing and the damped loss.
    ringing_delay: f32,
    damped_delay: f32,
    /// The read delay now and its change per sample over the current control block.
    delay: f32,
    delay_step: f32,
    gain: f32,
    gain_step: f32,
    pole: f32,
    pole_step: f32,
    dispersion: Dispersion,
    loss: LossFilter,
    /// Samples written since the string was last started on a silent line: older ones belong
    /// to an earlier note and read as silence. Counts up to the line's length.
    fresh: usize,
}

impl Waveguide {
    /// A string whose period can reach `longest` samples. Allocates.
    pub fn new(longest: f32) -> Self {
        let tuning = StringTuning {
            frequency: 440.0,
            period: 100.0,
            ringing: LossDesign::LOSSLESS,
            damped: LossDesign::LOSSLESS,
            dispersion: 0.0,
        };
        Self {
            line: DelayLine::new(longest.ceil() as usize + 4),
            taps: Lagrange::new(100.0),
            tuning,
            bent_period: 100.0,
            ringing_delay: 100.0,
            damped_delay: 100.0,
            delay: 100.0,
            delay_step: 0.0,
            gain: 0.0,
            gain_step: 0.0,
            pole: 0.0,
            pole_step: 0.0,
            dispersion: Dispersion::default(),
            loss: LossFilter::default(),
            fresh: 0,
        }
    }

    /// The longest period the line holds.
    pub fn longest(&self) -> f32 {
        self.line.max_delay()
    }

    /// Takes on a new tuning, ringing, from silence. The line itself is not touched: what an
    /// earlier note left there reads as silence until the new note has overwritten it.
    pub fn start(&mut self, tuning: &StringTuning, bend: f32) {
        self.fresh = 0;
        self.dispersion.reset();
        self.loss.reset();
        self.tuning = *tuning;
        self.dispersion.set_coefficient(tuning.dispersion);
        self.set_bend(bend);
        self.gain = tuning.ringing.gain;
        self.pole = tuning.ringing.pole;
        self.delay = self.ringing_delay;
        self.taps = Lagrange::new(self.delay);
        self.delay_step = 0.0;
        self.gain_step = 0.0;
        self.pole_step = 0.0;
    }

    /// New decay, damping and release time while the string rings; the next glide moves
    /// there.
    pub fn reshape(&mut self, shape: &StringShape, sample_rate: f32, bend: f32) {
        self.tuning.reshape(shape, sample_rate);
        self.set_bend(bend);
    }

    /// Retunes the read delays for a pitch `bend` (a frequency factor), exactly: the filters'
    /// phase delays are taken at the bent fundamental.
    pub fn set_bend(&mut self, bend: f32) {
        let tuning = &self.tuning;
        let period = tuning.period / bend;
        self.bent_period = period;
        let omega = TAU / period;
        let chain = dispersion::chain_delay(omega, tuning.dispersion);
        let read = |loss: &LossDesign| {
            (period - loss.delay_at(omega) - chain).clamp(MIN_DELAY, self.line.max_delay())
        };
        self.ringing_delay = read(&tuning.ringing);
        self.damped_delay = read(&tuning.damped);
    }

    /// Glides over the next `samples` samples to `damper` (0 ringing, 1 damped) and a pitch
    /// `vibrato` factor on top of the bend.
    pub fn glide_to(&mut self, damper: f32, vibrato: f32, samples: usize) {
        let (ringing, damped) = (&self.tuning.ringing, &self.tuning.damped);
        let lerp = |a: f32, b: f32| a + (b - a) * damper;
        // The vibrato moves the period; the filters' share of it stays.
        let delay =
            lerp(self.ringing_delay, self.damped_delay) + self.bent_period * (1.0 / vibrato - 1.0);
        let delay = delay.clamp(MIN_DELAY, self.line.max_delay());
        let steps = samples.max(1) as f32;
        self.delay_step = (delay - self.delay) / steps;
        self.gain_step = (lerp(ringing.gain, damped.gain) - self.gain) / steps;
        self.pole_step = (lerp(ringing.pole, damped.pole) - self.pole) / steps;
    }

    /// One sample: `input` joins the loop, whose returning vibration is scaled by `mute`.
    #[inline]
    pub fn process(&mut self, input: f32, mute: f32) -> f32 {
        if self.delay_step != 0.0 {
            self.delay += self.delay_step;
            self.taps = Lagrange::new(self.delay);
        }
        self.gain += self.gain_step;
        self.pole += self.pole_step;
        let read = if self.fresh >= DelayLine::reach(&self.taps) {
            self.line.read(&self.taps)
        } else {
            self.line.read_fresh(&self.taps, self.fresh)
        };
        let looped = self
            .loss
            .process(self.dispersion.process(read), self.gain, self.pole);
        let out = input + mute * looped;
        self.line.push(out);
        self.fresh = (self.fresh + 1).min(self.line.len());
        out
    }
}

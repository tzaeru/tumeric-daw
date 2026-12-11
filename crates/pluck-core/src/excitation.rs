//! What sets a string going: a pluck (a displacement released, softened by a brightness
//! low-pass) or a hammer strike (a force pulse whose width sets its hardness), placed along the
//! string by a comb `1 − z^(−βN)`, which removes every harmonic with a node at the plucking
//! point.
//!
//! The strings' output is the force on the bridge. A pluck's is a rectangle as long as the
//! plucking point is from the bridge (`βN`): a released step through the comb, its harmonics
//! falling as `sin(πnβ)/n`. A strike's is the hammer's pulse through the comb. Either has its
//! average over a period removed, so the loop carries no DC.
//!
//! A stroke is rendered whole, at note-on, into a scratch buffer, measured and scaled so that
//! its first six harmonics carry the same power whatever the hardness, position and pitch
//! (within a peak limit); velocity then sets the level. The voice queues it and feeds it into its strings sample by
//! sample.

use std::f32::consts::TAU;

use fx_core::rng::Rng;

use crate::patch::{Excitation, ExcitationPatch};

/// Strokes are measured on this many harmonics.
const MEASURED_HARMONICS: usize = 6;
/// The RMS of those harmonics in a stroke at full velocity, before the loop starts losing.
pub const REFERENCE_RMS: f32 = 0.085;
/// ...unless that would take its peak above this: a pluck right by the bridge or a very short
/// hammer has weak low harmonics, and comes out thin rather than spiky.
pub const MAX_PEAK: f32 = 0.6;
/// A pluck's brightness low-pass for the softest finger and the hardest plectrum, at middle C;
/// it follows the pitch by half an octave per octave.
const SOFT_HZ: f32 = 500.0;
const HARD_HZ: f32 = 14_000.0;
const MIDDLE_C_HZ: f32 = 261.63;
/// Full velocity sensitivity darkens a pluck by this many octaves at the softest touch.
const VELOCITY_OCTAVES: f32 = 3.0;
/// A hammer swung softly stays on the string longer, up to this many times as long at full
/// sensitivity (felt hardens as it is pressed harder)...
const STRIKE_VELOCITY_WIDTH: f32 = 2.5;
/// ...and goes through a low-pass this many octaves below 12 kHz.
const STRIKE_VELOCITY_OCTAVES: f32 = 4.0;
const LOWEST_CUTOFF_HZ: f32 = 100.0;
/// The scrape of the finger or plectrum: decaying noise mixed with the pluck's impulse.
const NOISE_SECONDS: f32 = 0.0005;
const NOISE_SOFT: f32 = 0.1;
const NOISE_HARD: f32 = 0.3;
const SCRAPE_TIME_CONSTANTS: f32 = 8.0;
/// A hammer stays in contact for at most this share of the period.
const MAX_STRIKE_PERIODS: f32 = 0.7;
/// Low-pass tails are rendered for this many time constants.
const TAIL_TIME_CONSTANTS: f32 = 12.0;

/// The longest stroke in samples at `sample_rate` for strings down to `longest` samples per
/// period.
pub fn longest_stroke(sample_rate: f32, longest_period: f32) -> usize {
    let tail = TAIL_TIME_CONSTANTS * sample_rate / (TAU * LOWEST_CUTOFF_HZ);
    let strike = crate::limits::STRIKE_WIDTH_SECONDS.max * sample_rate;
    (longest_period + strike + tail).ceil() as usize + 4
}

/// One stroke of the string.
#[derive(Clone, Copy, Debug)]
pub struct Stroke {
    /// 0..1.
    pub velocity: f32,
    /// A factor on the pluck's brightness: below 1 for an up-stroke.
    pub brightness: f32,
    /// A factor on the level; negative strokes go the other way.
    pub level: f32,
    pub seed: u32,
}

/// A stroke rendered by [`render`]: `samples × scale` is the force to feed the strings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rendered {
    pub length: usize,
    pub scale: f32,
}

/// Renders a stroke for a note at `frequency` into the start of `out`.
///
/// The work is kept small, since it happens on the audio thread at note-on: the force before
/// the brightness low-pass is non-zero only for the short pulse the position comb leaves, so
/// the harmonics and the DC are measured on that alone (with the low-pass's known gain), and the
/// low-pass, the DC removal and the peak are one pass over the stroke. The level is applied as
/// the stroke is queued.
pub fn render(
    patch: &ExcitationPatch,
    stroke: &Stroke,
    frequency: f32,
    sample_rate: f32,
    out: &mut [f32],
) -> Rendered {
    let period = sample_rate / frequency;
    let velocity = stroke.velocity.clamp(0.0, 1.0);
    let softness = patch.velocity * (1.0 - velocity);
    let comb = patch.position * period;
    // The force before the brightness low-pass, how long it lasts once the comb has turned the
    // step into a pulse, and the low-pass: one pole per stage.
    let (length, support, tail, cutoff, stages) = match patch.mode {
        Excitation::Pluck => {
            let cutoff = pluck_cutoff(patch.hardness, frequency) * stroke.brightness
                / 2f32.powf(VELOCITY_OCTAVES * softness);
            let cutoff = cutoff.clamp(LOWEST_CUTOFF_HZ, 0.45 * sample_rate);
            let tail = TAIL_TIME_CONSTANTS * sample_rate / (TAU * cutoff);
            let length = ((comb + tail).max(period).ceil() as usize).min(out.len());
            let scrape = scrape_samples(sample_rate);
            let support = (comb.ceil() as usize + 2 + scrape).min(length);
            pluck(patch.hardness, stroke.seed, scrape, &mut out[..support]);
            (length, support, tail, cutoff, 2)
        }
        Excitation::Strike => {
            let width = (patch.strike_width * sample_rate).min(MAX_STRIKE_PERIODS * period)
                * (1.0 + (STRIKE_VELOCITY_WIDTH - 1.0) * softness);
            let width = width.max(2.0);
            let cutoff = (12_000.0 / 2f32.powf(STRIKE_VELOCITY_OCTAVES * softness))
                .clamp(LOWEST_CUTOFF_HZ, 0.45 * sample_rate);
            let tail = TAIL_TIME_CONSTANTS * sample_rate / (TAU * cutoff);
            let length = ((comb + width + tail).max(period).ceil() as usize).min(out.len());
            let support = ((comb + width).ceil() as usize + 2).min(length);
            strike(width, &mut out[..support]);
            (length, support, tail, cutoff, 1)
        }
    };
    position_comb(&mut out[..support], comb);
    let pole = (-TAU * cutoff / sample_rate).exp();
    let (rms, sum) = measure(&out[..support], period, |omega| {
        let gain = (1.0 - pole) / (1.0 - 2.0 * pole * omega.cos() + pole * pole).sqrt();
        gain.powi(stages)
    });
    // The low-pass keeps the sum; taking it off the first period leaves no DC in the loop.
    let first = (period.round() as usize).clamp(1, length);
    let offset = (sum / first as f64) as f32;
    let ringing = (support + tail.ceil() as usize).min(length);
    let peak = low_pass(
        &mut out[..length],
        support,
        ringing,
        pole,
        stages,
        first,
        offset,
    );
    let level = velocity_gain(velocity, patch.velocity) * stroke.level;
    let scale = if rms > 1e-9 && peak > 0.0 {
        (REFERENCE_RMS / rms).min(MAX_PEAK / peak) * level
    } else {
        0.0
    };
    Rendered { length, scale }
}

/// The amplitudes of the first `count` harmonics a stroke at full velocity gives a note at
/// `frequency`, as the loop plays them before losing anything. Allocates: for editors and
/// charts.
pub fn harmonics(
    patch: &ExcitationPatch,
    frequency: f32,
    sample_rate: f32,
    count: usize,
) -> Vec<f32> {
    let longest = sample_rate / frequency;
    let mut stroke = vec![0.0; longest_stroke(sample_rate, longest)];
    let full = Stroke {
        velocity: 1.0,
        brightness: 1.0,
        level: 1.0,
        seed: 1,
    };
    let rendered = render(patch, &full, frequency, sample_rate, &mut stroke);
    let length = rendered.length;
    stroke[..length]
        .iter_mut()
        .for_each(|sample| *sample *= rendered.scale);
    let period = sample_rate / frequency;
    (1..=count)
        .map(|k| {
            let omega = TAU as f64 * k as f64 / period as f64;
            (2.0 * goertzel(&stroke[..length], omega) / period as f64) as f32
        })
        .collect()
}

/// The level velocity gives: full at velocity 1, falling with sensitivity as `v^(1.5 s)`.
pub fn velocity_gain(velocity: f32, sensitivity: f32) -> f32 {
    velocity.max(1e-3).powf(1.5 * sensitivity)
}

/// The pluck's brightness low-pass for `hardness` on a note at `frequency`.
pub fn pluck_cutoff(hardness: f32, frequency: f32) -> f32 {
    // Spread so that each step of hardness brightens about as much as the last.
    let curve = hardness.clamp(0.0, 1.0).powf(1.3);
    let at_middle_c = SOFT_HZ * (HARD_HZ / SOFT_HZ).powf(curve);
    at_middle_c * (frequency / MIDDLE_C_HZ).sqrt().clamp(0.5, 3.0)
}

/// How long the scrape lasts: eight time constants, to -70 dB.
fn scrape_samples(sample_rate: f32) -> usize {
    (SCRAPE_TIME_CONSTANTS * NOISE_SECONDS * sample_rate) as usize
}

/// A released step with a little decaying noise (the finger's or plectrum's scrape) over its
/// first `scrape` samples, before the brightness low-pass.
fn pluck(hardness: f32, seed: u32, scrape: usize, out: &mut [f32]) {
    let mut rng = Rng::new(seed);
    let noise = NOISE_SOFT + (NOISE_HARD - NOISE_SOFT) * hardness;
    let noise_decay = (-SCRAPE_TIME_CONSTANTS / scrape as f32).exp();
    let scrape = scrape.min(out.len());
    let mut envelope = noise;
    for sample in &mut out[..scrape] {
        *sample = 1.0 + envelope * rng.next_bipolar();
        envelope *= noise_decay;
    }
    out[scrape..].fill(1.0);
}

/// A raised-cosine force pulse `width` samples long.
fn strike(width: f32, out: &mut [f32]) {
    for (i, sample) in out.iter_mut().enumerate() {
        let t = (i as f32 + 0.5) / width;
        *sample = if t < 1.0 {
            0.5 - 0.5 * (TAU * t).cos()
        } else {
            0.0
        };
    }
}

/// Runs `signal` (non-zero only in its first `support` samples) through `stages` one-pole
/// low-passes in series, in place, subtracting `offset` from the first `first` samples. The
/// low-pass has rung out after `ringing` samples: beyond them only the offset is left.
/// Returns the peak of the result.
fn low_pass(
    signal: &mut [f32],
    support: usize,
    ringing: usize,
    pole: f32,
    stages: i32,
    first: usize,
    offset: f32,
) -> f32 {
    let gain = 1.0 - pole;
    let (filtered, rest) = signal.split_at_mut(ringing.min(signal.len()));
    let offset_left = first.saturating_sub(filtered.len()).min(rest.len());
    rest[..offset_left].fill(-offset);
    rest[offset_left..].fill(0.0);
    // The recursion is serial; everything else is a plain pass over the samples.
    let support = support.min(filtered.len());
    let (mut one, mut two) = (0.0f32, 0.0f32);
    if stages == 2 {
        for (i, sample) in filtered.iter_mut().enumerate() {
            let x = if i < support { *sample } else { 0.0 };
            one += gain * (x - one);
            two += gain * (one - two);
            *sample = two;
        }
    } else {
        for (i, sample) in filtered.iter_mut().enumerate() {
            let x = if i < support { *sample } else { 0.0 };
            one += gain * (x - one);
            *sample = one;
        }
    }
    let first = first.min(filtered.len());
    filtered[..first]
        .iter_mut()
        .for_each(|sample| *sample -= offset);
    let peak = filtered.iter().fold(0.0f32, |most, x| most.max(x.abs()));
    if offset_left > 0 {
        peak.max(offset.abs())
    } else {
        peak
    }
}

/// Subtracts the signal delayed by `delay` samples (linearly interpolated), in place.
fn position_comb(signal: &mut [f32], delay: f32) {
    let whole = delay as usize;
    let fraction = delay - whole as f32;
    for i in (0..signal.len()).rev() {
        let near = if i >= whole { signal[i - whole] } else { 0.0 };
        let far = if i > whole {
            signal[i - whole - 1]
        } else {
            0.0
        };
        signal[i] -= (1.0 - fraction) * near + fraction * far;
    }
}

/// The RMS of the first harmonics of `signal` through a filter of gain `gain(ω)`, repeated
/// every `period` samples as the loop would play it before losing anything; and the signal's
/// sum. One pass for all the harmonics.
fn measure(signal: &[f32], period: f32, gain: impl Fn(f32) -> f32) -> (f32, f64) {
    let omegas: [f64; MEASURED_HARMONICS] =
        std::array::from_fn(|k| TAU as f64 * (k + 1) as f64 / period as f64);
    let coefficients = omegas.map(|omega| 2.0 * omega.cos());
    // Goertzel's recursions, side by side so that they run in parallel.
    let (mut last, mut before) = ([0.0f64; MEASURED_HARMONICS], [0.0f64; MEASURED_HARMONICS]);
    let mut sum = 0.0f64;
    for &x in signal {
        let x = x as f64;
        sum += x;
        for k in 0..MEASURED_HARMONICS {
            let next = x + coefficients[k] * last[k] - before[k];
            before[k] = last[k];
            last[k] = next;
        }
    }
    let power: f64 = last
        .iter()
        .zip(&before)
        .zip(&coefficients)
        .zip(&omegas)
        .map(|(((&s1, &s2), c), &omega)| {
            let magnitude = (s1 * s1 + s2 * s2 - c * s1 * s2).max(0.0).sqrt();
            let amplitude = 2.0 * magnitude * gain(omega as f32) as f64 / period as f64;
            amplitude * amplitude / 2.0
        })
        .sum();
    (power.sqrt() as f32, sum)
}

/// The magnitude of `signal`'s spectrum at `omega` radians per sample.
fn goertzel(signal: &[f32], omega: f64) -> f64 {
    let coefficient = 2.0 * omega.cos();
    let (mut s1, mut s2) = (0.0f64, 0.0f64);
    for &x in signal {
        let s0 = x as f64 + coefficient * s1 - s2;
        s2 = s1;
        s1 = s0;
    }
    (s1 * s1 + s2 * s2 - coefficient * s1 * s2).max(0.0).sqrt()
}

/// Strokes waiting to go into the strings: a ring of future samples that new strokes are added
/// to, so they overlap without cutting each other off.
pub struct Queue {
    buffer: Box<[f32]>,
    mask: usize,
    read: usize,
    /// Samples from `read` that may still hold something.
    pending: usize,
}

impl Queue {
    /// Holds strokes of up to `longest` samples, starting up to a control block ahead.
    /// Allocates.
    pub fn new(longest: usize) -> Self {
        let length = (longest + 64).next_power_of_two();
        Self {
            buffer: vec![0.0; length].into_boxed_slice(),
            mask: length - 1,
            read: 0,
            pending: 0,
        }
    }

    /// Adds `stroke` times `scale` starting `offset` samples from now.
    pub fn add(&mut self, offset: usize, stroke: &[f32], scale: f32) {
        let room = self.buffer.len() - offset.min(self.buffer.len());
        for (i, &sample) in stroke.iter().take(room).enumerate() {
            self.buffer[(self.read + offset + i) & self.mask] += scale * sample;
        }
        self.pending = self.pending.max(offset + stroke.len().min(room));
    }

    #[inline]
    pub fn pop(&mut self) -> f32 {
        if self.pending == 0 {
            return 0.0;
        }
        let sample = std::mem::take(&mut self.buffer[self.read]);
        self.read = (self.read + 1) & self.mask;
        self.pending -= 1;
        sample
    }

    pub fn is_empty(&self) -> bool {
        self.pending == 0
    }

    /// Empties the queue. Only the pending samples can hold anything: the rest were zeroed as
    /// they were read.
    pub fn clear(&mut self) {
        let (end, length) = (self.read + self.pending, self.buffer.len());
        if end <= length {
            self.buffer[self.read..end].fill(0.0);
        } else {
            self.buffer[self.read..].fill(0.0);
            self.buffer[..end - length].fill(0.0);
        }
        self.pending = 0;
    }
}

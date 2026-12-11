//! The granular shifter: overlapping Hann-windowed grains read a stereo delay line at the
//! shifted rate, a new one every half grain.
//!
//! A new grain does not start at a fixed spot. It searches a short stretch for the place whose
//! signal best matches what the newest playing grain is reading (normalised cross-correlation
//! of the two channels' sum) and starts there, so the two grains crossfade in phase: steady
//! tones keep their level instead of beating at the grain rate. Spray then adds a random offset
//! to that place and to the start times, from clean to grainy.
//!
//! The search runs within one sample, so its cost must not grow with the sample rate. It
//! compares every `stride`-th sample ([`MATCH_RATE`]), first at every `stride`-th place, then
//! at every place around the best of those: a fixed amount of work at any rate.
//!
//! The output is the windowed sum divided by the windows' total: by their plain sum when the
//! crossfading grains match (they add in phase), by their root-sum-square when they do not
//! (noise adds in power), and in between by how well they matched. Either way the level holds
//! through the crossfade.

use std::f32::consts::PI;

use crate::delay_line::{DelayLine, MIN_DELAY};
use crate::rng::Rng;
use crate::tempo::ms_to_samples;

/// Grains start at least a quarter grain apart, so no more than this many overlap.
const MAX_GRAINS: usize = 4;
/// How far past its earliest safe start a grain may move to match the playing grain: a period
/// of the lowest tone it can line up (67 Hz).
pub const SEARCH_MS: f32 = 15.0;
/// How much signal the match compares.
pub const MATCH_MS: f32 = 10.0;
/// The match compares the signal at about this rate, or the sample rate if lower.
pub const MATCH_RATE: f32 = 24_000.0;
/// Below this summed window weight the output fades instead of being scaled up: only where
/// sprayed grains leave a gap.
const MIN_WEIGHT: f32 = 0.25;
const SEED: u32 = 0x5EED_6A11;

/// How the grains run, for one sample.
#[derive(Clone, Copy, Debug)]
pub struct GrainSettings {
    /// Read rate: 2 is an octave up, 0.5 an octave down.
    pub ratio: f32,
    /// Grain length in samples.
    pub length: f32,
    /// The shortest delay a grain reads, in samples: the delay before the shifter, at least
    /// [`MIN_DELAY`].
    pub delay: f32,
    /// 0..1: random start times and positions.
    pub spray: f32,
}

impl GrainSettings {
    /// The longest delay a grain reaches with these settings, in samples.
    pub fn reach(&self, sample_rate: f32) -> f32 {
        self.delay.max(MIN_DELAY)
            + (self.ratio - 1.0).abs() * self.length
            + self.search(sample_rate) as f32
            + self.spray * self.max_spray()
    }

    /// The earliest safe start: grains shifting up catch up with the input, so they start
    /// far enough back to end at `delay`.
    fn first_delay(&self) -> f32 {
        self.delay.max(MIN_DELAY) + (self.ratio - 1.0).max(0.0) * self.length
    }

    fn search(&self, sample_rate: f32) -> usize {
        ms_to_samples(SEARCH_MS, sample_rate).min(0.5 * self.length) as usize
    }

    fn compared(&self, sample_rate: f32) -> usize {
        (ms_to_samples(MATCH_MS, sample_rate).min(0.5 * self.length) as usize).max(1)
    }

    fn max_spray(&self) -> f32 {
        0.5 * self.length
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Grain {
    /// Read position in samples behind the line's write position.
    delay: f32,
    /// Position in the window, 0..1.
    phase: f32,
    /// Window advance per sample: 1 / length.
    step: f32,
    /// How well it matched the grain before it, 0..1.
    coherence: f32,
    active: bool,
}

pub struct Grains {
    sample_rate: f32,
    /// The match compares every `stride`-th sample.
    stride: usize,
    grains: [Grain; MAX_GRAINS],
    /// The most recently started grain: the one a new grain lines up with.
    newest: Option<usize>,
    /// Samples until the next grain starts.
    until_next: f32,
    rng: Rng,
    /// Scratch for the match, every `stride`-th sample: the playing grain's signal, and the
    /// stretch searched.
    reference: Vec<f32>,
    candidates: Vec<f32>,
}

impl Grains {
    /// Allocates the match buffers. Not for the audio thread.
    pub fn new(sample_rate: f32) -> Self {
        let stride = match_stride(sample_rate);
        let points = |ms| (ms_to_samples(ms, sample_rate) / stride as f32).ceil() as usize + 1;
        Self {
            sample_rate,
            stride,
            grains: [Grain::default(); MAX_GRAINS],
            newest: None,
            until_next: 0.0,
            rng: Rng::new(SEED),
            reference: vec![0.0; points(MATCH_MS)],
            candidates: vec![0.0; points(MATCH_MS) + points(SEARCH_MS)],
        }
    }

    /// Extra delay line room the grains need past [`GrainSettings::reach`]: the matched
    /// stretch.
    pub fn margin(sample_rate: f32) -> usize {
        ms_to_samples(MATCH_MS, sample_rate).ceil() as usize + match_stride(sample_rate) + 2
    }

    pub fn reset(&mut self) {
        self.grains = [Grain::default(); MAX_GRAINS];
        self.newest = None;
        self.until_next = 0.0;
        self.rng = Rng::new(SEED);
    }

    /// One stereo sample of shifted signal from `lines`. Call before pushing this sample's input.
    #[inline]
    pub fn next(&mut self, lines: &[DelayLine; 2], settings: &GrainSettings) -> [f32; 2] {
        if self.until_next <= 0.0 {
            self.start(lines, settings);
            let jitter = 0.5 * settings.spray * self.rng.next_bipolar();
            self.until_next += 0.5 * settings.length * (1.0 + jitter);
        }
        self.until_next -= 1.0;

        let coherence = self
            .newest
            .map_or(1.0, |index| self.grains[index].coherence);
        let drift = 1.0 - settings.ratio;
        let mut sum = [0.0; 2];
        let (mut weight, mut power) = (0.0, 0.0);
        for grain in self.grains.iter_mut().filter(|grain| grain.active) {
            let window = (PI * grain.phase).sin().powi(2);
            sum[0] += window * lines[0].read(grain.delay);
            sum[1] += window * lines[1].read(grain.delay);
            weight += window;
            power += window * window;
            grain.phase += grain.step;
            grain.delay = (grain.delay + drift).max(MIN_DELAY);
            grain.active = grain.phase < 1.0;
        }
        let total = coherence * weight + (1.0 - coherence) * power.sqrt();
        let scale = 1.0 / total.max(MIN_WEIGHT);
        sum.map(|s| s * scale)
    }

    fn start(&mut self, lines: &[DelayLine; 2], settings: &GrainSettings) {
        let earliest = settings.first_delay();
        // Whole samples, so a sprayed grain keeps the fraction the match gave it.
        let spray = (settings.spray * settings.max_spray() * self.rng.next_unit()).round();
        let playing = self
            .newest
            .map(|index| self.grains[index])
            .filter(|grain| grain.active);
        let (delay, coherence) = playing
            .and_then(|grain| self.follow(lines, grain.delay, earliest, spray, settings))
            .unwrap_or((earliest + spray, 1.0));

        let grain = Grain {
            delay,
            phase: 0.0,
            step: 1.0 / settings.length.max(1.0),
            coherence,
            active: true,
        };
        if self.grains.iter().all(|grain| !grain.active) {
            // From rest, a twin half way through its window crossfades with the new grain, so
            // the output starts at full weight.
            self.grains[1] = Grain {
                phase: 0.5,
                ..grain
            };
        }
        let slot = self
            .grains
            .iter()
            .position(|grain| !grain.active)
            .unwrap_or_else(|| self.oldest());
        self.grains[slot] = grain;
        self.newest = Some(slot);
    }

    fn oldest(&self) -> usize {
        (0..MAX_GRAINS)
            .max_by(|&a, &b| self.grains[a].phase.total_cmp(&self.grains[b].phase))
            .unwrap_or(0)
    }

    /// Where a grain following the one at `playing` starts (the best match at or past
    /// `earliest`, `spray` samples further back), and how well it matches there (0..1). None
    /// while the playing grain reads silence.
    ///
    /// The match compares what the grains play next: the samples just newer than their read
    /// positions, as far as the line holds them (older ones near the write position).
    fn follow(
        &mut self,
        lines: &[DelayLine; 2],
        playing: f32,
        earliest: f32,
        spray: f32,
        settings: &GrainSettings,
    ) -> Option<(f32, f32)> {
        let compared = settings.compared(self.sample_rate);
        let points = compared.div_ceil(self.stride);
        let base = playing.floor() as isize;
        let first = (base + (earliest - playing).ceil() as isize).max(1);
        let lead = (base.min(first) - 1).clamp(0, compared as isize);
        let reference = &mut self.reference[..points];
        for (j, value) in reference.iter_mut().enumerate() {
            *value = mid(lines, base - lead + (j * self.stride) as isize);
        }
        let reference_energy = energy(reference);
        if reference_energy < 1e-12 * points as f64 {
            return None;
        }
        let start = self.best_match(lines, first - lead, points, settings) + lead + spray as isize;

        let reference = &self.reference[..points];
        let (cross, candidate_energy) = correlate(lines, reference, start - lead, self.stride);
        // Next to silence the windows' shape decides nothing: the plain sum never overshoots.
        let coherence = if candidate_energy < 1e-6 * reference_energy {
            1.0
        } else {
            (cross / (reference_energy * candidate_energy).sqrt()).clamp(0.0, 1.0)
        };
        Some((playing + (start - base) as f32, coherence as f32))
    }

    /// The whole-sample delay, at least `first`, whose window best matches the captured
    /// reference of `points` samples (normalised cross-correlation).
    fn best_match(
        &mut self,
        lines: &[DelayLine; 2],
        first: isize,
        points: usize,
        settings: &GrainSettings,
    ) -> isize {
        let stride = self.stride;
        let searched = settings.search(self.sample_rate);
        let steps = searched / stride;
        let candidates = &mut self.candidates[..points + steps];
        for (j, value) in candidates.iter_mut().enumerate() {
            *value = mid(lines, first + (j * stride) as isize);
        }

        // Coarse: every `stride`-th place, sliding the window's energy along.
        let reference = &self.reference[..points];
        let mut window_energy = energy(&candidates[..points]);
        let mut coarse = (0, f32::MIN);
        for step in 0..=steps {
            if step > 0 {
                let leaving = candidates[step - 1] as f64;
                let entering = candidates[step + points - 1] as f64;
                window_energy += entering * entering - leaving * leaving;
            }
            let window = &candidates[step..step + points];
            let score = dot(reference, window) / (window_energy.max(1e-12) as f32).sqrt();
            if score > coarse.1 {
                coarse = (step, score);
            }
        }

        // Fine: every place within a stride of the coarse best.
        let centre = coarse.0 * stride;
        let around = centre.saturating_sub(stride - 1)..=(centre + stride - 1).min(searched);
        let mut best = (centre, f64::MIN);
        for offset in around {
            let (cross, energy) = correlate(lines, reference, first + offset as isize, stride);
            let score = cross / energy.max(1e-12).sqrt();
            if score > best.1 {
                best = (offset, score);
            }
        }
        first + best.0 as isize
    }
}

/// Every how many samples the match compares at this rate.
fn match_stride(sample_rate: f32) -> usize {
    (sample_rate / MATCH_RATE).ceil().max(1.0) as usize
}

/// Both channels at a whole-sample delay: what the match compares.
fn mid(lines: &[DelayLine; 2], delay: isize) -> f32 {
    let delay = delay.max(1) as usize;
    lines[0].at(delay) + lines[1].at(delay)
}

/// The cross-correlation of `reference` with every `stride`-th sample from delay `first`, and
/// those samples' energy.
fn correlate(lines: &[DelayLine; 2], reference: &[f32], first: isize, stride: usize) -> (f64, f64) {
    let (mut cross, mut energy) = (0.0f64, 0.0f64);
    for (j, &value) in reference.iter().enumerate() {
        let candidate = mid(lines, first + (j * stride) as isize) as f64;
        cross += value as f64 * candidate;
        energy += candidate * candidate;
    }
    (cross, energy)
}

fn energy(signal: &[f32]) -> f64 {
    signal.iter().map(|&s| (s as f64).powi(2)).sum()
}

/// Dot product in eight lanes, so it vectorises.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let (a_chunks, b_chunks) = (a.chunks_exact(8), b.chunks_exact(8));
    let tail: f32 = a_chunks
        .remainder()
        .iter()
        .zip(b_chunks.remainder())
        .map(|(x, y)| x * y)
        .sum();
    let mut lanes = [0.0f32; 8];
    for (x, y) in a_chunks.zip(b_chunks) {
        for lane in 0..8 {
            lanes[lane] += x[lane] * y[lane];
        }
    }
    lanes.iter().sum::<f32>() + tail
}

//! Live signal analysis for the effect bench: a rolling history of the probed track, a
//! smoothed spectrum on a reusable FFT plan, scope triggering and level meters.

use realfft::num_complex::Complex;
use realfft::{RealFftPlanner, RealToComplex};
use std::collections::VecDeque;
use std::sync::Arc;

/// The most recent mono samples of one signal.
#[derive(Clone, Debug)]
pub struct History {
    samples: VecDeque<f32>,
    capacity: usize,
}

impl History {
    pub fn new(capacity: usize) -> Self {
        Self {
            samples: VecDeque::with_capacity(capacity),
            capacity,
        }
    }

    pub fn push(&mut self, sample: f32) {
        if self.samples.len() == self.capacity {
            self.samples.pop_front();
        }
        self.samples.push_back(sample);
    }

    pub fn len(&self) -> usize {
        self.samples.len()
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    pub fn clear(&mut self) {
        self.samples.clear();
    }

    /// The last `count` samples (fewer if not yet recorded), oldest first.
    pub fn latest(&self, count: usize) -> impl Iterator<Item = f32> + '_ {
        self.samples
            .iter()
            .skip(self.samples.len().saturating_sub(count))
            .copied()
    }
}

/// A magnitude spectrum averaged over successive updates.
pub struct Spectrum {
    fft: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    window_gain: f32,
    input: Vec<f32>,
    output: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
    /// Mean power per bin, scaled so a full-scale sine reads 1.0.
    power: Vec<f32>,
    sample_rate: f32,
    fresh: bool,
}

impl Spectrum {
    pub fn new(size: usize, sample_rate: f32) -> Self {
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(size);
        let window: Vec<f32> = (0..size)
            .map(|i| {
                let phase = std::f32::consts::TAU * i as f32 / size as f32;
                0.5 - 0.5 * phase.cos()
            })
            .collect();
        let window_gain = window.iter().sum::<f32>() / 2.0;
        Self {
            input: fft.make_input_vec(),
            output: fft.make_output_vec(),
            scratch: fft.make_scratch_vec(),
            power: vec![0.0; size / 2 + 1],
            fft,
            window,
            window_gain,
            sample_rate,
            fresh: true,
        }
    }

    pub fn size(&self) -> usize {
        self.window.len()
    }

    pub fn reset(&mut self) {
        self.power.fill(0.0);
        self.fresh = true;
    }

    /// Analyses the newest `size` samples of `history`. `smoothing` in `0.0..1.0` keeps that
    /// fraction of the previous average.
    pub fn update(&mut self, history: &History, smoothing: f32) {
        let size = self.size();
        let missing = size.saturating_sub(history.len());
        self.input[..missing].fill(0.0);
        for (slot, sample) in self.input[missing..].iter_mut().zip(history.latest(size)) {
            *slot = sample;
        }
        for (sample, w) in self.input.iter_mut().zip(&self.window) {
            *sample *= w;
        }
        if self
            .fft
            .process_with_scratch(&mut self.input, &mut self.output, &mut self.scratch)
            .is_err()
        {
            return;
        }
        let keep = if self.fresh {
            0.0
        } else {
            smoothing.clamp(0.0, 0.99)
        };
        self.fresh = false;
        for (power, bin) in self.power.iter_mut().zip(&self.output) {
            let magnitude = bin.norm() / self.window_gain;
            *power = *power * keep + magnitude * magnitude * (1.0 - keep);
        }
    }

    pub fn bin_hz(&self, bin: usize) -> f32 {
        bin as f32 * self.sample_rate / self.size() as f32
    }

    /// Level in dBFS (a full-scale sine is 0 dB) of the strongest bin between two
    /// frequencies, or interpolated between neighbouring bins when the span is narrower
    /// than one bin.
    pub fn db_between(&self, from_hz: f32, to_hz: f32) -> f32 {
        let per_bin = self.sample_rate / self.size() as f32;
        let last = self.power.len() - 1;
        let (a, b) = (from_hz / per_bin, to_hz / per_bin);
        let (first, end) = (a.ceil() as usize, b.floor() as usize);
        let power = if end >= first && first <= last {
            self.power[first..=end.min(last)]
                .iter()
                .fold(0.0f32, |m, &p| m.max(p))
        } else {
            let centre = ((a + b) / 2.0).clamp(0.0, last as f32);
            let low = centre.floor() as usize;
            let high = (low + 1).min(last);
            let t = centre - low as f32;
            self.power[low] * (1.0 - t) + self.power[high] * t
        };
        10.0 * power.max(1e-14).log10()
    }

    /// Levels at `points` log-spaced frequencies from `min_hz` to `max_hz`, each covering
    /// its share of the axis.
    pub fn curve(&self, points: usize, min_hz: f32, max_hz: f32) -> Vec<f32> {
        let ratio = (max_hz / min_hz).max(1.0);
        let at = |i: f32| min_hz * ratio.powf(i / points.max(1) as f32);
        (0..points)
            .map(|i| self.db_between(at(i as f32), at(i as f32 + 1.0)))
            .collect()
    }

    /// The frequency of the strongest bin above `min_hz`.
    pub fn peak_hz(&self, min_hz: f32) -> f32 {
        let first = (min_hz / self.bin_hz(1)).ceil() as usize;
        let best = self
            .power
            .iter()
            .enumerate()
            .skip(first.max(1))
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map_or(0, |(i, _)| i);
        self.bin_hz(best)
    }

    /// Power outside the strongest peak (`guard` bins either side of it) relative to the
    /// peak, in dB: how much noise and distortion a pure tone has picked up.
    pub fn residual_db(&self, min_hz: f32, guard: usize) -> f32 {
        let first = ((min_hz / self.bin_hz(1)).ceil() as usize).max(1);
        let Some(peak) =
            (first..self.power.len()).max_by(|&a, &b| self.power[a].total_cmp(&self.power[b]))
        else {
            return SILENCE_DB;
        };
        let near = peak.saturating_sub(guard)..=peak + guard;
        let (inside, outside) = (first..self.power.len()).fold((0.0f32, 0.0f32), |(i, o), bin| {
            if near.contains(&bin) {
                (i + self.power[bin], o)
            } else {
                (i, o + self.power[bin])
            }
        });
        if inside <= 0.0 {
            return SILENCE_DB;
        }
        (10.0 * (outside.max(1e-30) / inside).log10()).max(SILENCE_DB)
    }
}

/// Where to start drawing `window` samples of `signal` so the picture stands still: the
/// latest rising zero crossing that leaves a full window after it, else the newest window.
pub fn trigger(signal: &[f32], window: usize) -> usize {
    let newest = signal.len().saturating_sub(window);
    (1..=newest)
        .rev()
        .find(|&i| signal[i - 1] < 0.0 && signal[i] >= 0.0)
        .unwrap_or(newest)
}

/// A level display: peak with a slow fall, and RMS, in dBFS.
#[derive(Clone, Copy, Debug)]
pub struct Level {
    pub peak_db: f32,
    pub rms_db: f32,
}

impl Default for Level {
    fn default() -> Self {
        Self {
            peak_db: SILENCE_DB,
            rms_db: SILENCE_DB,
        }
    }
}

/// The floor of the meters and the spectrum view.
pub const SILENCE_DB: f32 = -120.0;

impl Level {
    /// Folds in a new reading taken `seconds` after the previous one. The peak falls by
    /// 20 dB per second.
    pub fn update(&mut self, peak: f32, rms: f32, seconds: f32) {
        let peak_db = analysis::to_db(peak).max(SILENCE_DB);
        let fallen = self.peak_db - 20.0 * seconds;
        self.peak_db = peak_db.max(fallen).max(SILENCE_DB);
        self.rms_db = analysis::to_db(rms).max(SILENCE_DB);
    }
}

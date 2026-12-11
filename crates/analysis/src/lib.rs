//! Offline signal analysis for tests and visualisation: levels, spectra, pitch.

use realfft::RealFftPlanner;

/// `frames` samples of a sine at `hz` with peak `amplitude`, starting at phase 0. The phase is
/// computed in f64, so the sine stays clean far below any f32 noise floor a test measures.
pub fn sine(hz: f32, amplitude: f32, frames: usize, sample_rate: f32) -> Vec<f32> {
    let step = std::f64::consts::TAU * hz as f64 / sample_rate as f64;
    (0..frames)
        .map(|i| amplitude * (step * i as f64).sin() as f32)
        .collect()
}

/// Deterministic white noise in [-amplitude, amplitude] from a xorshift generator.
pub fn noise(amplitude: f32, frames: usize, seed: u32) -> Vec<f32> {
    let mut state = seed.max(1);
    (0..frames)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            amplitude * (state as f32 / u32::MAX as f32 * 2.0 - 1.0)
        })
        .collect()
}

/// Equal-tempered frequency of MIDI key `key`, with A4 (key 69) at 440 Hz.
pub fn key_hz(key: f32) -> f32 {
    440.0 * ((key - 69.0) / 12.0).exp2()
}

pub fn rms(signal: &[f32]) -> f32 {
    if signal.is_empty() {
        return 0.0;
    }
    let sum: f64 = signal.iter().map(|&s| (s as f64) * (s as f64)).sum();
    (sum / signal.len() as f64).sqrt() as f32
}

pub fn peak(signal: &[f32]) -> f32 {
    signal.iter().fold(0.0, |max, &s| max.max(s.abs()))
}

pub fn dc_offset(signal: &[f32]) -> f32 {
    if signal.is_empty() {
        return 0.0;
    }
    (signal.iter().map(|&s| s as f64).sum::<f64>() / signal.len() as f64) as f32
}

pub fn to_db(amplitude: f32) -> f32 {
    20.0 * amplitude.max(1e-12).log10()
}

pub fn from_db(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

pub fn all_finite(signal: &[f32]) -> bool {
    signal.iter().all(|s| s.is_finite())
}

/// The largest change from one sample to the next: a click shows up as a jump far larger than
/// the steepest slope of the sound itself.
pub fn largest_step(signal: &[f32]) -> f32 {
    signal
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).abs())
        .fold(0.0, f32::max)
}

/// Number of distinct sample values, treating values closer than `tolerance` as equal.
pub fn distinct_levels(signal: &[f32], tolerance: f32) -> usize {
    let mut sorted: Vec<f32> = signal.to_vec();
    sorted.sort_by(f32::total_cmp);
    let mut count = 0;
    let mut last = f32::NEG_INFINITY;
    for s in sorted {
        if s - last > tolerance {
            count += 1;
            last = s;
        }
    }
    count
}

/// Magnitude spectrum of a Hann-windowed signal.
///
/// Magnitudes are scaled so that a full-scale sine reads about 1.0 at its bin.
pub struct Spectrum {
    pub bin_hz: f32,
    pub magnitudes: Vec<f32>,
}

pub fn spectrum(signal: &[f32], sample_rate: f32) -> Spectrum {
    let len = signal.len().max(2) & !1;
    let mut input: Vec<f32> = (0..len)
        .map(|i| {
            let sample = signal.get(i).copied().unwrap_or(0.0);
            sample * hann(i, len)
        })
        .collect();

    let mut planner = RealFftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(len);
    let mut output = fft.make_output_vec();
    fft.process(&mut input, &mut output)
        .expect("buffer sizes come from the planner");

    // Hann has a coherent gain of 0.5; a real sine splits its energy over +/- frequencies.
    let scale = 4.0 / len as f32;
    Spectrum {
        bin_hz: sample_rate / len as f32,
        magnitudes: output.iter().map(|c| c.norm() * scale).collect(),
    }
}

fn hann(i: usize, len: usize) -> f32 {
    let x = i as f32 / len as f32;
    0.5 - 0.5 * (std::f32::consts::TAU * x).cos()
}

impl Spectrum {
    pub fn bin_of(&self, hz: f32) -> usize {
        ((hz / self.bin_hz).round() as usize).min(self.magnitudes.len().saturating_sub(1))
    }

    /// Strongest magnitude within one bin of `hz`.
    pub fn magnitude_at(&self, hz: f32) -> f32 {
        let centre = self.bin_of(hz);
        let lo = centre.saturating_sub(1);
        let hi = (centre + 1).min(self.magnitudes.len() - 1);
        self.magnitudes[lo..=hi].iter().copied().fold(0.0, f32::max)
    }

    /// Frequency of the strongest bin above `min_hz`, refined by parabolic interpolation.
    pub fn peak_hz(&self, min_hz: f32) -> f32 {
        let start = self.bin_of(min_hz).max(1);
        let (bin, _) =
            self.magnitudes[start..]
                .iter()
                .enumerate()
                .fold(
                    (0, 0.0),
                    |best, (i, &m)| if m > best.1 { (i, m) } else { best },
                );
        self.interpolate(start + bin)
    }

    /// Local maxima at least `min_magnitude` strong, strongest first: (hz, magnitude).
    pub fn peaks(&self, min_magnitude: f32) -> Vec<(f32, f32)> {
        let m = &self.magnitudes;
        let mut found: Vec<(f32, f32)> = (1..m.len().saturating_sub(1))
            .filter(|&i| m[i] >= min_magnitude && m[i] > m[i - 1] && m[i] >= m[i + 1])
            .map(|i| (self.interpolate(i), m[i]))
            .collect();
        found.sort_by(|a, b| b.1.total_cmp(&a.1));
        found
    }

    /// Spectral centroid in Hz up to `max_hz`, from power: how bright the signal is.
    pub fn centroid(&self, max_hz: f32) -> f32 {
        let last = self.bin_of(max_hz);
        let (weighted, total) = self.magnitudes[1..=last].iter().enumerate().fold(
            (0.0f64, 0.0f64),
            |(w, t), (i, m)| {
                let power = (*m as f64).powi(2);
                (w + power * (i + 1) as f64, t + power)
            },
        );
        (weighted / total) as f32 * self.bin_hz
    }

    /// Sum of squared magnitudes between two frequencies, inclusive.
    pub fn energy_between(&self, lo_hz: f32, hi_hz: f32) -> f32 {
        let lo = self.bin_of(lo_hz);
        let hi = self.bin_of(hi_hz);
        self.magnitudes[lo..=hi].iter().map(|m| m * m).sum()
    }

    fn interpolate(&self, bin: usize) -> f32 {
        let m = &self.magnitudes;
        if bin == 0 || bin + 1 >= m.len() {
            return bin as f32 * self.bin_hz;
        }
        (bin as f32 + parabolic_offset(m[bin - 1], m[bin], m[bin + 1])) * self.bin_hz
    }
}

/// Where the vertex of the parabola through three equally spaced values lies, relative to
/// the middle one.
fn parabolic_offset(a: f32, b: f32, c: f32) -> f32 {
    let denominator = a - 2.0 * b + c;
    if denominator.abs() > f32::EPSILON {
        0.5 * (a - c) / denominator
    } else {
        0.0
    }
}

/// Bessel function of the first kind by its power series, fine for |x| ≲ 15: the amplitude
/// of sideband `n` when a sine is phase-modulated at index `x`, for checking measured spectra.
pub fn bessel_j(n: i32, x: f64) -> f64 {
    let order = n.unsigned_abs() as i32;
    let mut term = (x / 2.0).powi(order) / (1..=order).map(f64::from).product::<f64>();
    let mut sum = term;
    for k in 1..60 {
        term *= -(x / 2.0).powi(2) / (k as f64 * (k + order) as f64);
        sum += term;
    }
    if n < 0 && order % 2 == 1 { -sum } else { sum }
}

/// Fundamental frequency by normalised autocorrelation, searching `min_hz..=max_hz`.
pub fn estimate_pitch(signal: &[f32], sample_rate: f32, min_hz: f32, max_hz: f32) -> Option<f32> {
    let min_lag = (sample_rate / max_hz).floor().max(1.0) as usize;
    let max_lag = (sample_rate / min_hz).ceil() as usize;
    if signal.len() < max_lag * 2 {
        return None;
    }
    let window = signal.len() - max_lag - 1;
    let correlation = |lag: usize| -> f32 {
        let (mut cross, mut energy_a, mut energy_b) = (0.0f64, 0.0f64, 0.0f64);
        for i in 0..window {
            let (a, b) = (signal[i] as f64, signal[i + lag] as f64);
            cross += a * b;
            energy_a += a * a;
            energy_b += b * b;
        }
        let norm = (energy_a * energy_b).sqrt();
        if norm > 0.0 {
            (cross / norm) as f32
        } else {
            0.0
        }
    };

    let scores: Vec<f32> = (min_lag..=max_lag + 1).map(correlation).collect();
    let best = scores.iter().copied().fold(f32::MIN, f32::max);
    if best < 0.5 {
        return None;
    }
    // The first peak close to the best avoids octave errors from longer lags.
    let index = (1..scores.len() - 1).find(|&i| {
        scores[i] >= 0.9 * best && scores[i] >= scores[i - 1] && scores[i] >= scores[i + 1]
    })?;
    let offset = parabolic_offset(scores[index - 1], scores[index], scores[index + 1]);
    Some(sample_rate / ((min_lag + index) as f32 + offset))
}

//! Test signals and measurements shared by the components' charts.

use analysis::{Spectrum, estimate_pitch, peak, sine, spectrum, to_db};

pub const SR: f32 = 48_000.0;

/// Windows of `window` seconds every 5 ms from `from` seconds on, while they fit in `signal`,
/// each with the time of its centre.
pub fn windows(signal: &[f32], from: f32, window: f32) -> impl Iterator<Item = (f32, &[f32])> {
    let (from, window) = ((from * SR) as usize, (window * SR) as usize);
    let hop = (0.005 * SR) as usize;
    (0..)
        .map(move |i| from + i * hop)
        .take_while(move |start| start + window <= signal.len())
        .map(move |start| {
            let centre = (start + window / 2) as f32 / SR;
            (centre, &signal[start..start + window])
        })
}

/// Autocorrelation pitch over sliding [`windows`]: (centre time, Hz).
pub fn windowed_pitch(
    signal: &[f32],
    from: f32,
    window: f32,
    min_hz: f32,
    max_hz: f32,
) -> Vec<(f32, f32)> {
    windows(signal, from, window)
        .filter_map(|(time, window)| Some((time, estimate_pitch(window, SR, min_hz, max_hz)?)))
        .collect()
}

/// Whole-hertz frequencies spaced `per_octave` to an octave from `low` to `high`, so each one sits
/// exactly on a bin of a one-second spectrum.
pub fn log_frequencies(low: f32, high: f32, per_octave: f32) -> Vec<f32> {
    let steps = ((high / low).log2() * per_octave).ceil() as usize;
    let mut frequencies: Vec<f32> = (0..=steps)
        .map(|i| (low * 2f32.powf(i as f32 / per_octave)).min(high).round())
        .collect();
    frequencies.dedup();
    frequencies
}

/// Steady-state gain in dB at each frequency of a linear process: a sine runs through a fresh
/// `process` for 1.5 s and the last second's spectrum is read at the sine's frequency.
pub fn frequency_response(
    frequencies: &[f32],
    mut process: impl FnMut(&mut [f32]),
) -> Vec<(f32, f32)> {
    const AMPLITUDE: f32 = 0.5;
    let settle = SR as usize / 2;
    let measured = SR as usize;
    frequencies
        .iter()
        .map(|&hz| {
            let mut signal = sine(hz, AMPLITUDE, settle + measured, SR);
            process(&mut signal);
            let spectrum = spectrum(&signal[settle..], SR);
            (hz, to_db(spectrum.magnitude_at(hz) / AMPLITUDE))
        })
        .collect()
}

/// Peak level of each `window` seconds, at the window's end.
pub fn levels(signal: &[f32], window: f32) -> Vec<(f32, f32)> {
    let size = (window * SR) as usize;
    signal
        .chunks(size)
        .enumerate()
        .map(|(i, chunk)| ((i + 1) as f32 * window, peak(chunk)))
        .collect()
}

/// The spectrum in dB against `reference` reduced to `columns` points, keeping the peak of
/// each column, and no lower than `floor` dB.
pub fn peak_hold(
    spectrum: &Spectrum,
    columns: usize,
    reference: f32,
    floor: f32,
) -> Vec<(f32, f32)> {
    let bins = spectrum.magnitudes.len();
    (0..columns)
        .map(|column| {
            let (start, end) = (
                column * bins / columns,
                ((column + 1) * bins / columns).max(1),
            );
            let strongest = peak(&spectrum.magnitudes[start..end]);
            let hz = (start + end) as f32 / 2.0 * spectrum.bin_hz;
            (hz, to_db(strongest / reference).max(floor))
        })
        .collect()
}

/// `steps + 1` frequencies spaced evenly on a log scale from 20 Hz to 20 kHz.
pub fn log_sweep(steps: usize) -> impl Iterator<Item = f32> {
    (0..=steps).map(move |i| 20.0 * 1_000f32.powf(i as f32 / steps as f32))
}

/// The samples of `signal` as (index, value) points.
pub fn indexed(signal: &[f32]) -> Vec<(f32, f32)> {
    signal
        .iter()
        .enumerate()
        .map(|(i, &s)| (i as f32, s))
        .collect()
}

/// `length` seconds of `signal` from `start` seconds, cut short where the signal ends.
pub fn window(signal: &[f32], start: f32, length: f32) -> &[f32] {
    let start = ((start * SR) as usize).min(signal.len());
    let end = (start + (length * SR) as usize).min(signal.len());
    &signal[start..end]
}

/// The magnitude of the component at `hz`, by a Hann-windowed DFT at that frequency: a sine of
/// amplitude 1 reads 1.
pub fn magnitude_at(signal: &[f32], hz: f64) -> f64 {
    let n = signal.len();
    let omega = std::f64::consts::TAU * hz / SR as f64;
    let (mut re, mut im, mut weights) = (0.0f64, 0.0f64, 0.0f64);
    for (i, &x) in signal.iter().enumerate() {
        let w = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n as f64).cos();
        let phase = omega * i as f64;
        re += w * x as f64 * phase.cos();
        im -= w * x as f64 * phase.sin();
        weights += w;
    }
    2.0 * (re * re + im * im).sqrt() / weights
}

/// Levels of harmonics 1..=`count` of `f0` in dB re the strongest, floored at -60 dB.
pub fn harmonic_levels(signal: &[f32], f0: f32, count: usize) -> Vec<(f32, f32)> {
    let levels: Vec<f32> = (1..=count)
        .map(|n| magnitude_at(signal, (n as f32 * f0) as f64) as f32)
        .collect();
    let top = levels.iter().copied().fold(1e-9, f32::max);
    levels
        .iter()
        .enumerate()
        .map(|(i, &level)| ((i + 1) as f32, to_db(level / top).max(-60.0)))
        .collect()
}

/// Rising zero crossings, interpolated, in samples.
pub fn crossings(signal: &[f32]) -> Vec<f64> {
    signal
        .windows(2)
        .enumerate()
        .filter(|(_, pair)| pair[0] < 0.0 && pair[1] >= 0.0)
        .map(|(i, pair)| i as f64 + (pair[0] / (pair[0] - pair[1])) as f64)
        .collect()
}

/// The least-squares slope of `points`.
pub fn slope(points: &[(f32, f32)]) -> f32 {
    let n = points.len() as f32;
    let (mx, my) = points
        .iter()
        .fold((0.0, 0.0), |(x, y), &(px, py)| (x + px / n, y + py / n));
    let (num, den) = points.iter().fold((0.0, 0.0), |(num, den), &(x, y)| {
        (num + (x - mx) * (y - my), den + (x - mx) * (x - mx))
    });
    num / den
}

//! Octave-down copies of a PCM wave, so a note far above the root reads a table with fewer
//! samples per cycle instead of skipping samples and aliasing. A note steps through its level
//! at between 0.6 and 1.2 samples per output sample, and changes level as its pitch moves.
//!
//! Each level is the one above low-passed by a 95-tap Blackman-windowed sinc (flat to 0.16
//! cycles per input sample, -6 dB at 0.2, about -74 dB from 0.245) and decimated by two, so it
//! holds content up to about 0.4 of its own rate. Loops are filtered circularly, so their seam
//! stays smooth at every level.

use std::f64::consts::PI;

/// The deepest level: a step through the full-rate table of up to 256 samples stays clean.
pub(crate) const MAX_LEVEL: usize = 8;
/// Table lengths are padded to a multiple of this, so every level halves exactly.
pub(crate) const LENGTH_QUANTUM: usize = 1 << MAX_LEVEL;

const TAPS: usize = 95;
/// Cutoff in cycles per input sample (Nyquist is 0.5; the decimated Nyquist 0.25).
const CUTOFF: f64 = 0.2;

/// The largest step allowed through the full-rate table, whose content ends near 16 kHz of
/// 48: up to 1.25 it still stays below the output Nyquist frequency.
const LEVEL_0_STEP: f64 = 1.25;
/// The filtered levels are flat to 0.4 of their rate and falling steeply above: at a step of
/// 1.2 their content reaches the output Nyquist frequency.
const LEVEL_STEP: f64 = 1.2;

/// All levels of a wave, the full-rate one (padded with silence, or as is for a loop) first.
pub(crate) fn levels(mut samples: Vec<f32>, looped: bool) -> Vec<Vec<f32>> {
    if !looped {
        let padded = samples.len().div_ceil(LENGTH_QUANTUM).max(1) * LENGTH_QUANTUM;
        samples.resize(padded, 0.0);
    }
    debug_assert_eq!(samples.len() % LENGTH_QUANTUM, 0);
    let kernel = kernel();
    let mut levels = vec![samples];
    for _ in 0..MAX_LEVEL {
        let above = levels.last().map(Vec::as_slice).unwrap_or_default();
        levels.push(decimate(above, &kernel, looped));
    }
    levels
}

/// The level for a note that steps `step` samples per output sample through the full-rate
/// table.
pub(crate) fn level_for(step: f64) -> usize {
    let mut level = 0;
    let mut scaled = step.abs();
    while level < MAX_LEVEL && scaled > if level == 0 { LEVEL_0_STEP } else { LEVEL_STEP } {
        level += 1;
        scaled = step.abs() / (1u32 << level) as f64;
    }
    level
}

/// The level for `step` coming from `current`: higher at once if the step needs it, lower only
/// once the step has fallen 15 % below the lower level's limit, so a pitch hovering at a
/// boundary does not flip between levels.
pub(crate) fn level_with_hysteresis(current: usize, step: f64) -> usize {
    let needed = level_for(step);
    if needed >= current {
        needed
    } else {
        level_for(step * 1.15).max(needed)
    }
}

/// A Blackman-windowed sinc low-pass with unity gain at DC.
fn kernel() -> Vec<f64> {
    let centre = (TAPS - 1) as f64 / 2.0;
    let mut taps: Vec<f64> = (0..TAPS)
        .map(|i| {
            let x = i as f64 - centre;
            let sinc = if x == 0.0 {
                2.0 * CUTOFF
            } else {
                (2.0 * PI * CUTOFF * x).sin() / (PI * x)
            };
            let phase = 2.0 * PI * i as f64 / (TAPS - 1) as f64;
            let window = 0.42 - 0.5 * phase.cos() + 0.08 * (2.0 * phase).cos();
            sinc * window
        })
        .collect();
    let sum: f64 = taps.iter().sum();
    taps.iter_mut().for_each(|tap| *tap /= sum);
    taps
}

/// Every other sample of `input` low-passed by `kernel`, centred so that output sample `j`
/// lines up with input sample `2j`.
fn decimate(input: &[f32], kernel: &[f64], looped: bool) -> Vec<f32> {
    let len = input.len() as i64;
    let centre = (kernel.len() / 2) as i64;
    (0..input.len() / 2)
        .map(|j| {
            let start = 2 * j as i64 - centre;
            let sum: f64 = kernel
                .iter()
                .enumerate()
                .map(|(i, &tap)| {
                    let index = start + i as i64;
                    let sample = if looped {
                        input[index.rem_euclid(len) as usize]
                    } else if (0..len).contains(&index) {
                        input[index as usize]
                    } else {
                        0.0
                    };
                    tap * sample as f64
                })
                .sum();
            sum as f32
        })
        .collect()
}

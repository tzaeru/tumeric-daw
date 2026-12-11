//! Band-limited reading between samples: a 16-tap Kaiser-windowed sinc, precomputed at 1024
//! fractional positions. The PCM player reads its tables with it, and Vintage moves between the
//! host's rate and its internal rate with it.
//!
//! Content up to about 0.4 of the rate being read passes, and its images from 0.6 are rejected
//! by about 50 dB; a short polynomial would leave those images just above the Nyquist
//! frequency, where they fold back. At whole positions the kernel is a single tap of 1, so
//! reading there returns the sample exactly.

use std::f64::consts::PI;
use std::sync::OnceLock;

const TAPS: usize = 16;
/// How many samples past the reading position the kernel reaches.
pub(crate) const LOOKAHEAD: usize = TAPS / 2;
/// The tap that lines up with the integer sample left of the reading position.
const CENTRE: i64 = TAPS as i64 / 2 - 1;
const PHASES: usize = 1024;
/// Kaiser window shape: about 50 dB of stopband for this length.
const BETA: f64 = 5.0;

pub(crate) struct Interpolator {
    /// `kernels[p]` weights the samples around a position `p / PHASES` past an integer.
    kernels: Vec<[f32; TAPS]>,
}

impl std::fmt::Debug for Interpolator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Interpolator({TAPS} taps, {PHASES} phases)")
    }
}

/// The kernels every synth shares, computed on first use. Call it outside the audio thread
/// first (`Synth::new` does).
pub(crate) fn shared() -> &'static Interpolator {
    static SHARED: OnceLock<Interpolator> = OnceLock::new();
    SHARED.get_or_init(Interpolator::new)
}

impl Interpolator {
    fn new() -> Self {
        let kernels = (0..PHASES)
            .map(|phase| {
                let fraction = phase as f64 / PHASES as f64;
                let mut taps = [0.0f64; TAPS];
                for (i, tap) in taps.iter_mut().enumerate() {
                    let x = i as f64 - CENTRE as f64 - fraction;
                    *tap = sinc(x) * kaiser(x / (TAPS as f64 / 2.0));
                }
                if phase == 0 {
                    // Exactly the sample itself, not a sum of near-zero taps around it.
                    return std::array::from_fn(|i| if i as i64 == CENTRE { 1.0 } else { 0.0 });
                }
                // Unity gain at DC for every phase, so slow content keeps its level.
                let sum: f64 = taps.iter().sum();
                taps.map(|tap| (tap / sum) as f32)
            })
            .collect();
        Self { kernels }
    }

    /// The value at fractional `index` into `samples`. A loop wraps around; a transient reads
    /// zeros past either end.
    #[inline]
    pub fn read(&self, samples: &[f32], index: f64, looped: bool) -> f32 {
        // Positions are never negative, so truncation is the floor (and no library call).
        let whole = index.max(0.0) as i64;
        let phase = (((index - whole as f64) * PHASES as f64) as usize).min(PHASES - 1);
        let kernel = &self.kernels[phase];
        let start = whole - CENTRE;
        let len = samples.len() as i64;
        if start >= 0 && start + TAPS as i64 <= len {
            let window = &samples[start as usize..start as usize + TAPS];
            return window.iter().zip(kernel).map(|(s, k)| s * k).sum();
        }
        kernel
            .iter()
            .enumerate()
            .map(|(i, k)| {
                let at = start + i as i64;
                let sample = if looped {
                    samples[at.rem_euclid(len) as usize]
                } else if (0..len).contains(&at) {
                    samples[at as usize]
                } else {
                    0.0
                };
                sample * k
            })
            .sum()
    }
}

fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-12 {
        1.0
    } else {
        (PI * x).sin() / (PI * x)
    }
}

/// The Kaiser window at `x` in -1..1 (zero outside).
fn kaiser(x: f64) -> f64 {
    if x.abs() >= 1.0 {
        return 0.0;
    }
    bessel_i0(BETA * (1.0 - x * x).sqrt()) / bessel_i0(BETA)
}

/// The modified Bessel function of order zero, by its power series.
fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    for k in 1..30 {
        term *= (x / (2.0 * k as f64)).powi(2);
        sum += term;
    }
    sum
}

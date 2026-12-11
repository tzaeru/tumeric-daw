//! Band-limited copies of a sample at a half, a quarter and an eighth of its rate, made off the
//! audio thread, so that playing it far above its own pitch does not alias.
//!
//! Reading faster than [`MAX_SPEED`] file frames per output sample would fold the top of the
//! sound back down below Nyquist. The reader then switches to the copy that brings its speed
//! back under that limit: the same Hermite read at the same cost, from material that has nothing
//! left above the copy's Nyquist. Each copy is the one before it through a half-band low-pass
//! (a Kaiser-windowed sinc, about 80 dB down from just past a quarter of the rate), keeping
//! every other frame. The copies take 7/8 of the sample's memory again, so the loader makes them
//! only for samples that some zone can play faster than [`MAX_SPEED`].

use crate::sample::Frames;

/// Copies at 1/2, 1/4 and 1/8 of the rate: clean up to twelve times the file's speed, which is
/// two octaves up even for a 96 kHz file at 48 kHz. Faster still, the last copy aliases.
pub const LEVELS: usize = 3;
/// Fastest read from a copy (or the file) before the next copy takes over. Between it and 2
/// only the very top of a copy's band can fold over, and it lands above 0.66 of the host's
/// Nyquist.
pub const MAX_SPEED: f64 = 1.5;
/// Kernel taps on each side of the centre that are not zero (the odd ones).
const SIDE_TAPS: usize = 24;
/// Kaiser window shape: about 80 dB of stopband.
const KAISER_BETA: f64 = 8.0;

/// The band-limited copies of `frames`, each half as long as the one before; fewer than
/// [`LEVELS`] when the sound is too short to halve again. Mono stays mono.
pub fn build(frames: &Frames) -> Vec<Frames> {
    match frames {
        Frames::Mono(samples) => build_lanes(samples).into_iter().map(Frames::Mono).collect(),
        Frames::Stereo(pairs) => build_lanes(pairs).into_iter().map(Frames::Stereo).collect(),
    }
}

fn build_lanes<T: Lane>(frames: &[T]) -> Vec<Vec<T>> {
    let kernel = half_band_kernel();
    let mut levels: Vec<Vec<T>> = Vec::with_capacity(LEVELS);
    for _ in 0..LEVELS {
        let source = levels.last().map_or(frames, Vec::as_slice);
        if source.len() < 2 {
            break;
        }
        levels.push(halve(source, &kernel));
    }
    levels
}

/// A frame of one or two channels, as far as filtering needs.
trait Lane: Copy + Default {
    fn scaled(self, factor: f32) -> Self;
    /// `self += tap * (a + b)`
    fn add_pair(&mut self, tap: f32, a: Self, b: Self);
}

impl Lane for f32 {
    fn scaled(self, factor: f32) -> Self {
        self * factor
    }
    fn add_pair(&mut self, tap: f32, a: Self, b: Self) {
        *self += tap * (a + b);
    }
}

impl Lane for [f32; 2] {
    fn scaled(self, factor: f32) -> Self {
        self.map(|s| s * factor)
    }
    fn add_pair(&mut self, tap: f32, a: Self, b: Self) {
        self[0] += tap * (a[0] + b[0]);
        self[1] += tap * (a[1] + b[1]);
    }
}

/// Which copy to read at `speed` file frames per output sample: 0 is the file itself, `k` the
/// copy at 1/2^k of its rate.
pub fn level_for(speed: f64, available: usize) -> usize {
    let mut level = 0;
    while level < available && speed.abs() > MAX_SPEED * (1u64 << level) as f64 {
        level += 1;
    }
    level
}

/// The odd taps `h[1], h[3], ...` of a half-band low-pass whose centre tap is 1/2 (every even
/// tap but the centre is zero), scaled so that the response at DC is exactly 1.
fn half_band_kernel() -> [f32; SIDE_TAPS] {
    let half_length = (2 * SIDE_TAPS) as f64;
    let mut taps = [0.0f64; SIDE_TAPS];
    for (i, tap) in taps.iter_mut().enumerate() {
        let m = (2 * i + 1) as f64;
        let sinc = (std::f64::consts::FRAC_PI_2 * m).sin() / (std::f64::consts::PI * m);
        let x = m / half_length;
        *tap = sinc * bessel_i0(KAISER_BETA * (1.0 - x * x).sqrt()) / bessel_i0(KAISER_BETA);
    }
    let side_sum: f64 = taps.iter().sum();
    taps.map(|tap| (tap * 0.25 / side_sum) as f32)
}

/// Low-pass and keep every other frame. The kernel is centred, so frame `j` of the result lines
/// up with frame `2j` of the source; sound beyond the ends counts as silence.
fn halve<T: Lane>(source: &[T], kernel: &[f32; SIDE_TAPS]) -> Vec<T> {
    let at = |index: isize| {
        usize::try_from(index)
            .ok()
            .and_then(|i| source.get(i))
            .copied()
            .unwrap_or_default()
    };
    (0..source.len().div_ceil(2))
        .map(|j| {
            let centre = 2 * j as isize;
            let mut out = source[2 * j].scaled(0.5);
            for (i, &tap) in kernel.iter().enumerate() {
                let m = (2 * i + 1) as isize;
                out.add_pair(tap, at(centre - m), at(centre + m));
            }
            out
        })
        .collect()
}

/// The modified Bessel function of the first kind, order 0, by its power series.
fn bessel_i0(x: f64) -> f64 {
    let quarter_square = x * x / 4.0;
    let mut term = 1.0;
    let mut sum = 1.0;
    for k in 1..50 {
        term *= quarter_square / (k * k) as f64;
        sum += term;
        if term < sum * 1e-12 {
            break;
        }
    }
    sum
}

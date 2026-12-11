//! The string's delay line, read at a fractional delay through third-order Lagrange
//! interpolation, which stays smooth while the delay moves (vibrato, bends, the damper).

/// The shortest fractional delay: the four taps sit at whole delays of at least one sample.
pub const MIN_DELAY: f32 = 2.0;

/// A circular buffer whose length is a power of two.
#[derive(Clone, Debug)]
pub struct DelayLine {
    buffer: Box<[f32]>,
    mask: usize,
    /// Where the next sample goes.
    write: usize,
}

impl DelayLine {
    /// Holds delays up to at least `longest` samples. Allocates.
    pub fn new(longest: usize) -> Self {
        let length = (longest + 8).next_power_of_two();
        Self {
            buffer: vec![0.0; length].into_boxed_slice(),
            mask: length - 1,
            write: 0,
        }
    }

    /// Its length in samples.
    pub fn len(&self) -> usize {
        self.buffer.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buffer.is_empty()
    }

    /// The longest fractional delay [`DelayLine::read`] can take.
    pub fn max_delay(&self) -> f32 {
        (self.buffer.len() - 4) as f32
    }

    #[inline]
    pub fn push(&mut self, sample: f32) {
        self.buffer[self.write] = sample;
        self.write = (self.write + 1) & self.mask;
    }

    /// As [`DelayLine::read`], with everything older than the newest `fresh` samples read as
    /// silence: a line that was not cleared for a new note, while the note fills it.
    pub fn read_fresh(&self, taps: &Lagrange, fresh: usize) -> f32 {
        let base = self.write.wrapping_sub(taps.first);
        let mut sum = 0.0;
        for (i, &weight) in taps.weights.iter().enumerate() {
            if taps.first + i <= fresh {
                sum += weight * self.buffer[base.wrapping_sub(i) & self.mask];
            }
        }
        sum
    }

    /// The oldest delay `taps` reads.
    pub fn reach(taps: &Lagrange) -> usize {
        taps.first + 3
    }

    #[inline]
    pub fn read(&self, taps: &Lagrange) -> f32 {
        let base = self.write.wrapping_sub(taps.first);
        let [h0, h1, h2, h3] = taps.weights;
        h0 * self.buffer[base & self.mask]
            + h1 * self.buffer[base.wrapping_sub(1) & self.mask]
            + h2 * self.buffer[base.wrapping_sub(2) & self.mask]
            + h3 * self.buffer[base.wrapping_sub(3) & self.mask]
    }
}

/// The weights of a centred four-tap Lagrange interpolator for one fractional delay: taps at
/// whole delays `first .. first + 3`, with the delay between the middle two.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lagrange {
    first: usize,
    weights: [f32; 4],
}

impl Lagrange {
    /// `delay` is clamped to at least [`MIN_DELAY`].
    pub fn new(delay: f32) -> Self {
        let delay = delay.max(MIN_DELAY);
        let first = delay as usize - 1;
        // The delay measured from the first tap, 1..2.
        let x = delay - first as f32;
        let (a, b, c, d) = (x, x - 1.0, x - 2.0, x - 3.0);
        // Multiplications only: this runs every sample while the delay moves.
        let (ab, cd) = (a * b, c * d);
        const SIXTH: f32 = 1.0 / 6.0;
        Self {
            first,
            weights: [-b * cd * SIXTH, a * cd * 0.5, -ab * d * 0.5, ab * c * SIXTH],
        }
    }

    /// Gain at `omega` radians per sample: 1 at whole delays, a little less in between.
    pub fn magnitude(&self, omega: f32) -> f32 {
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, &weight) in self.weights.iter().enumerate() {
            let phase = -(omega as f64) * (self.first + i) as f64;
            re += weight as f64 * phase.cos();
            im += weight as f64 * phase.sin();
        }
        (re * re + im * im).sqrt() as f32
    }
}

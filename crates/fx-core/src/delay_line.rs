//! A fractional delay line: push one sample at a time, read at any delay with 4-point Hermite
//! interpolation (smooth enough for modulated delays such as chorus and tape wobble).

/// Shortest readable delay in samples: Hermite needs one newer sample than the one read.
pub const MIN_DELAY: f32 = 2.0;

#[derive(Clone, Debug)]
pub struct DelayLine {
    buffer: Vec<f32>,
    mask: usize,
    /// Where the next sample goes.
    write: usize,
    /// Samples pushed since the line was made or cleared, up to its length. Writing starts
    /// at index 0 then, so only `buffer[..written]` can hold anything but zeros.
    written: usize,
}

impl DelayLine {
    /// Allocates room for delays up to `max_delay` samples. Not for the audio thread.
    pub fn new(max_delay: usize) -> Self {
        let size = (max_delay + 4).next_power_of_two();
        Self {
            buffer: vec![0.0; size],
            mask: size - 1,
            write: 0,
            written: 0,
        }
    }

    /// The longest delay [`read`](Self::read) can return, in samples.
    pub fn max_delay(&self) -> f32 {
        (self.buffer.len() - 3) as f32
    }

    /// Silences the line. Costs only what was pushed since it was made or last cleared: hosts
    /// reset plugins on the audio thread when they start processing, and a line seconds long
    /// is megabytes to zero.
    pub fn clear(&mut self) {
        self.buffer[..self.written].fill(0.0);
        self.write = 0;
        self.written = 0;
    }

    /// Appends the newest sample.
    #[inline]
    pub fn push(&mut self, x: f32) {
        self.buffer[self.write] = x;
        self.write = (self.write + 1) & self.mask;
        self.written = (self.written + 1).min(self.buffer.len());
    }

    /// The sample pushed `delay` pushes ago, without interpolation: what [`read`](Self::read)
    /// returns for a whole delay. Wraps around past the buffer's length instead of clamping.
    #[inline]
    pub fn at(&self, delay: usize) -> f32 {
        self.buffer[self.write.wrapping_sub(delay) & self.mask]
    }

    /// The signal `delay` samples ago, counted from the sample about to be pushed: call it before
    /// [`push`](Self::push) for this sample, so a delay of `n` repeats a sample `n` pushes later.
    /// Clamped to `MIN_DELAY..=max_delay()` (NaN reads the shortest delay).
    #[inline]
    pub fn read(&self, delay: f32) -> f32 {
        let delay = delay.max(MIN_DELAY).min(self.max_delay());
        let whole = delay as usize;
        let t = delay - whole as f32;
        let newer = self.at(whole - 1);
        let y0 = self.at(whole);
        let y1 = self.at(whole + 1);
        let older = self.at(whole + 2);
        let c1 = 0.5 * (y1 - newer);
        let c2 = newer - 2.5 * y0 + 2.0 * y1 - 0.5 * older;
        let c3 = 0.5 * (older - newer) + 1.5 * (y0 - y1);
        ((c3 * t + c2) * t + c1) * t + y0
    }
}

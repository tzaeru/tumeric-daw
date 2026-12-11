//! Live views: what the audio thread records for an editor to draw as it happens.
//!
//! An effect with a live view ([`Effect::LIVE_VIEW`](super::Effect::LIVE_VIEW)) is read every
//! [`PERIOD_MS`] on the audio thread through [`Effect::probe`](super::Effect::probe): two
//! numbers, whatever the effect wants to show (the Ducker: its key level and its dip). The
//! readings go into a [`History`], the last [`POINTS`] of them, which the editor reads without
//! locking and draws through [`Effect::draw_live`](super::Effect::draw_live).

use std::sync::atomic::{AtomicU64, Ordering};

/// Time between two readings.
pub const PERIOD_MS: f32 = 5.0;
/// Readings a history keeps: 2.56 s.
pub const POINTS: usize = 512;

/// The last [`POINTS`] readings of two values, written by one thread (the audio thread) and
/// read by any. Each reading is one atomic word, so a reader never sees half of one.
pub struct History {
    points: [AtomicU64; POINTS],
    /// How many readings have been pushed in all; the next goes to `written % POINTS`.
    written: AtomicU64,
}

impl Default for History {
    fn default() -> Self {
        Self {
            points: std::array::from_fn(|_| AtomicU64::new(0)),
            written: AtomicU64::new(0),
        }
    }
}

impl History {
    /// Appends a reading, dropping the oldest. Never allocates, locks or waits. Call it from one
    /// thread at a time.
    pub fn push(&self, point: [f32; 2]) {
        let written = self.written.load(Ordering::Relaxed);
        let packed = (u64::from(point[0].to_bits()) << 32) | u64::from(point[1].to_bits());
        self.points[(written % POINTS as u64) as usize].store(packed, Ordering::Relaxed);
        self.written.store(written + 1, Ordering::Release);
    }

    /// The readings, oldest first: [`POINTS`] of them once that many have been pushed. A reading
    /// pushed meanwhile may stand in for the oldest one, which a display does not mind.
    pub fn points(&self) -> Vec<[f32; 2]> {
        let written = self.written.load(Ordering::Acquire);
        let count = written.min(POINTS as u64);
        (written - count..written)
            .map(|n| {
                let packed = self.points[(n % POINTS as u64) as usize].load(Ordering::Relaxed);
                [
                    f32::from_bits((packed >> 32) as u32),
                    f32::from_bits(packed as u32),
                ]
            })
            .collect()
    }
}

/// Counts processed frames on the audio thread and says when the next reading is due.
pub struct Clock {
    period: usize,
    until_reading: usize,
}

impl Clock {
    pub fn new(sample_rate: f32) -> Self {
        let period = (PERIOD_MS / 1000.0 * sample_rate).round().max(1.0) as usize;
        Self {
            period,
            until_reading: period,
        }
    }

    /// How many of `frames` to process before the next reading.
    pub fn frames_before_reading(&self, frames: usize) -> usize {
        self.until_reading.min(frames)
    }

    /// Counts `frames` just processed, at most [`frames_before_reading`]; true when a
    /// reading is due now.
    ///
    /// [`frames_before_reading`]: Self::frames_before_reading
    pub fn advance(&mut self, frames: usize) -> bool {
        self.until_reading = self.until_reading.saturating_sub(frames);
        if self.until_reading == 0 {
            self.until_reading = self.period;
            true
        } else {
            false
        }
    }
}

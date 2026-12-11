//! Normalize: flattens each window of samples, either around its peak or to its first sample.

use crate::history::History;
use crate::{BREADTH_RANGE, LATENCY, MAX_BREADTH, blend};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NormalizeMode {
    /// Keep each window's largest-magnitude sample and pull the rest toward its quietest one.
    #[default]
    PeakKeep,
    /// Sample-and-hold: every sample moves toward the window's first sample.
    Hold,
}

/// Cuts the delayed stream into consecutive windows. One clock serves every channel, so window
/// boundaries line up across channels.
///
/// A fractional breadth alternates between the two nearest whole lengths so the average length
/// matches it, which keeps sweeps smooth.
#[derive(Clone, Debug)]
pub(crate) struct WindowClock {
    len: usize,
    elapsed: usize,
    carry: f32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Tick {
    /// Frame index inside the current window.
    pub position: usize,
    /// Length of the window starting on this frame, if one does.
    pub new_window: Option<usize>,
}

impl WindowClock {
    pub fn new() -> Self {
        // The first window covers the frames still inside the zero-filled delay, so real input
        // starts a fresh window exactly when it reaches the output.
        Self {
            len: LATENCY,
            elapsed: 0,
            carry: 0.0,
        }
    }

    pub fn tick(&mut self, breadth: f32) -> Tick {
        let mut new_window = None;
        if self.elapsed >= self.len {
            let exact = self.carry + BREADTH_RANGE.clamp(breadth);
            self.len = (exact as usize).clamp(1, MAX_BREADTH);
            self.carry = (exact - self.len as f32).clamp(0.0, 1.0);
            self.elapsed = 0;
            new_window = Some(self.len);
        }
        let position = self.elapsed;
        self.elapsed += 1;
        Tick {
            position,
            new_window,
        }
    }
}

/// What one channel's current window needs to know, measured once when the window starts.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Window {
    peak_position: usize,
    /// The sample with the smallest magnitude, sign included.
    baseline: f32,
    /// The window's first sample.
    first: f32,
}

impl Window {
    /// Measures the window of `len` frames whose first frame is `LATENCY` frames old.
    pub fn measure(history: &History, len: usize) -> Self {
        let mut window = Self {
            first: history.get(LATENCY),
            ..Self::default()
        };
        let mut peak = f32::NEG_INFINITY;
        let mut quietest = f32::INFINITY;
        for position in 0..len.min(LATENCY + 1) {
            let sample = history.get(LATENCY - position);
            let magnitude = sample.abs();
            if magnitude > peak {
                peak = magnitude;
                window.peak_position = position;
            }
            if magnitude < quietest {
                quietest = magnitude;
                window.baseline = sample;
            }
        }
        window
    }

    /// Moves `sample`, found at `position` in this window, toward the mode's target.
    pub fn apply(&self, mode: NormalizeMode, sample: f32, position: usize, strength: f32) -> f32 {
        let target = match mode {
            NormalizeMode::PeakKeep if position == self.peak_position => return sample,
            NormalizeMode::PeakKeep => self.baseline,
            NormalizeMode::Hold => self.first,
        };
        blend(sample, target, strength)
    }
}

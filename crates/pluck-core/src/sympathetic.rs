//! Sympathetic strings: open strings that are never played, fed lightly from the bridge (the
//! sum of the voices), so they ring along with notes that share their partials.
//!
//! The bank is skipped entirely while its amount is zero, and goes idle (no work done; its
//! strings start from silence when it wakes) once nothing comes in and it has rung out.

use crate::patch::{SympatheticPatch, SympatheticSet};
use crate::waveguide::{StringShape, StringTuning, Waveguide};

pub const MAX_STRINGS: usize = 12;
/// The root's string sits in the octave from C3.
const ROOT_KEY: u8 = 48;
/// How loud the bank is at amount 1: a steady partial at an open string's pitch sets it
/// ringing at this share of the partial's level.
const OUTPUT_GAIN: f32 = 0.15;
const SHAPE: StringShape = StringShape {
    decay: 5.0,
    damping: 0.45,
    stiffness: 0.0,
    release: 5.0,
    highest_bend: 1.0,
};
/// The strings are spread across the stereo field this far either side.
const SPREAD: f32 = 0.6;
/// Below this the bank counts as rung out.
const SILENT: f32 = 1e-7;
/// Retuning fades the bank out over this long first.
const FADE_SECONDS: f32 = 0.01;

pub struct Sympathetic {
    sample_rate: f32,
    strings: Vec<Waveguide>,
    pans: [[f32; 2]; MAX_STRINGS],
    /// Each string's share of the bridge: its loop's loss per period, `1 − g`, so that every
    /// string resonates to the same level whatever its pitch (a loop's gain at its own
    /// frequency is `1 / (1 − g)`).
    feeds: [f32; MAX_STRINGS],
    count: usize,
    tuned: Option<(u8, SympatheticSet)>,
    /// While retuning: the fade's gain, falling to zero.
    fade: f32,
    idle: bool,
    /// The loudest output in the current check period, and samples left in it.
    loudest: f32,
    heard_input: bool,
    check_left: usize,
    check_length: usize,
}

impl Sympathetic {
    /// Allocates the strings.
    pub fn new(sample_rate: f32) -> Self {
        let longest = sample_rate / crate::key_hz(ROOT_KEY as f32) + 8.0;
        Self {
            sample_rate,
            strings: (0..MAX_STRINGS).map(|_| Waveguide::new(longest)).collect(),
            pans: [[1.0; 2]; MAX_STRINGS],
            feeds: [0.0; MAX_STRINGS],
            count: 0,
            tuned: None,
            fade: 1.0,
            idle: true,
            loudest: 0.0,
            heard_input: false,
            check_left: 0,
            // Longer than the lowest string's period.
            check_length: longest as usize + 64,
        }
    }

    /// The frequencies of the strings for `patch`.
    pub fn frequencies(patch: &SympatheticPatch) -> impl Iterator<Item = f32> {
        let root = ROOT_KEY + patch.root.min(11);
        patch
            .set
            .intervals()
            .iter()
            .take(MAX_STRINGS)
            .map(move |&interval| crate::key_hz((root + interval) as f32))
    }

    pub fn is_idle(&self) -> bool {
        self.idle
    }

    /// Silences every string: the bank goes idle, and its strings start from silence when it wakes.
    pub fn reset(&mut self) {
        self.tuned = None;
        self.idle = true;
        self.fade = 1.0;
    }

    /// Adds the bank's output for `bridge` (mono) to `out` at `gains`, sample by sample. With
    /// the gains at zero, or nothing coming in, an idle bank does nothing.
    pub fn process(
        &mut self,
        patch: &SympatheticPatch,
        bridge: &[f32],
        gains: &[f32],
        out: &mut [[f32; 2]],
    ) {
        let wanted = (patch.root, patch.set);
        let silent_input = bridge.iter().all(|&x| x == 0.0);
        let muted = gains.iter().all(|&g| g == 0.0);
        if self.idle {
            if silent_input || muted {
                return;
            }
            if self.tuned != Some(wanted) {
                self.tune(patch);
            }
            self.wake();
        }
        let fade_step = 1.0 / (FADE_SECONDS * self.sample_rate);
        let retuning = self.tuned != Some(wanted);
        for ((&x, &gain), frame) in bridge.iter().zip(gains).zip(out.iter_mut()) {
            if retuning {
                self.fade = (self.fade - fade_step).max(0.0);
            }
            let mut sum = [0.0f32; 2];
            let strings = self.strings[..self.count]
                .iter_mut()
                .zip(&self.pans)
                .zip(&self.feeds);
            for ((string, pan), feed) in strings {
                let y = string.process(x * feed, 1.0);
                sum[0] += pan[0] * y;
                sum[1] += pan[1] * y;
            }
            let gain = gain * OUTPUT_GAIN * self.fade;
            frame[0] += gain * sum[0];
            frame[1] += gain * sum[1];
            self.loudest = self.loudest.max(sum[0].abs()).max(sum[1].abs());
        }
        self.heard_input |= !silent_input;
        if retuning && self.fade == 0.0 {
            self.tune(patch);
            self.wake();
            return;
        }
        self.check_left = self.check_left.saturating_sub(bridge.len());
        if self.check_left == 0 {
            // Rung out with nothing coming in, or switched off and faded: stop until needed.
            if (!self.heard_input && self.loudest < SILENT) || muted {
                self.idle = true;
                // Cleared when it wakes.
                self.tuned = None;
            }
            self.loudest = 0.0;
            self.heard_input = false;
            self.check_left = self.check_length;
        }
    }

    fn tune(&mut self, patch: &SympatheticPatch) {
        let mut count = 0;
        for (i, frequency) in Self::frequencies(patch).enumerate() {
            let longest = self.strings[i].longest();
            let tuning = StringTuning::new(frequency, &SHAPE, self.sample_rate, longest);
            self.strings[i].start(&tuning, 1.0);
            self.feeds[i] = 1.0 - 10f32.powf(-3.0 / (frequency * SHAPE.decay));
            count += 1;
        }
        self.count = count;
        for (i, pan) in self.pans[..count].iter_mut().enumerate() {
            // Alternate sides, further out going up.
            let side = if i % 2 == 0 { -1.0 } else { 1.0 };
            let position = side * SPREAD * (0.3 + 0.7 * i as f32 / count.max(1) as f32);
            *pan = fx_core::tremolo::pan_gains(position);
        }
        self.tuned = Some((patch.root, patch.set));
    }

    fn wake(&mut self) {
        self.idle = false;
        self.fade = 1.0;
        self.loudest = 0.0;
        self.heard_input = false;
        self.check_left = self.check_length;
    }
}

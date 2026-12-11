//! A Schroeder allpass on a delay line: leaves the spectrum flat but smears a click into a
//! train of echoes, the building block of reverb diffusion.

use crate::delay_line::DelayLine;
use crate::effect::flush_denormal;

#[derive(Clone, Debug)]
pub struct Allpass {
    line: DelayLine,
}

impl Allpass {
    /// Allocates room for delays up to `max_delay` samples. Not for the audio thread.
    pub fn new(max_delay: usize) -> Self {
        Self {
            line: DelayLine::new(max_delay),
        }
    }

    /// One sample through the allpass of `delay` samples and feedback `gain` (|gain| < 1). What
    /// it stores is flushed, so a dying tail never turns denormal.
    #[inline]
    pub fn process(&mut self, x: f32, delay: f32, gain: f32) -> f32 {
        let delayed = self.line.read(delay);
        let stored = x + gain * delayed;
        self.line.push(flush_denormal(stored));
        delayed - gain * stored
    }

    /// [`process`](Self::process) with `word` applied to the stored value and the output, for
    /// fixed-point emulation.
    #[inline]
    pub fn process_with(
        &mut self,
        x: f32,
        delay: f32,
        gain: f32,
        word: impl Fn(f32) -> f32,
    ) -> f32 {
        let delayed = self.line.read(delay);
        let stored = word(x + gain * delayed);
        self.line.push(stored);
        word(delayed - gain * stored)
    }

    /// Silences the allpass; costs only what was pushed since the last clear.
    pub fn clear(&mut self) {
        self.line.clear();
    }
}

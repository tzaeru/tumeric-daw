//! The oscillator: a saw, or the square the original makes from it, with PolyBLEP corners. It
//! runs at the oversampled rate, which leaves little for the corners to alias.

use crate::patch::Waveform;

#[derive(Clone, Copy, Debug, Default)]
pub struct Oscillator {
    phase: f32,
}

impl Oscillator {
    /// The next sample. `increment` is cycles per sample and `width` the part of the square's cycle
    /// that is high.
    #[inline]
    pub fn next(&mut self, waveform: Waveform, increment: f32, width: f32) -> f32 {
        self.phase += increment;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        match waveform {
            Waveform::Saw => 1.0 - 2.0 * self.phase + corner(self.phase, increment),
            Waveform::Square => {
                let mut fall = self.phase - width;
                if fall < 0.0 {
                    fall += 1.0;
                }
                let level = if self.phase < width { 1.0 } else { -1.0 };
                level + corner(self.phase, increment) - corner(fall, increment)
            }
        }
    }
}

/// What rounds a rise of 2 at `phase` 0 over the two samples around it.
#[inline]
fn corner(phase: f32, increment: f32) -> f32 {
    if phase < increment {
        let t = phase / increment;
        t + t - t * t - 1.0
    } else if phase > 1.0 - increment {
        let t = (phase - 1.0) / increment;
        t * t + t + t + 1.0
    } else {
        0.0
    }
}

/// The square's width on `key`: wide on low notes and narrower going up, as the original's
/// shaping circuit makes it.
pub fn square_width(key: f32) -> f32 {
    (0.5 + (60.0 - key) * 0.005).clamp(0.45, 0.68)
}

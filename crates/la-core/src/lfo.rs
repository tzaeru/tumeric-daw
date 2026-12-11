//! The LFO: one sine per voice, restarted with each note and faded in over the delay time.
//!
//! The sine is a point turning on the unit circle by a fixed angle per sample, which costs four
//! multiplications instead of a `sin` per voice and sample, and keeps its phase when the rate
//! changes.

#[derive(Clone, Copy, Debug)]
pub(crate) struct Lfo {
    sin: f64,
    cos: f64,
    /// Samples since the note started.
    age: u32,
}

impl Lfo {
    pub const STILL: Self = Self {
        sin: 0.0,
        cos: 1.0,
        age: 0,
    };

    pub fn restart(&mut self) {
        *self = Self::STILL;
    }

    /// The value this sample, -1..1, rising from 0 at the start of a cycle and scaled by the
    /// fade-in; then turns by `rotation`, the (sin, cos) of the angle per sample.
    pub fn next(&mut self, rotation: (f64, f64), fade_samples: f32) -> f32 {
        let fade = if fade_samples > 0.0 {
            (self.age as f32 / fade_samples).min(1.0)
        } else {
            1.0
        };
        let value = self.sin as f32 * fade;
        let (sin, cos) = rotation;
        (self.sin, self.cos) = (
            self.sin * cos + self.cos * sin,
            self.cos * cos - self.sin * sin,
        );
        // Rounding would let the radius drift over hours; a first-order correction holds it.
        let correction = 1.5 - 0.5 * (self.sin * self.sin + self.cos * self.cos);
        self.sin *= correction;
        self.cos *= correction;
        self.age = self.age.saturating_add(1);
        value
    }
}

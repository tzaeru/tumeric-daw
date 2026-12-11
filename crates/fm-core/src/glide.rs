//! Portamento: the pitch slides from one key to the next in a set time.

/// Constant-time portamento in semitones.
#[derive(Clone, Copy, Debug, Default)]
pub struct Glide {
    current: f32,
    target: f32,
    step: f32,
    remaining: u32,
}

impl Glide {
    pub fn snap(&mut self, key: u8) {
        *self = Self {
            current: key as f32,
            target: key as f32,
            step: 0.0,
            remaining: 0,
        };
    }

    /// Glides from wherever the pitch is now to `key` in `samples` (at once if under one).
    pub fn to(&mut self, key: u8, samples: f32) {
        if samples < 1.0 {
            self.snap(key);
            return;
        }
        self.target = key as f32;
        self.remaining = samples.round() as u32;
        self.step = (self.target - self.current) / self.remaining as f32;
    }

    /// The pitch in semitones.
    pub fn current(&self) -> f32 {
        self.current
    }

    /// The pitch in semitones while gliding, `None` once it has arrived.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Option<f32> {
        if self.remaining == 0 {
            return None;
        }
        self.remaining -= 1;
        self.current = if self.remaining == 0 {
            self.target
        } else {
            self.current + self.step
        };
        Some(self.current)
    }
}

//! The ranges of the settings, shared by the patch and the plugin's parameters.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    pub min: f32,
    pub max: f32,
}

impl Range {
    pub const fn new(min: f32, max: f32) -> Self {
        Self { min, max }
    }

    /// `value` within the range; its lower end for NaN.
    pub fn clamp(&self, value: f32) -> f32 {
        if value.is_nan() {
            self.min
        } else {
            value.clamp(self.min, self.max)
        }
    }
}

pub const UNIT: Range = Range::new(0.0, 1.0);
/// A depth that adds to a 0..1 knob, either way.
pub const DEPTH: Range = Range::new(-1.0, 1.0);

pub const TUNING_SEMITONES: Range = Range::new(-12.0, 12.0);
/// The original's knob covers about 300 Hz to 2.4 kHz of this.
pub const CUTOFF_HZ: Range = Range::new(60.0, 8_000.0);
/// The original's knob covers 0.2 s to 2 s of this.
pub const DECAY_SECONDS: Range = Range::new(0.03, 3.0);
pub const SLIDE_SECONDS: Range = Range::new(0.01, 0.5);

pub const FOLLOW_CUTOFF: Range = Range::new(-1.0, 2.0);
/// Resonance per octave.
pub const FOLLOW_RESONANCE: Range = Range::new(-0.5, 0.5);
pub const FOLLOW_VELOCITY_OCTAVES: Range = Range::new(-3.0, 3.0);
/// The key the follow settings leave alone: C3.
pub const FOLLOW_CENTRE: f32 = 48.0;
/// The velocity Follow's velocity setting leaves alone: Music Maker's default.
pub const VELOCITY_CENTRE: f32 = 0.8;

pub const MOTION_BEATS: Range = Range::new(0.125, 256.0);
pub const MOTION_OCTAVES: Range = Range::new(-5.0, 5.0);

pub const MAX_MUTATE_BARS: u32 = 16;
pub const MAX_SEED: u32 = 99;

pub const TONE_HZ: Range = Range::new(800.0, 18_000.0);
pub const BEND_SEMITONES: f32 = 2.0;

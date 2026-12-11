//! Parameter ranges shared by the DSP and the plugin. `Synth::set_patch` clamps into these.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    pub min: f32,
    pub max: f32,
}

impl Range {
    pub const fn new(min: f32, max: f32) -> Self {
        Self { min, max }
    }

    /// Clamps into the range. NaN becomes `min`.
    pub fn clamp(self, value: f32) -> f32 {
        if value.is_nan() {
            self.min
        } else {
            value.max(self.min).min(self.max)
        }
    }
}

/// Knobs that run from nothing to full.
pub const UNIT: Range = Range::new(0.0, 1.0);
/// Knobs with a neutral middle: gender, depth, age and inflection.
pub const BIPOLAR: Range = Range::new(-1.0, 1.0);

// Character
/// How strongly the mood colours the voice; above 1 it is exaggerated.
pub const MOOD_AMOUNT: Range = Range::new(0.0, 1.5);

// Source
/// Semitones added to the speaking pitch.
pub const PITCH_SEMITONES: Range = Range::new(-24.0, 24.0);

// Speech
/// Speaking rate as a multiple of the normal one.
pub const SPEED: Range = Range::new(0.4, 2.5);
/// How far the pitch moves with the intonation: 0 is a monotone, 1 natural, 2 theatrical.
pub const EXPRESSION: Range = Range::new(0.0, 2.0);

// Pitch
pub const BEND_SEMITONES: Range = Range::new(0.0, 12.0);
pub const VIBRATO_CENTS: Range = Range::new(0.0, 100.0);
pub const VIBRATO_HZ: Range = Range::new(3.0, 9.0);
pub const VIBRATO_DELAY_SECONDS: Range = Range::new(0.0, 1.5);

// Output
/// Linear gain, -inf to +6 dB.
pub const LEVEL: Range = Range::new(0.0, 2.0);

// What the voice itself can do
/// The glottis' fundamental.
pub const FUNDAMENTAL_HZ: Range = Range::new(35.0, 1200.0);
/// The vocal tract's size as a formant scale: 1 is an adult man, larger numbers are smaller
/// mouths.
pub const FORMANT_SCALE: Range = Range::new(0.6, 1.75);

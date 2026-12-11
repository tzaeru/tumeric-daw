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

    /// Clamps into the range. NaN becomes 0 if the range holds it, else `min`.
    pub fn clamp(self, value: f32) -> f32 {
        if value.is_nan() {
            if self.min <= 0.0 && 0.0 <= self.max {
                0.0
            } else {
                self.min
            }
        } else {
            value.max(self.min).min(self.max)
        }
    }
}

/// Keyboard tracking (pitch, filter, envelope times) is measured from C4.
pub const KEY_CENTRE: f32 = 60.0;

// Pitch
pub const COARSE_SEMITONES: i32 = 36;
pub const FINE_CENTS: Range = Range::new(-50.0, 50.0);
/// 1 follows the keyboard, 0 holds the pitch the partial has at C4, 2 doubles every interval.
pub const PITCH_KEY_FOLLOW: Range = Range::new(0.0, 2.0);
pub const PITCH_ENVELOPE_SEMITONES: Range = Range::new(-36.0, 36.0);
pub const VIBRATO_CENTS: Range = Range::new(0.0, 200.0);
pub const PITCH_BEND_SEMITONES: f32 = 2.0;

// Wave
pub const PULSE_WIDTH: Range = Range::new(0.0, 1.0);
pub const PULSE_WIDTH_VELOCITY: Range = Range::new(-1.0, 1.0);
pub const PULSE_WIDTH_LFO: Range = Range::new(0.0, 1.0);
/// At full pulse width a square keeps this much of its cycle high and a saw rises over this
/// much of it.
pub const NARROWEST_SQUARE: f32 = 0.03;
pub const NARROWEST_SAW: f32 = 0.06;

/// Every envelope time: TVA, TVF and pitch envelopes.
pub const ENVELOPE_SECONDS: Range = Range::new(0.0, 30.0);
/// Sustain and break levels.
pub const ENVELOPE_LEVEL: Range = Range::new(0.0, 1.0);

// TVF
/// The cutoff at C4, before key follow, velocity and the envelope.
pub const CUTOFF_HZ: Range = Range::new(20.0, 20_000.0);
pub const RESONANCE: Range = Range::new(0.0, 1.0);
/// At 1 the cutoff moves an octave per octave of the note away from C4.
pub const FILTER_KEY_FOLLOW: Range = Range::new(0.0, 2.0);
pub const FILTER_VELOCITY: Range = Range::new(0.0, 1.0);
/// How far velocity 0 lowers the cutoff at full filter velocity, in octaves.
pub const FILTER_VELOCITY_OCTAVES: f32 = 4.0;
pub const FILTER_ENVELOPE_OCTAVES: Range = Range::new(-8.0, 8.0);
/// The filter's Q at resonance 0 (Butterworth, no peak) and at resonance 1.
pub const MIN_Q: f32 = std::f32::consts::FRAC_1_SQRT_2;
pub const MAX_Q: f32 = 16.0;
/// The modulated cutoff stays between this and `FILTER_MAX_NYQUIST` of the Nyquist frequency.
pub const FILTER_MIN_HZ: f32 = 10.0;
pub const FILTER_MAX_NYQUIST: f32 = 0.9;

// TVA
pub const LEVEL: Range = Range::new(0.0, 1.0);
pub const VELOCITY_SENSITIVITY: Range = Range::new(0.0, 1.0);
pub const PAN: Range = Range::new(-1.0, 1.0);
/// At 1, envelope times halve for every octave above C4 and double for every octave below.
pub const TIME_KEY_FOLLOW: Range = Range::new(0.0, 1.0);
pub const TIME_KEY_FOLLOW_OCTAVES: f32 = 5.0;

// Common
pub const LFO_HZ: Range = Range::new(0.1, 20.0);
/// Beats per LFO cycle in tempo sync: a 32nd note to a whole note.
pub const LFO_SYNC_BEATS: Range = Range::new(0.125, 4.0);
pub const LFO_DELAY_SECONDS: Range = Range::new(0.0, 5.0);
pub const PORTAMENTO_SECONDS: Range = Range::new(0.0, 5.0);
/// Linear gain; 2 is about +6 dB.
pub const VOLUME: Range = Range::new(0.0, 2.0);
pub const TUNE_CENTS: Range = Range::new(-100.0, 100.0);
pub const VINTAGE: Range = Range::new(0.0, 1.0);

// The Vintage converter at full amount
/// The internal rate the output is held at.
pub const VINTAGE_RATE_HZ: f32 = 32_000.0;
/// Converter resolution: just above zero amount, and at full amount.
pub const VINTAGE_BITS: Range = Range::new(12.0, 16.0);
/// The output low-pass: just above zero amount, and at full amount.
pub const VINTAGE_CUTOFF_HZ: Range = Range::new(10_000.0, 20_000.0);

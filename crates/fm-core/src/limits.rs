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

// Operator
pub const SHAPE: Range = Range::new(0.0, 1.0);
/// Coarse ratio steps: 0 means 0.5, otherwise the integer itself.
pub const MAX_COARSE: u8 = 16;
/// Added to the coarse ratio.
pub const FINE: Range = Range::new(0.0, 1.0);
pub const FIXED_HZ: Range = Range::new(0.05, 10_000.0);
pub const DETUNE_CENTS: Range = Range::new(-50.0, 50.0);
pub const LEVEL: Range = Range::new(0.0, 1.0);
pub const VELOCITY_SENSITIVITY: Range = Range::new(0.0, 1.0);
/// Self phase modulation index in radians.
pub const FEEDBACK: Range = Range::new(0.0, 2.0);
/// Every envelope time: operators, the voice filter and the pitch envelope.
pub const ENVELOPE_SECONDS: Range = Range::new(0.0, 30.0);
pub const SUSTAIN: Range = Range::new(0.0, 1.0);
/// Keyboard scaling, around C4 and within ±4 octaves of it.
pub const KEY_LEVEL: Range = Range::new(-1.0, 1.0);
pub const KEY_RATE: Range = Range::new(0.0, 1.0);
pub const KEY_SCALING_CENTRE: f32 = 60.0;
pub const KEY_SCALING_OCTAVES: f32 = 4.0;

// Modulation depths, see `ModDepths`
pub const PHASE_DEPTH: Range = Range::new(0.0, 10.0);
pub const FREQUENCY_DEPTH: Range = Range::new(0.0, 4.0);
pub const AMPLITUDE_DEPTH: Range = Range::new(0.0, 1.0);
pub const SHAPE_DEPTH: Range = Range::new(0.0, 1.0);

// Input boxes
/// Parallel balance between the two sources.
pub const BALANCE: Range = Range::new(-1.0, 1.0);
/// Series stack: phase modulation index of one source into the other, in radians.
pub const STACK: Range = Range::new(0.0, 10.0);

// Chain
pub const TRANSPOSE_SEMITONES: i32 = 24;
pub const FINE_TUNE_CENTS: Range = Range::new(-100.0, 100.0);
pub const PITCH_BEND_SEMITONES: f32 = 2.0;

// Mixer
pub const CHANNEL_LEVEL: Range = Range::new(0.0, 1.0);
pub const PAN: Range = Range::new(-1.0, 1.0);
pub const EQ_GAIN_DB: Range = Range::new(-12.0, 12.0);
pub const EQ_MID_HZ: Range = Range::new(100.0, 10_000.0);
pub const EQ_LOW_SHELF_HZ: f32 = 250.0;
pub const EQ_HIGH_SHELF_HZ: f32 = 4_000.0;
pub const EQ_MID_Q: f32 = 1.0;
/// Linear gain; 2.0 is about +6 dB.
pub const MASTER_GAIN: Range = Range::new(0.0, 2.0);

// Voice filter
/// The cutoff at C4, before key tracking and the envelope.
pub const FILTER_CUTOFF_HZ: Range = Range::new(20.0, 20_000.0);
pub const FILTER_RESONANCE: Range = Range::new(0.0, 1.0);
pub const FILTER_KEY_TRACKING: Range = Range::new(0.0, 1.0);
/// Envelope depth in octaves at full envelope.
pub const FILTER_ENVELOPE_OCTAVES: Range = Range::new(-8.0, 8.0);
pub const FILTER_VELOCITY: Range = Range::new(0.0, 1.0);
/// The modulated cutoff never falls below this, nor rises above `FILTER_MAX_NYQUIST` of the
/// Nyquist frequency.
pub const FILTER_MIN_HZ: f32 = 10.0;
pub const FILTER_MAX_NYQUIST: f32 = 0.9;

// Voice
pub const GLIDE_SECONDS: Range = Range::new(0.0, 5.0);
pub const PITCH_ENVELOPE_SEMITONES: Range = Range::new(-48.0, 48.0);
pub const LFO_HZ: Range = Range::new(0.05, 30.0);
/// Beats per LFO cycle in tempo sync.
pub const LFO_SYNC_BEATS: Range = Range::new(0.125, 16.0);
/// LFO delay and fade-in.
pub const LFO_SECONDS: Range = Range::new(0.0, 5.0);
pub const LFO_PITCH_CENTS: Range = Range::new(0.0, 1200.0);
pub const LFO_AMPLITUDE: Range = Range::new(0.0, 1.0);
pub const LFO_INDEX: Range = Range::new(0.0, 1.0);
pub const TEMPO_BPM: Range = Range::new(20.0, 400.0);

//! Parameter ranges shared by the DSP and the plugin. `Synth::set_patch` clamps into these.
//! The operators use Tumeric FM's ranges (`fm_core::limits`): shape, ratio, fixed frequency,
//! detune, level, velocity, feedback, envelope times and the modulation depths.

pub use fm_core::limits::{
    AMPLITUDE_DEPTH, DETUNE_CENTS, ENVELOPE_SECONDS, FEEDBACK, FINE, FIXED_HZ, FREQUENCY_DEPTH,
    GLIDE_SECONDS, LEVEL, LFO_AMPLITUDE, LFO_HZ, LFO_INDEX, LFO_PITCH_CENTS, LFO_SECONDS,
    LFO_SYNC_BEATS, MAX_COARSE, PHASE_DEPTH, PITCH_BEND_SEMITONES, PITCH_ENVELOPE_SEMITONES, Range,
    SHAPE, SHAPE_DEPTH, STACK, SUSTAIN, VELOCITY_SENSITIVITY,
};

/// Oscillators, modulators and filters: one of each per chain.
pub const CHAINS: usize = 3;

// Chain pitch and placement
/// Octaves up or down from the played note.
pub const OCTAVES: i32 = 3;
pub const FINE_CENTS: Range = Range::new(-100.0, 100.0);
pub const PAN: Range = Range::new(-1.0, 1.0);

// Unison
pub const MAX_UNISON: u8 = 7;
/// The spread from the lowest to the highest copy.
pub const UNISON_DETUNE_CENTS: Range = Range::new(0.0, 100.0);
pub const UNISON_WIDTH: Range = Range::new(0.0, 1.0);

// Filters
/// Ratio mode: the cutoff as a multiple of the note frequency.
pub const FILTER_RATIO: Range = Range::new(0.25, 64.0);
/// Fixed mode: the cutoff at C4, before key tracking.
pub const FILTER_CUTOFF_HZ: Range = Range::new(20.0, 20_000.0);
pub const FILTER_KEY_TRACKING: Range = Range::new(0.0, 1.0);
pub const FILTER_RESONANCE: Range = Range::new(0.0, 1.0);
pub const FILTER_DRIVE: Range = Range::new(0.0, 1.0);
/// The gain into the saturator at full drive.
pub const MAX_DRIVE_GAIN: f32 = 24.0;
/// Envelope depth in octaves at full envelope.
pub const FILTER_ENVELOPE_OCTAVES: Range = Range::new(-8.0, 8.0);
pub const FILTER_VELOCITY: Range = Range::new(0.0, 1.0);
/// Octaves the cutoff moves per unit of its input box's signal.
pub const CUTOFF_DEPTH_OCTAVES: Range = Range::new(0.0, 8.0);
pub const RESONANCE_DEPTH: Range = Range::new(0.0, 1.0);
/// Key tracking and Fixed mode pivot on this key.
pub const FILTER_KEY_CENTRE: f32 = 60.0;
/// The moved cutoff never falls below this, nor rises above `FILTER_MAX_NYQUIST` of the
/// Nyquist frequency.
pub const FILTER_MIN_HZ: f32 = 10.0;
pub const FILTER_MAX_NYQUIST: f32 = 0.9;

// LFO
pub const LFO_CUTOFF_OCTAVES: Range = Range::new(0.0, 4.0);

// Output
/// Linear gain; 2.0 is about +6 dB.
pub const MASTER_GAIN: Range = Range::new(0.0, 2.0);

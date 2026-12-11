//! Parameter ranges shared by the DSP and the plugin. `Synth::set_patch` clamps into these.

pub use fm_core::limits::{ENVELOPE_SECONDS, GLIDE_SECONDS, Range, SUSTAIN, TEMPO_BPM};

// Source
/// Each wave's level in the mix, and the sub's.
pub const WAVE_LEVEL: Range = Range::new(0.0, 1.0);
/// 0 is a pure sine; 1 gives every harmonic `HARMONICS_MAX_RATIO` times the level of the one
/// below it.
pub const HARMONICS: Range = Range::new(0.0, 1.0);
pub const HARMONICS_MAX_RATIO: f32 = 0.85;
/// The square's pulse width, as a fraction of the cycle: 0.5 is a square.
pub const PULSE_WIDTH: Range = Range::new(0.1, 0.5);
/// Pulse width modulation stops here.
pub const MIN_PULSE_WIDTH: f32 = 0.05;
/// Cents between the two copies of the waves.
pub const DETUNE_CENTS: Range = Range::new(0.0, 50.0);
/// The copies sit this far either side of the centre (-1..1 pan) once the detune reaches
/// `DETUNE_FULL_SPREAD_CENTS`, and proportionally closer below it.
pub const DETUNE_SPREAD: f32 = 0.6;
pub const DETUNE_FULL_SPREAD_CENTS: f32 = 8.0;

// Drive
pub const DRIVE: Range = Range::new(0.0, 1.0);
/// The gain into the Soft and Warm curves at full drive, and into Fold.
pub const MAX_DRIVE_GAIN: f32 = 16.0;
pub const MAX_FOLD_GAIN: f32 = 6.0;

// Filters
pub const HIGH_PASS_HZ: Range = Range::new(10.0, 2_000.0);
/// The low-pass cutoff at C4, before key tracking, the envelope and the LFOs.
pub const LOW_PASS_HZ: Range = Range::new(20.0, 20_000.0);
pub const RESONANCE: Range = Range::new(0.0, 1.0);
/// Octaves the envelope moves the low-pass at its peak.
pub const FILTER_ENVELOPE_OCTAVES: Range = Range::new(-6.0, 6.0);
pub const KEY_TRACKING: Range = Range::new(0.0, 1.0);
pub const VELOCITY: Range = Range::new(0.0, 1.0);
/// Key tracking pivots on this key.
pub const KEY_CENTRE: f32 = 60.0;
/// The moved cutoff never falls below this, nor rises above `FILTER_MAX_NYQUIST` of the
/// Nyquist frequency.
pub const FILTER_MIN_HZ: f32 = 10.0;
pub const FILTER_MAX_NYQUIST: f32 = 0.9;

// LFOs
pub const LFOS: usize = 2;
/// Target slots per LFO.
pub const ROUTES: usize = 2;
pub const LFO_HZ: Range = Range::new(0.02, 30.0);
/// Beats per cycle in tempo sync.
pub const LFO_SYNC_BEATS: Range = Range::new(0.125, 16.0);
/// How long the depth takes to fade in after a note starts.
pub const LFO_FADE_SECONDS: Range = Range::new(0.0, 5.0);
/// A route's depth; what 1 means depends on the target, below.
pub const LFO_DEPTH: Range = Range::new(-1.0, 1.0);
/// Pitch swing in semitones at depth 1, either way.
pub const LFO_PITCH_SEMITONES: f32 = 12.0;
/// Low-pass cutoff swing in octaves at depth 1, either way.
pub const LFO_CUTOFF_OCTAVES: f32 = 4.0;
/// Pulse width swing at depth 1, either way, as a fraction of the cycle.
pub const LFO_PULSE_WIDTH: f32 = 0.4;

// EQ
pub const EQ_GAIN_DB: Range = Range::new(-12.0, 12.0);
pub const EQ_LOW_HZ: Range = Range::new(20.0, 1_000.0);
pub const EQ_MID_HZ: Range = Range::new(100.0, 10_000.0);
pub const EQ_HIGH_HZ: Range = Range::new(1_000.0, 20_000.0);
/// The mid bell's width: a little over an octave and a half.
pub const EQ_MID_Q: f32 = 0.8;

// Phantom
pub const PHANTOM: Range = Range::new(0.0, 1.0);
/// The lowest frequency the smallest speaker you aim at plays.
pub const SPEAKER_HZ: Range = Range::new(60.0, 400.0);
/// The highest harmonic Phantom adds.
pub const PHANTOM_HARMONICS: usize = 16;

// Voice
/// Octaves up or down from the played note.
pub const OCTAVES: i32 = 2;
pub const BEND_SEMITONES: Range = Range::new(0.0, 12.0);

// Output
/// Linear gain; 2.0 is about +6 dB.
pub const LEVEL: Range = Range::new(0.0, 2.0);

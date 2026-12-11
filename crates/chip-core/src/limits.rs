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

// Oscillators
/// Pulse width as a fraction of the cycle; the chip's 12-bit register spans it.
pub const PULSE_WIDTH: Range = Range::new(0.0, 1.0);
pub const COARSE_SEMITONES: i32 = 24;
pub const FINE_CENTS: Range = Range::new(-100.0, 100.0);
pub const LEVEL: Range = Range::new(0.0, 1.0);
/// Attack, decay and release are indices 0..=15 into the SID's rate table, sustain a 4-bit
/// level, resonance a 4-bit value.
pub const MAX_NIBBLE: u8 = 15;
/// No oscillator runs faster; noise is clocked 16 times as fast.
pub const MAX_OSCILLATOR_HZ: f32 = 20_000.0;
pub const PITCH_BEND_SEMITONES: f32 = 2.0;

// Filter, in units of the SID's 11-bit cutoff register
pub const CUTOFF: Range = Range::new(0.0, 2047.0);
pub const CUTOFF_ENVELOPE: Range = Range::new(-2047.0, 2047.0);
pub const CUTOFF_LFO: Range = Range::new(0.0, 2047.0);
pub const LFO_HZ: Range = Range::new(0.05, 20.0);

// C64 player tricks
pub const SWEEP_HZ: Range = Range::new(0.05, 20.0);
pub const SWEEP_DEPTH: Range = Range::new(0.0, 1.0);
pub const VIBRATO_CENTS: Range = Range::new(0.0, 200.0);
pub const VIBRATO_HZ: Range = Range::new(0.5, 20.0);
pub const VIBRATO_DELAY_SECONDS: Range = Range::new(0.0, 2.0);
pub const SLIDE_SEMITONES: Range = Range::new(-24.0, 24.0);
pub const SLIDE_SECONDS: Range = Range::new(0.0, 2.0);
pub const MAX_ATTACK_FRAMES: u8 = 16;
pub const DRUM_DROP_SEMITONES: Range = Range::new(0.0, 48.0);
pub const DRUM_SECONDS: Range = Range::new(0.005, 1.0);
pub const MAX_DRUM_NOISE_FRAMES: u8 = 8;

// Play modes
pub const GLIDE_SECONDS: Range = Range::new(0.0, 2.0);
pub const ARPEGGIO_HZ: Range = Range::new(1.0, 100.0);
/// Beats (quarter notes) per tempo-synced arpeggio step.
pub const ARPEGGIO_BEATS: Range = Range::new(1.0 / 16.0, 1.0);
/// Beats (quarter notes) per cycle of a tempo-synced filter LFO, pulse-width sweep or vibrato:
/// a 32nd note to four bars.
pub const CYCLE_BEATS: Range = Range::new(1.0 / 8.0, 16.0);
pub const TEMPO_BPM: Range = Range::new(20.0, 400.0);

// Output
pub const VOLUME: Range = Range::new(0.0, 1.0);
/// Velocity sensitivity.
pub const VELOCITY: Range = Range::new(0.0, 1.0);

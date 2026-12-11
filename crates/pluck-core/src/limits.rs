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

// Excitation
/// 0 is a soft fingertip, 1 a hard plectrum.
pub const HARDNESS: Range = Range::new(0.0, 1.0);
/// Where the string is plucked or struck, as a fraction of its length from the bridge.
pub const POSITION: Range = Range::new(0.02, 0.5);
/// The hammer's contact time in seconds: shorter is harder and brighter.
pub const STRIKE_WIDTH_SECONDS: Range = Range::new(0.0001, 0.005);
/// Velocity sensitivity: how much velocity sets level and brightness.
pub const VELOCITY: Range = Range::new(0.0, 1.0);

// String
/// T60 of the fundamental: the time a note takes to fall by 60 dB.
pub const DECAY_SECONDS: Range = Range::new(0.1, 30.0);
/// How much faster the highs die than the fundamental.
pub const DAMPING: Range = Range::new(0.0, 1.0);
/// The inharmonicity coefficient B: partial n sits at n·f·√(1 + B n²).
pub const STIFFNESS: Range = Range::new(0.0, 0.002);
pub const MAX_COURSES: usize = 3;
/// Cents between neighbouring strings of a course.
pub const DETUNE_CENTS: Range = Range::new(0.0, 25.0);
/// How far apart the strings of a course are panned, 0 (centre) to 1 (hard left and right).
pub const SPREAD: Range = Range::new(0.0, 1.0);

// Release
/// T60 of the damper after a note-off.
pub const RELEASE_SECONDS: Range = Range::new(0.01, 3.0);

// Tremolo picking
pub const TREMOLO_HZ: Range = Range::new(2.0, 30.0);
/// Beats (quarter notes) per stroke when synced: 1/8 down to 1/64.
pub const TREMOLO_BEATS: Range = Range::new(1.0 / 16.0, 0.5);
pub const HUMANIZE: Range = Range::new(0.0, 1.0);

// Body and sympathetic strings
pub const BODY_AMOUNT: Range = Range::new(0.0, 1.0);
pub const SYMPATHETIC_AMOUNT: Range = Range::new(0.0, 1.0);
/// The sympathetic strings' root as a pitch class, C = 0 .. B = 11.
pub const MAX_ROOT: u8 = 11;

// Pitch
pub const BEND_SEMITONES: Range = Range::new(0.0, 12.0);
pub const VIBRATO_CENTS: Range = Range::new(0.0, 50.0);
pub const VIBRATO_HZ: Range = Range::new(1.0, 10.0);
pub const VIBRATO_DELAY_SECONDS: Range = Range::new(0.0, 2.0);

// Output
/// Linear gain, -inf to +6 dB.
pub const LEVEL: Range = Range::new(0.0, 2.0);
/// Stereo width: 0 is mono, 1 as played, 1.5 wider.
pub const WIDTH: Range = Range::new(0.0, 1.5);

/// Host tempo for synced tremolo.
pub const TEMPO_BPM: Range = Range::new(20.0, 999.0);

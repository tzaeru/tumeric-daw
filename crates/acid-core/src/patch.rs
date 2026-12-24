//! The synth's settings as plain data.

use crate::limits::{self, UNIT};
use crate::motion::Shape;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Waveform {
    #[default]
    Saw,
    Square,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Patch {
    pub waveform: Waveform,
    pub tuning_semitones: f32,
    pub filter: FilterPatch,
    /// How much an accented note gains in level, brightness and bite, 0..1.
    pub accent: f32,
    /// Notes at this velocity or harder are accented.
    pub accent_velocity: f32,
    /// How long a slide takes to arrive, in seconds.
    pub slide_seconds: f32,
    pub volume: f32,
    pub follow: FollowPatch,
    pub motions: [MotionPatch; 2],
    pub mutate: MutatePatch,
    pub drive: DrivePatch,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FilterPatch {
    pub cutoff_hz: f32,
    pub resonance: f32,
    /// How far the envelope moves the cutoff, 0..1.
    pub env_mod: f32,
    /// The envelope's time constant. Accented notes use [`crate::synth`]'s short one.
    pub decay_seconds: f32,
}

/// What the notes do to the filter by themselves.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FollowPatch {
    /// Octaves of cutoff per octave of pitch.
    pub cutoff: f32,
    /// Resonance per octave of pitch.
    pub resonance: f32,
    /// Octaves of cutoff from the softest velocity to the hardest.
    pub velocity_octaves: f32,
}

/// One movement locked to the song. The knobs are where it starts; each depth is how far it takes
/// one of them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionPatch {
    pub shape: Shape,
    /// The length of one round in beats.
    pub beats: f32,
    pub cutoff_octaves: f32,
    pub resonance: f32,
    pub env_mod: f32,
    pub decay: f32,
    pub drive: f32,
}

/// The chance of each change on every 16th, 0..1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MutatePatch {
    pub accent: f32,
    pub slide: f32,
    pub octave: f32,
    /// The changes repeat after this many bars of four beats.
    pub bars: u32,
    /// Another number is another throw of the dice.
    pub seed: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrivePatch {
    pub amount: f32,
    /// The low-pass after the distortion.
    pub tone_hz: f32,
    /// How much harder accents hit it.
    pub accent: f32,
}

impl Default for Patch {
    fn default() -> Self {
        Self {
            waveform: Waveform::Saw,
            tuning_semitones: 0.0,
            filter: FilterPatch {
                cutoff_hz: 500.0,
                resonance: 0.7,
                env_mod: 0.5,
                decay_seconds: 0.4,
            },
            accent: 0.6,
            accent_velocity: 0.9,
            slide_seconds: 0.06,
            volume: 0.7,
            follow: FollowPatch::default(),
            motions: [MotionPatch::still(64.0), MotionPatch::still(0.75)],
            mutate: MutatePatch {
                accent: 0.0,
                slide: 0.0,
                octave: 0.0,
                bars: 2,
                seed: 1,
            },
            drive: DrivePatch {
                amount: 0.0,
                tone_hz: 7_000.0,
                accent: 0.3,
            },
        }
    }
}

impl MotionPatch {
    /// A motion that moves nothing.
    pub fn still(beats: f32) -> Self {
        Self {
            shape: Shape::Triangle,
            beats,
            cutoff_octaves: 0.0,
            resonance: 0.0,
            env_mod: 0.0,
            decay: 0.0,
            drive: 0.0,
        }
    }

    pub fn is_still(&self) -> bool {
        [
            self.cutoff_octaves,
            self.resonance,
            self.env_mod,
            self.decay,
            self.drive,
        ]
        .iter()
        .all(|&depth| depth == 0.0)
    }

    fn sanitized(&self) -> Self {
        Self {
            shape: self.shape,
            beats: limits::MOTION_BEATS.clamp(self.beats),
            cutoff_octaves: limits::MOTION_OCTAVES.clamp(self.cutoff_octaves),
            resonance: limits::DEPTH.clamp(self.resonance),
            env_mod: limits::DEPTH.clamp(self.env_mod),
            decay: limits::DEPTH.clamp(self.decay),
            drive: limits::DEPTH.clamp(self.drive),
        }
    }
}

impl Patch {
    /// The patch with every value within its limits.
    pub fn sanitized(&self) -> Self {
        let (filter, follow, mutate, drive) =
            (&self.filter, &self.follow, &self.mutate, &self.drive);
        Self {
            waveform: self.waveform,
            tuning_semitones: limits::TUNING_SEMITONES.clamp(self.tuning_semitones),
            filter: FilterPatch {
                cutoff_hz: limits::CUTOFF_HZ.clamp(filter.cutoff_hz),
                resonance: UNIT.clamp(filter.resonance),
                env_mod: UNIT.clamp(filter.env_mod),
                decay_seconds: limits::DECAY_SECONDS.clamp(filter.decay_seconds),
            },
            accent: UNIT.clamp(self.accent),
            accent_velocity: UNIT.clamp(self.accent_velocity),
            slide_seconds: limits::SLIDE_SECONDS.clamp(self.slide_seconds),
            volume: UNIT.clamp(self.volume),
            follow: FollowPatch {
                cutoff: limits::FOLLOW_CUTOFF.clamp(follow.cutoff),
                resonance: limits::FOLLOW_RESONANCE.clamp(follow.resonance),
                velocity_octaves: limits::FOLLOW_VELOCITY_OCTAVES.clamp(follow.velocity_octaves),
            },
            motions: self.motions.map(|motion| motion.sanitized()),
            mutate: MutatePatch {
                accent: UNIT.clamp(mutate.accent),
                slide: UNIT.clamp(mutate.slide),
                octave: UNIT.clamp(mutate.octave),
                bars: mutate.bars.clamp(1, limits::MAX_MUTATE_BARS),
                seed: mutate.seed,
            },
            drive: DrivePatch {
                amount: UNIT.clamp(drive.amount),
                tone_hz: limits::TONE_HZ.clamp(drive.tone_hz),
                accent: UNIT.clamp(drive.accent),
            },
        }
    }
}

//! The patch: plain data describing every setting. The plugin fills one per block.
//!
//! `Patch::default()` is the init patch: one plain nylon-like string, plucked a little towards
//! the bridge with a medium finger, ringing for two seconds and damped on release, with no body,
//! sympathetic strings, tremolo or vibrato.

use crate::limits;

/// How the string is set going.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Excitation {
    /// A short displacement through a brightness low-pass: a finger or a plectrum.
    #[default]
    Pluck,
    /// A hammer: a force pulse whose width sets how hard it is.
    Strike,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExcitationPatch {
    pub mode: Excitation,
    /// Pluck only: 0 is a soft fingertip, 1 a hard plectrum.
    pub hardness: f32,
    /// Fraction of the string length from the bridge; at 1/n the n-th harmonic is missing.
    pub position: f32,
    /// Strike only: the hammer's contact time in seconds.
    pub strike_width: f32,
    /// 0..1: how much velocity sets the level and the brightness.
    pub velocity: f32,
}

impl Default for ExcitationPatch {
    fn default() -> Self {
        Self {
            mode: Excitation::Pluck,
            hardness: 0.5,
            position: 0.15,
            strike_width: 0.001,
            velocity: 0.7,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StringPatch {
    /// T60 of the fundamental in seconds, the same on every key.
    pub decay: f32,
    /// 0..1: how much faster the highs die than the fundamental.
    pub damping: f32,
    /// The inharmonicity coefficient B; 0 is a perfectly flexible string.
    pub stiffness: f32,
    /// Strings per note, 1..=3.
    pub courses: usize,
    /// Cents between neighbouring strings of a course.
    pub detune: f32,
    /// 0..1: how far apart the strings of a course are panned.
    pub spread: f32,
}

impl Default for StringPatch {
    fn default() -> Self {
        Self {
            decay: 2.0,
            damping: 0.4,
            stiffness: 0.0,
            courses: 1,
            detune: 0.0,
            spread: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReleasePatch {
    /// Leave the strings undamped after note-off: they decay at their own T60.
    pub let_ring: bool,
    /// The damper's T60 in seconds after a note-off.
    pub time: f32,
}

impl Default for ReleasePatch {
    fn default() -> Self {
        Self {
            let_ring: false,
            time: 0.15,
        }
    }
}

/// Plucking a held note again and again, as on a mandolin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TremoloPatch {
    pub enabled: bool,
    /// Strokes per second when not synced.
    pub hz: f32,
    pub sync: bool,
    /// Beats (quarter notes) per stroke when synced.
    pub beats: f32,
    /// 0..1: random variation of each stroke's timing and level.
    pub humanize: f32,
}

impl Default for TremoloPatch {
    fn default() -> Self {
        Self {
            enabled: false,
            hz: 12.0,
            sync: false,
            beats: 0.125,
            humanize: 0.3,
        }
    }
}

/// The instrument body the strings sit on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Body {
    /// A round-backed lute: warm low mids.
    #[default]
    Lute,
    /// A harp's open soundboard.
    Harp,
    /// A dulcimer's or kantele's bright box.
    Box,
    /// A double bass: a low air mode.
    Bass,
}

impl Body {
    pub const ALL: [Self; 4] = [Self::Lute, Self::Harp, Self::Box, Self::Bass];
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BodyPatch {
    pub body: Body,
    /// 0 is the bare string, 1 the full body.
    pub amount: f32,
}

/// The tuning of the sympathetic strings, upwards from the root.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SympatheticSet {
    #[default]
    Fifths,
    Major,
    Minor,
    Pentatonic,
}

impl SympatheticSet {
    pub const ALL: [Self; 4] = [Self::Fifths, Self::Major, Self::Minor, Self::Pentatonic];

    /// Semitones above the root of each string.
    pub fn intervals(self) -> &'static [u8] {
        match self {
            Self::Fifths => &[0, 7, 12, 19, 24, 31],
            Self::Major => &[0, 4, 7, 12, 16, 19, 24, 28],
            Self::Minor => &[0, 3, 7, 12, 15, 19, 24, 27],
            Self::Pentatonic => &[0, 2, 4, 7, 9, 12, 14, 16, 19, 21, 24],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SympatheticPatch {
    /// 0 switches them off; up to 1 they ring louder.
    pub amount: f32,
    /// Pitch class of the lowest string, C = 0 .. B = 11; it sits in the octave of middle C's
    /// lower neighbour (C3 .. B3).
    pub root: u8,
    pub set: SympatheticSet,
}

impl Default for SympatheticPatch {
    fn default() -> Self {
        Self {
            amount: 0.0,
            root: 7,
            set: SympatheticSet::Fifths,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PitchPatch {
    /// The pitch wheel's range either way, in semitones.
    pub bend_range: f32,
    /// Vibrato's peak deviation in cents; 0 is off.
    pub vibrato_cents: f32,
    pub vibrato_hz: f32,
    /// Seconds from the note's start until the vibrato fades in.
    pub vibrato_delay: f32,
}

impl Default for PitchPatch {
    fn default() -> Self {
        Self {
            bend_range: 2.0,
            vibrato_cents: 0.0,
            vibrato_hz: 5.0,
            vibrato_delay: 0.3,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OutputPatch {
    /// Linear gain.
    pub level: f32,
    /// 0 is mono, 1 as played, up to 1.5 wider.
    pub width: f32,
}

impl Default for OutputPatch {
    fn default() -> Self {
        Self {
            level: 1.0,
            width: 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Patch {
    pub excitation: ExcitationPatch,
    pub string: StringPatch,
    pub release: ReleasePatch,
    pub tremolo: TremoloPatch,
    pub body: BodyPatch,
    pub sympathetic: SympatheticPatch,
    pub pitch: PitchPatch,
    pub output: OutputPatch,
}

impl Patch {
    /// Every value clamped into `limits`, NaN replaced by the range's minimum.
    pub fn sanitized(&self) -> Self {
        use limits::*;
        let mut patch = *self;
        let excitation = &mut patch.excitation;
        excitation.hardness = HARDNESS.clamp(excitation.hardness);
        excitation.position = POSITION.clamp(excitation.position);
        excitation.strike_width = STRIKE_WIDTH_SECONDS.clamp(excitation.strike_width);
        excitation.velocity = VELOCITY.clamp(excitation.velocity);
        let string = &mut patch.string;
        string.decay = DECAY_SECONDS.clamp(string.decay);
        string.damping = DAMPING.clamp(string.damping);
        string.stiffness = STIFFNESS.clamp(string.stiffness);
        string.courses = string.courses.clamp(1, MAX_COURSES);
        string.detune = DETUNE_CENTS.clamp(string.detune);
        string.spread = SPREAD.clamp(string.spread);
        patch.release.time = RELEASE_SECONDS.clamp(patch.release.time);
        let tremolo = &mut patch.tremolo;
        tremolo.hz = TREMOLO_HZ.clamp(tremolo.hz);
        tremolo.beats = TREMOLO_BEATS.clamp(tremolo.beats);
        tremolo.humanize = HUMANIZE.clamp(tremolo.humanize);
        patch.body.amount = BODY_AMOUNT.clamp(patch.body.amount);
        let sympathetic = &mut patch.sympathetic;
        sympathetic.amount = SYMPATHETIC_AMOUNT.clamp(sympathetic.amount);
        sympathetic.root = sympathetic.root.min(MAX_ROOT);
        let pitch = &mut patch.pitch;
        pitch.bend_range = BEND_SEMITONES.clamp(pitch.bend_range);
        pitch.vibrato_cents = VIBRATO_CENTS.clamp(pitch.vibrato_cents);
        pitch.vibrato_hz = VIBRATO_HZ.clamp(pitch.vibrato_hz);
        pitch.vibrato_delay = VIBRATO_DELAY_SECONDS.clamp(pitch.vibrato_delay);
        patch.output.level = LEVEL.clamp(patch.output.level);
        patch.output.width = WIDTH.clamp(patch.output.width);
        patch
    }
}

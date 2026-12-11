//! The voice a patch makes: gender, depth, age and mood resolved into what the folds, the
//! mouth and the delivery actually do.
//!
//! Each slider moves several properties together, the way they go together in people: a child
//! has a higher pitch and a smaller mouth, an old voice trembles and slows down, boredom
//! flattens the melody and drags. The patch's own knobs come on top.

use crate::limits;
use crate::patch::{Mood, Patch};

/// Semitones from the played key to a neutral adult's speaking pitch: middle C speaks at
/// about 156 Hz, between a man's and a woman's voice.
pub const SPEAKING_PITCH: f32 = -9.0;
/// Semitones from the neutral pitch to a man's (down) and a woman's (up): about 118 and
/// 205 Hz at middle C.
const GENDER_PITCH: f32 = 4.75;
/// The formant scale of a neutral adult, between a man's (1) and a woman's (about 1.17).
const NEUTRAL_SIZE: f32 = 1.08;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timbre {
    /// Semitones from the played key to the speaking pitch.
    pub pitch: f32,
    /// Formant scale: above 1 is a smaller mouth.
    pub size: f32,
    /// A smile shortens the mouth: the second formant and up rise by this share.
    pub smile: f32,
    /// A wide-open jaw raises the first formant by this share.
    pub jaw: f32,
    /// The glottal pulse shape, the LF model's Rd: 0.3 pressed .. 2.7 lax.
    pub rd: f32,
    /// 0..1: breath noise in the voice.
    pub breath: f32,
    /// Period-to-period pitch variation, as a share of the period.
    pub jitter: f32,
    /// Period-to-period level variation.
    pub shimmer: f32,
    /// 0..1: every other pulse weakened.
    pub creak: f32,
    /// 0..1 extra creak as a falling phrase ends.
    pub final_creak: f32,
    pub nasal: f32,
    /// Slow shake of the pitch in semitones, with a little of the level.
    pub tremor: f32,
    /// Speaking rate.
    pub rate: f32,
    /// How long the last syllable is drawn out, 1 is normal.
    pub drawl: f32,
    /// Scales every pitch movement of the intonation.
    pub range: f32,
    /// Semitones added to where the melody starts, peaks and ends.
    pub onset: f32,
    pub peak: f32,
    pub ending: f32,
    /// How quickly the voice comes on, as a time constant in milliseconds.
    pub attack_ms: f32,
    /// 0 mumbled .. 1 crisp: how far the mouth travels and how fast.
    pub clarity: f32,
    /// Linear gain.
    pub gain: f32,
}

/// What a mood adds at full amount.
struct MoodShift {
    pitch: f32,
    range: f32,
    rate: f32,
    drawl: f32,
    tension: f32,
    breath: f32,
    roughness: f32,
    creak: f32,
    final_creak: f32,
    tremor: f32,
    smile: f32,
    jaw: f32,
    onset: f32,
    peak: f32,
    ending: f32,
    attack: f32,
    clarity: f32,
    gain_db: f32,
}

const CALM: MoodShift = MoodShift {
    pitch: 0.0,
    range: 1.0,
    rate: 1.0,
    drawl: 1.0,
    tension: 0.0,
    breath: 0.0,
    roughness: 0.0,
    creak: 0.0,
    final_creak: 0.0,
    tremor: 0.0,
    smile: 0.0,
    jaw: 0.0,
    onset: 0.0,
    peak: 0.0,
    ending: 0.0,
    attack: 1.0,
    clarity: 0.0,
    gain_db: 0.0,
};

impl Mood {
    fn shift(self) -> MoodShift {
        match self {
            Mood::Neutral => CALM,
            Mood::Happy => MoodShift {
                pitch: 2.5,
                range: 1.5,
                rate: 1.08,
                tension: 0.1,
                smile: 0.05,
                peak: 1.0,
                ending: 1.5,
                clarity: 0.1,
                gain_db: 1.5,
                ..CALM
            },
            Mood::Excited => MoodShift {
                pitch: 5.0,
                range: 1.7,
                rate: 1.25,
                drawl: 0.9,
                tension: 0.25,
                smile: 0.03,
                jaw: 0.06,
                onset: 1.0,
                peak: 2.0,
                attack: 0.5,
                clarity: 0.15,
                gain_db: 2.0,
                ..CALM
            },
            Mood::Curious => MoodShift {
                pitch: 1.5,
                range: 1.3,
                rate: 1.08,
                drawl: 1.1,
                breath: 0.05,
                onset: -0.5,
                ending: 4.0,
                clarity: 0.05,
                ..CALM
            },
            Mood::Surprised => MoodShift {
                pitch: 4.0,
                range: 2.0,
                rate: 1.1,
                drawl: 1.2,
                tension: 0.1,
                breath: 0.15,
                jaw: 0.08,
                onset: -2.0,
                peak: 4.0,
                ending: 2.0,
                attack: 0.6,
                gain_db: 2.0,
                ..CALM
            },
            Mood::Bored => MoodShift {
                pitch: -3.0,
                range: 0.45,
                rate: 0.75,
                drawl: 1.4,
                tension: -0.2,
                breath: 0.08,
                final_creak: 0.5,
                ending: -1.0,
                attack: 2.0,
                clarity: -0.35,
                gain_db: -3.0,
                ..CALM
            },
            Mood::Sleepy => MoodShift {
                pitch: -3.0,
                range: 0.4,
                rate: 0.62,
                drawl: 1.5,
                tension: -0.25,
                breath: 0.25,
                creak: 0.25,
                final_creak: 0.6,
                jaw: -0.04,
                ending: -1.5,
                attack: 3.0,
                clarity: -0.45,
                gain_db: -5.0,
                ..CALM
            },
            Mood::Sad => MoodShift {
                pitch: -1.5,
                range: 0.5,
                rate: 0.8,
                drawl: 1.25,
                tension: -0.2,
                breath: 0.25,
                tremor: 0.12,
                ending: -1.5,
                attack: 2.0,
                clarity: -0.15,
                gain_db: -4.0,
                ..CALM
            },
            Mood::Nervous => MoodShift {
                pitch: 2.0,
                range: 0.8,
                rate: 1.2,
                tension: 0.1,
                breath: 0.2,
                roughness: 0.15,
                tremor: 0.4,
                ending: 1.0,
                gain_db: -3.0,
                ..CALM
            },
            Mood::Angry => MoodShift {
                pitch: 3.0,
                range: 1.7,
                rate: 1.15,
                drawl: 0.9,
                tension: 0.45,
                roughness: 0.3,
                jaw: 0.1,
                onset: 2.0,
                peak: 1.0,
                ending: -3.0,
                attack: 0.4,
                clarity: 0.2,
                gain_db: 2.5,
                ..CALM
            },
            Mood::Grumpy => MoodShift {
                pitch: -3.0,
                range: 0.6,
                rate: 0.92,
                tension: 0.25,
                roughness: 0.35,
                creak: 0.25,
                final_creak: 0.4,
                ending: -2.0,
                clarity: -0.1,
                gain_db: 1.0,
                ..CALM
            },
        }
    }
}

impl Patch {
    /// The voice this patch makes. Expects a sanitized patch.
    pub fn timbre(&self) -> Timbre {
        let (character, source, speech) = (&self.character, &self.source, &self.speech);
        let (gender, depth) = (character.gender, character.depth);
        let child = (-character.age).max(0.0);
        let elder = character.age.max(0.0);
        let amount = character.mood_amount;
        let mood = character.mood.shift();
        let scaled = |factor: f32| factor.powf(amount);

        // Men's and women's pitches are far apart only between childhood and old age.
        let gender_pitch = GENDER_PITCH * gender * (1.0 - 0.8 * child) * (1.0 - 0.4 * elder);
        let pitch = SPEAKING_PITCH + source.pitch + gender_pitch - 4.0 * depth
            + 9.0 * child
            + amount * mood.pitch;

        let log_size = NEUTRAL_SIZE.ln() + 0.08 * gender * (1.0 - 0.7 * child) - 0.16 * depth
            + 0.26 * child
            - 0.03 * elder;

        let tension =
            source.tension - 0.1 * gender + 0.05 * depth - 0.05 * elder + amount * mood.tension;
        let tension = limits::UNIT.clamp(tension);
        let breath = source.breath
            + 0.1 * gender.max(0.0)
            + 0.08 * child
            + 0.18 * elder
            + amount * mood.breath;
        let roughness = limits::UNIT.clamp(source.roughness + amount * mood.roughness);

        Timbre {
            pitch,
            size: limits::FORMANT_SCALE.clamp(log_size.exp()),
            smile: amount * mood.smile,
            jaw: amount * mood.jaw,
            // Lax at 0, pressed at 1.
            rd: 2.7 * (0.3f32 / 2.7).powf(tension),
            breath: limits::UNIT.clamp(breath),
            jitter: 0.004 + 0.035 * roughness + 0.02 * elder,
            shimmer: 0.02 + 0.25 * roughness + 0.12 * elder,
            creak: limits::UNIT.clamp(source.creak + 0.25 * elder + amount * mood.creak),
            final_creak: limits::UNIT.clamp(0.1 + 0.2 * elder + amount * mood.final_creak),
            nasal: source.nasal,
            tremor: 0.5 * elder + amount * mood.tremor,
            rate: speech.speed * (1.0 - 0.12 * child) * (1.0 - 0.22 * elder) * scaled(mood.rate),
            drawl: scaled(mood.drawl),
            range: speech.expression
                * (1.0 + 0.12 * gender)
                * (1.0 + 0.15 * child)
                * (1.0 - 0.1 * elder)
                * scaled(mood.range),
            onset: amount * mood.onset,
            peak: amount * mood.peak,
            ending: amount * mood.ending + 6.0 * speech.inflection,
            attack_ms: 10.0 * (1.0 + 0.6 * elder) * scaled(mood.attack),
            clarity: limits::UNIT.clamp(speech.clarity - 0.1 * child + amount * mood.clarity),
            gain: 10f32.powf((amount * mood.gain_db - 2.0 * elder) / 20.0),
        }
    }
}

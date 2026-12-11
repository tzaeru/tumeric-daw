//! The patch: plain data describing every setting. The plugin fills one per block.
//!
//! `Patch::default()` is the init patch: a neutral adult voice in a neutral mood, saying "Oi".

use crate::limits;
use crate::word::Word;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mood {
    #[default]
    Neutral,
    Happy,
    Excited,
    Curious,
    Surprised,
    Bored,
    Sleepy,
    Sad,
    Nervous,
    Angry,
    Grumpy,
}

impl Mood {
    pub const ALL: [Mood; 11] = [
        Mood::Neutral,
        Mood::Happy,
        Mood::Excited,
        Mood::Curious,
        Mood::Surprised,
        Mood::Bored,
        Mood::Sleepy,
        Mood::Sad,
        Mood::Nervous,
        Mood::Angry,
        Mood::Grumpy,
    ];
}

/// Who speaks: sliders that each move several of the voice's properties together.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharacterPatch {
    /// -1 masculine .. +1 feminine: pitch, mouth size and breathiness.
    pub gender: f32,
    /// -1 a small, thin voice .. +1 a large, deep one: mostly mouth size, some pitch.
    pub depth: f32,
    /// -1 a small child .. 0 an adult .. +1 very old.
    pub age: f32,
    pub mood: Mood,
    /// 0..1.5: how strongly the mood colours the voice.
    pub mood_amount: f32,
}

impl Default for CharacterPatch {
    fn default() -> Self {
        Self {
            gender: 0.0,
            depth: 0.0,
            age: 0.0,
            mood: Mood::Neutral,
            mood_amount: 1.0,
        }
    }
}

/// The vocal folds and the nose, on top of what the character makes of them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SourcePatch {
    /// Semitones added to the speaking pitch.
    pub pitch: f32,
    /// 0 lax and soft .. 1 pressed and bright.
    pub tension: f32,
    /// 0..1: air in the voice; the top of the range is a whisper.
    pub breath: f32,
    /// 0..1: irregular periods, a hoarse voice.
    pub roughness: f32,
    /// 0..1: every other fold pulse weakened, towards vocal fry.
    pub creak: f32,
    /// 0..1: how much of the voice goes through the nose.
    pub nasal: f32,
}

impl Default for SourcePatch {
    fn default() -> Self {
        Self {
            pitch: 0.0,
            tension: 0.55,
            breath: 0.15,
            roughness: 0.1,
            creak: 0.0,
            nasal: 0.0,
        }
    }
}

/// What is said and how.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpeechPatch {
    pub word: Word,
    /// Speaking rate, 1 is normal.
    pub speed: f32,
    /// 0..2: how far the pitch moves with the intonation.
    pub expression: f32,
    /// -1 ends lower .. +1 ends higher, on top of the word's own melody.
    pub inflection: f32,
    /// 0 mumbled .. 1 crisp.
    pub clarity: f32,
    /// 0..1: how much each note differs from the last in pitch, pace and melody.
    pub variation: f32,
    /// A held key holds the word's main sound until it is let go.
    pub hold: bool,
}

impl Default for SpeechPatch {
    fn default() -> Self {
        Self {
            word: Word::default(),
            speed: 1.0,
            expression: 1.0,
            inflection: 0.0,
            clarity: 0.7,
            variation: 0.2,
            hold: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PitchPatch {
    /// The key's own pitch exactly, for singing: the character, the mood, the intonation and
    /// an old voice's tremor leave it alone.
    pub in_tune: bool,
    /// Pitch wheel range in semitones.
    pub bend_range: f32,
    pub vibrato_cents: f32,
    pub vibrato_hz: f32,
    /// Seconds before the vibrato fades in.
    pub vibrato_delay: f32,
}

impl Default for PitchPatch {
    fn default() -> Self {
        Self {
            in_tune: false,
            bend_range: 2.0,
            vibrato_cents: 0.0,
            vibrato_hz: 5.5,
            vibrato_delay: 0.25,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OutputPatch {
    /// Linear gain.
    pub level: f32,
    /// One mouth: a new note cuts the one before. Off, notes overlap like a choir.
    pub solo: bool,
}

impl Default for OutputPatch {
    fn default() -> Self {
        Self {
            level: 1.0,
            solo: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Patch {
    pub character: CharacterPatch,
    pub source: SourcePatch,
    pub speech: SpeechPatch,
    pub pitch: PitchPatch,
    pub output: OutputPatch,
}

impl Patch {
    /// Every value inside its range, NaN replaced.
    pub fn sanitized(&self) -> Patch {
        use limits::{BIPOLAR, UNIT};
        let (character, source, speech) = (&self.character, &self.source, &self.speech);
        Patch {
            character: CharacterPatch {
                gender: BIPOLAR.clamp(character.gender),
                depth: BIPOLAR.clamp(character.depth),
                age: BIPOLAR.clamp(character.age),
                mood: character.mood,
                mood_amount: limits::MOOD_AMOUNT.clamp(character.mood_amount),
            },
            source: SourcePatch {
                pitch: limits::PITCH_SEMITONES.clamp(source.pitch),
                tension: UNIT.clamp(source.tension),
                breath: UNIT.clamp(source.breath),
                roughness: UNIT.clamp(source.roughness),
                creak: UNIT.clamp(source.creak),
                nasal: UNIT.clamp(source.nasal),
            },
            speech: SpeechPatch {
                word: speech.word,
                speed: limits::SPEED.clamp(speech.speed),
                expression: limits::EXPRESSION.clamp(speech.expression),
                inflection: BIPOLAR.clamp(speech.inflection),
                clarity: UNIT.clamp(speech.clarity),
                variation: UNIT.clamp(speech.variation),
                hold: speech.hold,
            },
            pitch: PitchPatch {
                in_tune: self.pitch.in_tune,
                bend_range: limits::BEND_SEMITONES.clamp(self.pitch.bend_range),
                vibrato_cents: limits::VIBRATO_CENTS.clamp(self.pitch.vibrato_cents),
                vibrato_hz: limits::VIBRATO_HZ.clamp(self.pitch.vibrato_hz),
                vibrato_delay: limits::VIBRATO_DELAY_SECONDS.clamp(self.pitch.vibrato_delay),
            },
            output: OutputPatch {
                level: limits::LEVEL.clamp(self.output.level),
                solo: self.output.solo,
            },
        }
    }
}

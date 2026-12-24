//! Mutate: dice that add accents, slides and octave jumps to the notes as they are played. A throw
//! depends only on the seed and on which 16th of the loop a note starts, so a pattern keeps its
//! variations until the seed changes.

use crate::motion::unit;
use crate::patch::MutatePatch;

const STEPS_PER_BEAT: f64 = 4.0;
const STEPS_PER_BAR: i64 = 16;

/// What the dice change on one note.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mutation {
    pub accent: bool,
    /// The note is held on into the next one, which then slides.
    pub slide: bool,
    /// Semitones: -12, 0 or 12.
    pub shift: i8,
}

/// The throw for a note that starts `beats` into the song.
pub fn throw(patch: &MutatePatch, beats: f64) -> Mutation {
    // The nearest 16th, so a note played a little early or late gets the same throw.
    let step = (beats * STEPS_PER_BEAT).round() as i64;
    let step = step.rem_euclid(patch.bars.max(1) as i64 * STEPS_PER_BAR) as u32;
    let die = |which: u32| unit(patch.seed.wrapping_mul(8_191) ^ (step * 4 + which));
    let shift = match die(2) < patch.octave {
        false => 0,
        // Up twice as often as down: a jump up carries the line, one down only thickens it.
        true if die(3) < 2.0 / 3.0 => 12,
        true => -12,
    };
    Mutation {
        accent: die(0) < patch.accent,
        slide: die(1) < patch.slide,
        shift,
    }
}

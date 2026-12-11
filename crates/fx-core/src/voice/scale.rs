//! Keys and scales to tune to with no sidechain: the notes of C major, A minor and so on.

use super::guide::Notes;

/// Which of the twelve notes belong, counted in semitones up from the key's own note.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scale {
    #[default]
    Major,
    Minor,
    HarmonicMinor,
    MajorPentatonic,
    MinorPentatonic,
}

impl Scale {
    pub const ALL: [Scale; 5] = [
        Scale::Major,
        Scale::Minor,
        Scale::HarmonicMinor,
        Scale::MajorPentatonic,
        Scale::MinorPentatonic,
    ];

    /// The name plugin states and presets store.
    pub fn id(self) -> &'static str {
        match self {
            Scale::Major => "major",
            Scale::Minor => "minor",
            Scale::HarmonicMinor => "harmonic_minor",
            Scale::MajorPentatonic => "major_pentatonic",
            Scale::MinorPentatonic => "minor_pentatonic",
        }
    }

    fn steps(self) -> &'static [usize] {
        match self {
            Scale::Major => &[0, 2, 4, 5, 7, 9, 11],
            Scale::Minor => &[0, 2, 3, 5, 7, 8, 10],
            Scale::HarmonicMinor => &[0, 2, 3, 5, 7, 8, 11],
            Scale::MajorPentatonic => &[0, 2, 4, 7, 9],
            Scale::MinorPentatonic => &[0, 3, 5, 7, 10],
        }
    }

    /// The scale's notes in the key of `key`: 0 is C, 1 is C♯, up to B, 11.
    pub fn notes(self, key: u32) -> Notes {
        self.steps().iter().fold(Notes::NONE, |notes, step| {
            notes.with(step + key as usize % 12)
        })
    }
}

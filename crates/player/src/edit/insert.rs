//! Chords and scales inserted into a pattern at a key: their intervals, the notes they make
//! there, and the pitch classes a pattern's highlight marks with them.

use super::{assign, notes};
use song::{Highlight, HighlightKind, Note, Pattern, Tick, note_name};

/// A chord as semitones above its root, lowest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chord {
    pub name: &'static str,
    pub intervals: &'static [u8],
}

const fn chord(name: &'static str, intervals: &'static [u8]) -> Chord {
    Chord { name, intervals }
}

pub const CHORDS: [Chord; 14] = [
    chord("Major", &[0, 4, 7]),
    chord("Minor", &[0, 3, 7]),
    chord("Diminished", &[0, 3, 6]),
    chord("Augmented", &[0, 4, 8]),
    chord("Sus2", &[0, 2, 7]),
    chord("Sus4", &[0, 5, 7]),
    // The ninth sits above the octave, keeping the triad open and bittersweet.
    chord("Add9", &[0, 4, 7, 14]),
    chord("Minor add9", &[0, 3, 7, 14]),
    chord("Major 7", &[0, 4, 7, 11]),
    chord("Minor 7", &[0, 3, 7, 10]),
    chord("Dominant 7", &[0, 4, 7, 10]),
    chord("Aug 7", &[0, 4, 8, 10]),
    // The Lydian chord: the raised fourth sits an octave up, above the seventh.
    chord("Major 7#11", &[0, 4, 7, 11, 18]),
    // The Lydian dominant chord, written 7♯11.
    chord("Dominant 7#11", &[0, 4, 7, 10, 18]),
];

/// A scale as semitones above its root within one octave, from the root up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scale {
    pub name: &'static str,
    pub intervals: &'static [u8],
    /// The notes going down, where they differ from going up: the melodic minor descends as
    /// the natural minor.
    pub descending: Option<&'static [u8]>,
}

const NATURAL_MINOR: &[u8] = &[0, 2, 3, 5, 7, 8, 10];

/// A scale that descends as it ascends.
const fn scale(name: &'static str, intervals: &'static [u8]) -> Scale {
    Scale {
        name,
        intervals,
        descending: None,
    }
}

pub const SCALES: [Scale; 15] = [
    scale("Major", &[0, 2, 4, 5, 7, 9, 11]),
    scale("Minor", NATURAL_MINOR),
    scale("Harmonic minor", &[0, 2, 3, 5, 7, 8, 11]),
    // Major with a minor sixth: bright, with a wistful turn.
    scale("Harmonic major", &[0, 2, 4, 5, 7, 8, 11]),
    Scale {
        descending: Some(NATURAL_MINOR),
        ..scale("Melodic minor", &[0, 2, 3, 5, 7, 9, 11])
    },
    scale("Major pentatonic", &[0, 2, 4, 7, 9]),
    scale("Minor pentatonic", &[0, 3, 5, 7, 10]),
    scale("Blues", &[0, 3, 5, 6, 7, 10]),
    // The six-note minor of Celtic folk tunes: Dorian and Aeolian both, without a sixth.
    scale("Celtic minor", &[0, 2, 3, 5, 7, 10]),
    scale("Dorian", &[0, 2, 3, 5, 7, 9, 10]),
    scale("Phrygian", &[0, 1, 3, 5, 7, 8, 10]),
    scale("Lydian", &[0, 2, 4, 6, 7, 9, 11]),
    scale("Mixolydian", &[0, 2, 4, 5, 7, 9, 10]),
    scale("Lydian dominant", &[0, 2, 4, 6, 7, 9, 10]),
    scale("Chromatic", &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
}

impl Chord {
    /// The keys of the chord on `root`; keys above the top of the keyboard are left out.
    pub fn keys(&self, root: u8) -> Vec<u8> {
        self.intervals
            .iter()
            .filter_map(|&i| root.checked_add(i).filter(|&k| k <= 127))
            .collect()
    }

    /// The chord on `root`, every note from `start` for `length` ticks.
    pub fn notes(&self, root: u8, start: Tick, length: Tick, velocity: f32) -> Vec<Note> {
        self.keys(root)
            .into_iter()
            .map(|key| Note {
                start,
                length,
                key,
                velocity,
            })
            .collect()
    }
}

impl Scale {
    /// The scale's keys in playing order, from `root` to the octave above or below it; keys
    /// off the keyboard are left out.
    pub fn keys(&self, root: u8, direction: Direction) -> Vec<u8> {
        let root = root as i32;
        let keys: Vec<i32> = match direction {
            Direction::Up => self
                .intervals
                .iter()
                .map(|&i| root + i as i32)
                .chain([root + 12])
                .collect(),
            Direction::Down => {
                let intervals = self.descending.unwrap_or(self.intervals);
                [root]
                    .into_iter()
                    .chain(intervals.iter().rev().map(|&i| root - 12 + i as i32))
                    .collect()
            }
        };
        keys.into_iter()
            .filter_map(|k| u8::try_from(k).ok().filter(|&k| k <= 127))
            .collect()
    }

    /// The scale played from `start`, one note every `step` ticks, each `step` long.
    pub fn notes(
        &self,
        root: u8,
        direction: Direction,
        start: Tick,
        step: Tick,
        velocity: f32,
    ) -> Vec<Note> {
        let step = step.max(1);
        self.keys(root, direction)
            .into_iter()
            .enumerate()
            .map(|(i, key)| Note {
                start: start + i as Tick * step,
                length: step,
                key,
                velocity,
            })
            .collect()
    }
}

/// The pitch classes a highlight marks, as bits (bit `n` is `n` semitones above C), or `None`
/// for a name the tables do not know.
pub fn highlighted_classes(highlight: &Highlight) -> Option<u16> {
    let intervals = match highlight.kind {
        HighlightKind::Scale => SCALES.iter().find(|s| s.name == highlight.name)?.intervals,
        HighlightKind::Chord => CHORDS.iter().find(|c| c.name == highlight.name)?.intervals,
    };
    let root = highlight.root as u16 % 12;
    Some(
        intervals
            .iter()
            .fold(0, |bits, &i| bits | 1 << ((root + i as u16) % 12)),
    )
}

/// "D Dorian", "A Minor add9".
pub fn highlight_label(highlight: &Highlight) -> String {
    format!("{} {}", pitch_class(highlight.root), highlight.name)
}

/// A key's note name without its octave: C#, not C#4.
pub fn pitch_class(key: u8) -> String {
    let name = note_name(key);
    name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '-')
        .to_owned()
}

pub fn set_highlight(pattern: &mut Pattern, highlight: Option<Highlight>) -> bool {
    assign(&mut pattern.highlight, highlight)
}

/// Adds `new` to the pattern and returns their indices, to select them.
pub fn insert_notes(pattern: &mut Pattern, new: &[Note]) -> Vec<usize> {
    new.iter()
        .map(|&note| notes::add_note(pattern, note))
        .collect()
}

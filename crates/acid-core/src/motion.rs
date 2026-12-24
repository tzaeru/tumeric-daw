//! Movements locked to the song's position: the same bar always sounds the same, wherever
//! playback starts.

use fm_core::parts::hash_seed;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shape {
    /// Up for half the length, down for the other.
    #[default]
    Triangle,
    /// Up and down, rounded.
    Sine,
    /// Climbs for the whole length, then drops back.
    Up,
    /// Starts at the top and falls.
    Down,
    /// Another level every round.
    Random,
}

impl Shape {
    /// How far the movement is, 0..1, at `beats` into the song with rounds of `length` beats.
    pub fn at(self, beats: f64, length: f64) -> f32 {
        let rounds = beats / length;
        let phase = rounds.rem_euclid(1.0) as f32;
        match self {
            Self::Triangle => 1.0 - (2.0 * phase - 1.0).abs(),
            Self::Sine => 0.5 - 0.5 * (std::f32::consts::TAU * phase).cos(),
            Self::Up => phase,
            Self::Down => 1.0 - phase,
            Self::Random => unit(rounds.floor() as i64 as u32),
        }
    }
}

/// A number from 0 to 1 that looks random but is always the same for one `seed`.
pub(crate) fn unit(seed: u32) -> f32 {
    hash_seed(seed.wrapping_add(0x9e37_79b9)) as f32 / u32::MAX as f32
}

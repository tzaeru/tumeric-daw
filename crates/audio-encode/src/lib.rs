//! Ogg Vorbis and MP3 encoding of stereo float audio, through libvorbis (with the aoTuV
//! tuning) and LAME, both built from sources vendored in their crates.
//!
//! Both formats tell decoders the exact length: Ogg pages carry sample positions, and the
//! MP3 encoder writes a LAME tag with its delay and padding, which gapless decoders (Godot,
//! ffmpeg, symphonia, browsers) trim. So a decoded file holds exactly the frames encoded,
//! and a loop of the whole file can be seamless.

mod lame_tag;
mod mp3;
mod vorbis;

pub use lame_tag::{Gapless, read_gapless};
pub use mp3::{MAX_CONTEXT_FRAMES, MP3_SAMPLE_RATES, check_mp3_rate, encode_mp3};
pub use vorbis::encode_vorbis;

/// Planar stereo samples at full scale ±1.
#[derive(Clone, Copy, Debug)]
pub struct Stereo<'a> {
    pub left: &'a [f32],
    pub right: &'a [f32],
}

impl<'a> Stereo<'a> {
    pub const EMPTY: Self = Stereo {
        left: &[],
        right: &[],
    };

    pub fn new(left: &'a [f32], right: &'a [f32]) -> Self {
        assert_eq!(left.len(), right.len(), "both channels are as long");
        Self { left, right }
    }

    pub fn frames(&self) -> usize {
        self.left.len()
    }

    /// Frames `range` of both channels.
    pub fn slice(&self, range: std::ops::Range<usize>) -> Stereo<'a> {
        Stereo {
            left: &self.left[range.clone()],
            right: &self.right[range],
        }
    }
}

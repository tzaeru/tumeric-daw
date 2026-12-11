//! Where and how a song was last exported, so that it can be exported again the same way.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// The file a song was last exported to and the settings it was written with: Music Maker's
/// File > Export again repeats it. Left out of the song file until the song is exported.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LastExport {
    /// The file (for layers, the `.tres` file). Absolute in memory; in the file relative to
    /// the song file's folder when inside it (see `engine::song_files`).
    pub path: PathBuf,
    pub format: ExportedFormat,
    /// Samples per second.
    pub sample_rate: u32,
    pub looping: ExportedLoop,
    /// A layered export: a file per layer and the Godot resource at `path` that plays them in
    /// step. Left out of the file when not.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub layers: bool,
}

/// The kind of file, with its quality.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExportedFormat {
    WavPcm16,
    WavFloat32,
    /// Ogg Vorbis at a quality level, 0 to 10.
    Vorbis {
        quality: u8,
    },
    /// MP3 at one of LAME's VBR levels, 0 (best) to 9.
    Mp3 {
        vbr: u8,
    },
}

/// What the export rendered.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExportedLoop {
    /// The whole song and its tail.
    Off,
    /// One seamless pass of the loop.
    Loop,
    /// The song up to the loop, then one pass of the loop.
    IntroAndLoop,
}

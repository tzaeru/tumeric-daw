//! Loops as Godot plays them from Ogg Vorbis and MP3 files, measured on Godot 4.7.2.
//!
//! Godot reads no loop from these files: their import has a Loop switch and an Offset, and
//! the player plays to the end of the file before going back to the offset. Both decoders
//! are gapless (Ogg by its sample positions, MP3 by the LAME tag's delay and padding), so a
//! file that ends at the loop's end wraps on the exact frame. The import dock keeps Offset to
//! whole milliseconds, and the player truncates offset × rate to a frame, from a 32-bit float
//! for MP3; so an intro gets up to a millisecond of silence at its start, which moves the loop
//! to the frame a whole-millisecond offset lands on.

use engine::offline::{Export, Rendered};
use engine::wav::LoopPoints;

/// What to set in Godot's import dock to loop a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GodotLoop {
    /// Loop Mode "Detect From WAV", the default, reads the `smpl` chunk.
    DetectFromWav,
    /// Loop on, with Offset `millis` milliseconds (0 for a loop of the whole file), which
    /// lands on frame `frame`.
    Offset { millis: u32, frame: u32 },
}

impl GodotLoop {
    /// What to set, as a sentence for the log.
    pub fn describe(self) -> String {
        match self {
            GodotLoop::DetectFromWav => "in Godot, Loop Mode: Detect From WAV".into(),
            GodotLoop::Offset { millis, frame } => {
                format!(
                    "in Godot, Loop on and Offset {}",
                    offset_text(millis, frame)
                )
            }
        }
    }
}

/// "1.752 s (84096 samples)".
pub(crate) fn offset_text(millis: u32, frame: u32) -> String {
    format!("{}.{:03} s ({frame} samples)", millis / 1000, millis % 1000)
}

/// The audio of `export` shaped for Godot to loop: ending at the loop's end, with the loop
/// starting on a whole-millisecond offset. Its loop and what to set in Godot. Offsets are
/// held in a 32-bit float when `single_precision` (MP3).
pub(crate) fn fit_for_godot(
    export: Export,
    single_precision: bool,
) -> (Rendered, Option<LoopPoints>, Option<GodotLoop>) {
    let mut audio = export.audio;
    let Some(points) = export.looping else {
        return (audio, None, None);
    };
    let (millis, start) = godot_offset(points.start, audio.sample_rate, single_precision);
    let silence = (start - points.start) as usize;
    for channel in [&mut audio.left, &mut audio.right] {
        channel.truncate(points.end as usize);
        channel.splice(0..0, std::iter::repeat_n(0.0, silence));
    }
    let looping = LoopPoints {
        start,
        end: points.end + silence as u32,
    };
    let godot = GodotLoop::Offset {
        millis,
        frame: start,
    };
    (audio, Some(looping), Some(godot))
}

/// The smallest offset in whole milliseconds that Godot's player lands on at or after frame
/// `start`, and the frame it lands on.
fn godot_offset(start: u32, rate: f64, single_precision: bool) -> (u32, u32) {
    let mut millis = (start as f64 * 1000.0 / rate) as u32;
    while godot_landing(millis, rate, single_precision) < start {
        millis += 1;
    }
    (millis, godot_landing(millis, rate, single_precision))
}

/// The frame Godot's player goes to for an offset of `millis`: it truncates offset × rate,
/// with the offset held in a 32-bit float when `single_precision`.
fn godot_landing(millis: u32, rate: f64, single_precision: bool) -> u32 {
    let seconds = millis as f64 / 1000.0;
    let seconds = if single_precision {
        seconds as f32 as f64
    } else {
        seconds
    };
    (seconds * rate) as u32
}

//! Stereo WAV files, 16-bit PCM or 32-bit float, with optional loop points in a `smpl` chunk
//! (what Godot's "Loop Mode: Detect From WAV" reads).

use crate::offline::Rendered;
use anyhow::{Context, Result, bail};
use std::path::Path;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WavFormat {
    /// 16-bit integer PCM, rounded and clipped at full scale: what games usually import.
    #[default]
    Pcm16,
    Float32,
}

impl WavFormat {
    pub fn label(self) -> &'static str {
        match self {
            WavFormat::Pcm16 => "16-bit PCM",
            WavFormat::Float32 => "32-bit float",
        }
    }
}

/// A forward loop in sample frames from the file's start: each repeat plays `start..end`
/// again. The file holds one more frame at `end`, a copy of the frame at `start`, because
/// Godot's player reads the frame at the loop end before it wraps (it plays `start + 1`
/// through `end` on each repeat), so the copy makes its wrap seamless.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoopPoints {
    pub start: u32,
    pub end: u32,
}

impl LoopPoints {
    pub fn frames(&self) -> u32 {
        self.end - self.start
    }
}

/// Writes `audio` as a stereo WAV file, with a `smpl` chunk holding `looping` if given.
pub fn write_wav(
    audio: &Rendered,
    path: &Path,
    format: WavFormat,
    looping: Option<LoopPoints>,
) -> Result<()> {
    let bytes = wav_bytes(audio, format, looping)?;
    std::fs::write(path, bytes).with_context(|| format!("cannot write {}", path.display()))
}

/// The file's bytes: RIFF header, `fmt `, optional `smpl`, then `data`.
fn wav_bytes(audio: &Rendered, format: WavFormat, looping: Option<LoopPoints>) -> Result<Vec<u8>> {
    let rate = audio.sample_rate.round() as u32;
    let (tag, bytes_per_sample): (u16, u32) = match format {
        WavFormat::Pcm16 => (1, 2),
        WavFormat::Float32 => (3, 4),
    };
    let frames = audio.frames() as u64;
    let data_len = frames * 2 * bytes_per_sample as u64;
    let smpl_len: u32 = 60;
    let riff_len = 4 + (8 + 16) + looping.map_or(0, |_| 8 + smpl_len as u64) + 8 + data_len;
    if riff_len > u32::MAX as u64 {
        bail!("the audio is too long for a WAV file");
    }
    if let Some(points) = looping
        && !(points.start < points.end && (points.end as u64) < frames)
    {
        bail!(
            "loop {}..{} does not fit {frames} frames with its copy of the first",
            points.start,
            points.end
        );
    }

    let mut out = Vec::with_capacity(riff_len as usize + 8);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(riff_len as u32).to_le_bytes());
    out.extend_from_slice(b"WAVE");

    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&tag.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2 * bytes_per_sample).to_le_bytes());
    out.extend_from_slice(&((2 * bytes_per_sample) as u16).to_le_bytes());
    out.extend_from_slice(&((8 * bytes_per_sample) as u16).to_le_bytes());

    if let Some(points) = looping {
        out.extend_from_slice(b"smpl");
        out.extend_from_slice(&smpl_len.to_le_bytes());
        let period_ns = (1e9 / audio.sample_rate).round() as u32;
        // Manufacturer, product, sample period, MIDI unity note (middle C), pitch fraction,
        // SMPTE format and offset, one loop, no sampler data.
        for value in [0, 0, period_ns, 60, 0, 0, 0, 1, 0] {
            out.extend_from_slice(&value.to_le_bytes());
        }
        // The loop: cue id, forward, start, end, no fraction, endless.
        for value in [0, 0, points.start, points.end, 0, 0] {
            out.extend_from_slice(&value.to_le_bytes());
        }
    }

    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data_len as u32).to_le_bytes());
    for (&l, &r) in audio.left.iter().zip(&audio.right) {
        for sample in [l, r] {
            match format {
                WavFormat::Pcm16 => {
                    let value = (sample.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16;
                    out.extend_from_slice(&value.to_le_bytes());
                }
                WavFormat::Float32 => out.extend_from_slice(&sample.to_le_bytes()),
            }
        }
    }
    Ok(out)
}

/// The first loop of a WAV file's `smpl` chunk, if it has one.
pub fn read_loop_points(path: &Path) -> Result<Option<LoopPoints>> {
    let bytes = std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        bail!("{} is not a WAV file", path.display());
    }
    let u32_at = |at: usize| -> Option<u32> {
        Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
    };
    let mut at = 12;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let len = u32_at(at + 4).unwrap_or(0) as usize;
        let body = at + 8;
        if id == b"smpl" {
            let loops = u32_at(body + 28).unwrap_or(0);
            if loops == 0 {
                return Ok(None);
            }
            let first = body + 36;
            let (Some(start), Some(end)) = (u32_at(first + 8), u32_at(first + 12)) else {
                bail!("{}: its smpl chunk is cut short", path.display());
            };
            return Ok(Some(LoopPoints { start, end }));
        }
        at = body + len + (len & 1);
    }
    Ok(None)
}

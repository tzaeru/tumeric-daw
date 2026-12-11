//! The LAME tag: an Info (or Xing) header in the first, silent frame of a LAME MP3, with
//! LAME's extension, which holds the encoder delay and padding that gapless decoders trim.

use anyhow::{Context, Result};

/// Frames a gapless decoder drops at the start and the end of the decoded stream, as the LAME
/// tag gives them. (Decoders also drop their own delay of 529 frames, which is not counted.)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gapless {
    pub delay: u32,
    pub padding: u32,
}

/// The largest delay or padding the tag's 12-bit fields hold.
const MAX_FIELD: u32 = 4095;

/// Offsets into LAME's extension.
const DELAY_AND_PADDING: usize = 21;
const TAG_CRC: usize = 34;

/// The delay and padding in the LAME tag of `mp3`, a whole file (after any ID3v2 tag) or its
/// first frame; `None` if it has no LAME tag.
pub fn read_gapless(mp3: &[u8]) -> Option<Gapless> {
    let frame = &mp3[id3v2_length(mp3)..];
    let at = extension(frame)? + DELAY_AND_PADDING;
    frame.get(at..at + 3).map(gapless)
}

/// The delay and padding in their two 12-bit fields.
fn gapless(field: &[u8]) -> Gapless {
    Gapless {
        delay: (field[0] as u32) << 4 | (field[1] as u32) >> 4,
        padding: (field[1] as u32 & 0xF) << 8 | field[2] as u32,
    }
}

/// Adds `before` frames to the delay and `after` to the padding of the LAME tag in `frame`,
/// and updates the tag's checksum.
pub(crate) fn extend_gapless(frame: &mut [u8], before: usize, after: usize) -> Result<()> {
    let start = extension(frame).context("LAME wrote no LAME tag")?;
    let at = start + DELAY_AND_PADDING;
    let old = gapless(&frame[at..at + 3]);
    let new = Gapless {
        delay: old.delay + before as u32,
        padding: old.padding + after as u32,
    };
    // LAME 3.100's delay is 576 and its padding under 1728, so with up to
    // `MAX_CONTEXT_FRAMES` (1152) on either side both stay within 12 bits.
    debug_assert!(
        new.delay <= MAX_FIELD && new.padding <= MAX_FIELD,
        "{new:?}"
    );
    frame[at] = (new.delay >> 4) as u8;
    frame[at + 1] = ((new.delay & 0xF) << 4 | new.padding >> 8) as u8;
    frame[at + 2] = new.padding as u8;
    let crc = crc16(&frame[..start + TAG_CRC]);
    frame[start + TAG_CRC..start + TAG_CRC + 2].copy_from_slice(&crc.to_be_bytes());
    Ok(())
}

/// Where LAME's extension starts in `frame`, after the Info header's optional fields.
fn extension(frame: &[u8]) -> Option<usize> {
    // The header follows the frame header and side information: 4 + 32 bytes for MPEG-1
    // stereo, 4 + 17 for MPEG-1 mono or MPEG-2 stereo, 4 + 9 for MPEG-2 mono.
    let header = [36, 21, 13]
        .into_iter()
        .find(|&at| matches!(frame.get(at..at + 4), Some(b"Info" | b"Xing")))?;
    let flags = u32::from_be_bytes(frame.get(header + 4..header + 8)?.try_into().ok()?);
    // Frame count, byte count, seek table and quality, each present when its flag is set.
    let optional: usize = [(1, 4), (2, 4), (4, 100), (8, 4)]
        .into_iter()
        .filter(|(flag, _)| flags & flag != 0)
        .map(|(_, length)| length)
        .sum();
    let at = header + 8 + optional;
    (frame.get(at..at + 4) == Some(b"LAME")).then_some(at)
}

/// The length of an ID3v2 tag at the start of `bytes`, 0 if there is none.
fn id3v2_length(bytes: &[u8]) -> usize {
    match bytes {
        [b'I', b'D', b'3', _, _, flags, size @ ..] if size.len() >= 4 => {
            let size = size[..4]
                .iter()
                .fold(0, |n, &b| n << 7 | (b & 0x7F) as usize);
            let footer = if flags & 0x10 != 0 { 10 } else { 0 };
            (10 + size + footer).min(bytes.len())
        }
        _ => 0,
    }
}

/// CRC-16 with the polynomial 0x8005, bit-reversed and starting from 0, as the tag uses.
fn crc16(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0, |crc, &byte| {
        (0..8).fold(crc ^ byte as u16, |crc, _| {
            if crc & 1 != 0 {
                crc >> 1 ^ 0xA001
            } else {
                crc >> 1
            }
        })
    })
}

//! Ogg Vorbis at a quality level (variable bitrate).

use crate::Stereo;
use anyhow::{Context, Result, bail};
use std::num::{NonZeroU8, NonZeroU32};
use vorbis_rs::{VorbisBitrateManagementStrategy, VorbisEncoderBuilder};

/// Frames handed to the encoder at a time. libvorbis calls 1024 reasonable; much larger
/// blocks slow it down.
const BLOCK: usize = 4096;
/// The stream's serial number. Ogg asks for a random one so that streams can be chained into
/// one file; an export holds a single stream, and a fixed serial makes the same audio encode
/// to the same bytes.
const SERIAL: i32 = 0x544d_4d31;

/// Encodes `audio` at `quality`, Vorbis's -1 (smallest) to 10 (best); 6 averages about
/// 190 kbit/s for stereo music. `comments` become the stream's `NAME=value` tags. The last
/// page's sample position marks the exact length, so decoders play exactly `audio`. `stop`
/// is asked between blocks; when it says so, encoding ends with a "cancelled" error.
pub fn encode_vorbis(
    sample_rate: u32,
    audio: Stereo,
    quality: f32,
    comments: &[(&str, String)],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<u8>> {
    if !(-1.0..=10.0).contains(&quality) {
        bail!("Vorbis quality {quality} is outside -1 to 10");
    }
    let rate = NonZeroU32::new(sample_rate).context("a sample rate of 0 Hz")?;
    let stereo = NonZeroU8::new(2).expect("two channels");
    let mut builder = VorbisEncoderBuilder::new_with_serial(rate, stereo, Vec::new(), SERIAL);
    builder.bitrate_management_strategy(VorbisBitrateManagementStrategy::QualityVbr {
        target_quality: quality / 10.0,
    });
    for (name, value) in comments {
        builder.comment_tag(*name, value.as_str())?;
    }
    let mut encoder = builder.build().context("cannot start the Vorbis encoder")?;
    for (left, right) in audio.left.chunks(BLOCK).zip(audio.right.chunks(BLOCK)) {
        if stop() {
            bail!("cancelled");
        }
        encoder.encode_audio_block([left, right])?;
    }
    Ok(encoder.finish()?)
}

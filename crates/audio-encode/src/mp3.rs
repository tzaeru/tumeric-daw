//! MP3 through LAME: joint stereo, variable bitrate at a V level, with a LAME tag for
//! gapless decoding.

use crate::Stereo;
use crate::lame_tag::extend_gapless;
use anyhow::{Context, Result, bail};
use mp3lame_encoder::{
    Builder, DualPcm, FlushGap, Mode, Quality, VbrMode, max_required_buffer_size,
};
use std::num::NonZeroU32;

/// The most frames of context [`encode_mp3`] takes on either side: one MP3 frame, which
/// covers the encoder's transform windows. The tag's delay and padding fields, which also
/// hold LAME's own, have room for little more than two.
pub const MAX_CONTEXT_FRAMES: usize = 1152;
/// The sample rates MPEG audio has (MPEG-1, 2 and 2.5), which LAME encodes at unchanged.
pub const MP3_SAMPLE_RATES: [u32; 9] = [
    8_000, 11_025, 12_000, 16_000, 22_050, 24_000, 32_000, 44_100, 48_000,
];
/// Frames handed to the encoder at a time.
const BLOCK: usize = 8192;
/// The output of a final flush at most.
const FLUSH_BYTES: usize = 7200;

/// Encodes `audio` at LAME's VBR level `vbr`: 0 (best, about 245 kbit/s) to 9; 2 averages
/// about 190 kbit/s. The samples are rounded to 16 bits and clipped at full scale. The sample
/// rate must be one of [`MP3_SAMPLE_RATES`]. `stop` is asked
/// between blocks; when it says so, encoding ends with a "cancelled" error.
///
/// `before` and `after` are encoded around `audio` and added to the tag's delay and padding,
/// so gapless decoders play only `audio`. Given what plays around it when it loops, its
/// edges are coded like the middle of the music: coded against the silence beyond the file
/// instead, a loop's seam has errors some 7 dB above the worst elsewhere, a click.
pub fn encode_mp3(
    sample_rate: u32,
    audio: Stereo,
    vbr: u8,
    (before, after): (Stereo, Stereo),
    stop: &dyn Fn() -> bool,
) -> Result<Vec<u8>> {
    check_mp3_rate(sample_rate)?;
    if before.frames() > MAX_CONTEXT_FRAMES || after.frames() > MAX_CONTEXT_FRAMES {
        bail!("at most {MAX_CONTEXT_FRAMES} frames of context on either side");
    }
    let mut builder = Builder::new().context("cannot start LAME")?;
    builder.set_num_channels(2)?;
    builder.set_sample_rate(sample_rate)?;
    builder.set_output_sample_rate(NonZeroU32::new(sample_rate))?;
    builder.set_mode(Mode::JointStereo)?;
    builder.set_vbr_mode(VbrMode::Mtrh)?;
    builder.set_vbr_quality(vbr_level(vbr)?)?;
    builder.set_quality(Quality::NearBest)?;
    builder.set_to_write_vbr_tag(true)?;
    let mut encoder = builder.build().context("cannot start LAME")?;

    let mut mp3 = Vec::new();
    let (mut left16, mut right16) = (Vec::with_capacity(BLOCK), Vec::with_capacity(BLOCK));
    for part in [before, audio, after] {
        for (left, right) in part.left.chunks(BLOCK).zip(part.right.chunks(BLOCK)) {
            if stop() {
                bail!("cancelled");
            }
            to_pcm16(left, &mut left16);
            to_pcm16(right, &mut right16);
            mp3.reserve(max_required_buffer_size(left.len()));
            let block = DualPcm {
                left: &left16[..],
                right: &right16[..],
            };
            encoder.encode_to_vec(block, &mut mp3)?;
        }
    }
    mp3.reserve(FLUSH_BYTES);
    encoder.flush_to_vec::<FlushGap>(&mut mp3)?;

    // LAME left the tag's frame blank at the start; it is complete only now.
    let mut tag = Vec::with_capacity(encoder.lame_tag_size());
    encoder
        .lame_tag_encode_to_vec(&mut tag)
        .context("LAME wrote no LAME tag")?;
    extend_gapless(&mut tag, before.frames(), after.frames())?;
    mp3.get_mut(..tag.len())
        .context("the MP3 is shorter than its tag")?
        .copy_from_slice(&tag);
    Ok(mp3)
}

/// `samples` as 16-bit PCM, rounded and clipped at full scale, into `pcm`. LAME is fed 16-bit
/// samples, as its own front end feeds it from WAV files: given float samples, its VBR
/// spends a quarter fewer bits on steady tones, with errors some 15 dB larger, and at 44.1 kHz
/// codes a loop's first 15 ms worse than the same music elsewhere (measured).
fn to_pcm16(samples: &[f32], pcm: &mut Vec<i16>) {
    pcm.clear();
    pcm.extend(
        samples
            .iter()
            .map(|s| (s.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16),
    );
}

/// Fails, naming the rates there are, unless MP3 has `sample_rate`.
pub fn check_mp3_rate(sample_rate: u32) -> Result<()> {
    if MP3_SAMPLE_RATES.contains(&sample_rate) {
        return Ok(());
    }
    let rates: Vec<String> = MP3_SAMPLE_RATES.iter().map(|r| r.to_string()).collect();
    bail!(
        "MP3 has no {sample_rate} Hz: its sample rates are {} Hz",
        rates.join(", ")
    )
}

fn vbr_level(level: u8) -> Result<Quality> {
    Ok(match level {
        0 => Quality::Best,
        1 => Quality::SecondBest,
        2 => Quality::NearBest,
        3 => Quality::VeryNice,
        4 => Quality::Nice,
        5 => Quality::Good,
        6 => Quality::Decent,
        7 => Quality::Ok,
        8 => Quality::SecondWorst,
        9 => Quality::Worst,
        _ => bail!("MP3 VBR level {level} is outside 0 to 9"),
    })
}

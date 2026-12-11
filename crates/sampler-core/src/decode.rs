//! Reading wav, flac, mp3, Ogg Vorbis and aiff files into [`SampleData`] with symphonia. Runs
//! off the audio thread.

use std::fmt;
use std::fs::File;
use std::path::Path;

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_NULL, DecoderOptions};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

use crate::sample::{Frames, SampleData};

/// Longest file the sampler loads: a stereo file this long takes about 700 MB at 48 kHz.
pub const MAX_SECONDS: f64 = 30.0 * 60.0;

/// Why a zone has no sound. Shown in the editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadError {
    NoFile,
    Missing,
    Unreadable(String),
    Empty,
    TooLong,
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::NoFile => write!(f, "no file chosen"),
            LoadError::Missing => write!(f, "file not found"),
            LoadError::Unreadable(why) => write!(f, "cannot read: {why}"),
            LoadError::Empty => write!(f, "the file has no audio"),
            LoadError::TooLong => write!(f, "longer than {} minutes", MAX_SECONDS / 60.0),
        }
    }
}

/// The extensions the decoder handles, lower case.
const AUDIO_EXTENSIONS: [&str; 7] = ["wav", "wave", "flac", "mp3", "ogg", "aif", "aiff"];

pub fn is_audio_file(path: &Path) -> bool {
    path.extension().and_then(|x| x.to_str()).is_some_and(|x| {
        AUDIO_EXTENSIONS
            .iter()
            .any(|known| x.eq_ignore_ascii_case(known))
    })
}

/// Decodes a whole file, up to [`MAX_SECONDS`] long. Mono stays mono; files with more than
/// two channels keep their first two.
pub fn decode_file(path: &Path) -> Result<SampleData, LoadError> {
    decode_file_up_to(path, MAX_SECONDS)
}

/// [`decode_file`] for files up to `max_seconds` long: a longer one is refused
/// ([`LoadError::TooLong`]) as soon as its header, or else its decoding, gets past that.
pub fn decode_file_up_to(path: &Path, max_seconds: f64) -> Result<SampleData, LoadError> {
    if path.as_os_str().is_empty() {
        return Err(LoadError::NoFile);
    }
    let file = File::open(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => LoadError::Missing,
        _ => LoadError::Unreadable(e.to_string()),
    })?;
    let max_frames = |sample_rate: u32| (max_seconds * sample_rate as f64) as usize;
    let unreadable = |e: SymphoniaError| LoadError::Unreadable(e.to_string());

    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(extension) = path.extension().and_then(|x| x.to_str()) {
        hint.with_extension(extension);
    }
    let format_options = FormatOptions {
        enable_gapless: true,
        ..Default::default()
    };
    let probed = setup(|| {
        symphonia::default::get_probe().format(
            &hint,
            stream,
            &format_options,
            &MetadataOptions::default(),
        )
    })?
    .map_err(unreadable)?;
    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or(LoadError::Empty)?;
    let track_id = track.id;
    let mut sample_rate = track.codec_params.sample_rate.unwrap_or(0);
    let mut channels = track.codec_params.channels.map_or(0, |c| c.count());
    let expected_frames = track.codec_params.n_frames.unwrap_or(0) as usize;
    if sample_rate > 0 && expected_frames > max_frames(sample_rate) {
        return Err(LoadError::TooLong);
    }
    let mut decoder = setup(|| {
        symphonia::default::get_codecs().make(&track.codec_params, &DecoderOptions::default())
    })?
    .map_err(unreadable)?;

    let mut frames: Option<Frames> = None;
    let mut buffer: Option<SampleBuffer<f32>> = None;
    loop {
        let packet = match format.next_packet() {
            Ok(packet) => packet,
            Err(SymphoniaError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                break;
            }
            Err(SymphoniaError::ResetRequired) => break,
            Err(e) => return Err(unreadable(e)),
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            // A damaged packet is skipped, as players do.
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(e) => return Err(unreadable(e)),
        };
        let spec = *decoded.spec();
        sample_rate = spec.rate;
        channels = spec.channels.count();
        let needed = decoded.capacity() as u64;
        let buffer = match &mut buffer {
            Some(b) if b.capacity() as u64 >= needed * channels as u64 => b,
            _ => buffer.insert(SampleBuffer::new(needed, spec)),
        };
        buffer.copy_interleaved_ref(decoded);
        // Reserved once from the frame count the file announces, so a long file is never
        // copied while it grows.
        let frames = frames.get_or_insert_with(|| match channels {
            1 => Frames::Mono(Vec::with_capacity(expected_frames)),
            _ => Frames::Stereo(Vec::with_capacity(expected_frames)),
        });
        append(frames, buffer.samples(), channels);
        if frames.len() > max_frames(sample_rate) {
            return Err(LoadError::TooLong);
        }
    }
    match frames {
        Some(mut frames) if !frames.is_empty() && sample_rate > 0 => {
            // In case the file announced more frames than it has.
            match &mut frames {
                Frames::Mono(samples) => samples.shrink_to_fit(),
                Frames::Stereo(pairs) => pairs.shrink_to_fit(),
            }
            Ok(SampleData::from_frames(sample_rate, channels, frames))
        }
        _ => Err(LoadError::Empty),
    }
}

/// Runs a step of symphonia's setup, reading the header or making the decoder, with a panic
/// turned into an error: symphonia panics on some malformed headers, such as a WAV file
/// claiming 0 Hz, which makes a time base with a denominator of 0.
fn setup<T>(step: impl FnOnce() -> T) -> Result<T, LoadError> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(step)).map_err(|payload| {
        let what = payload
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_default();
        LoadError::Unreadable(if what.contains("TimeBase") {
            "its header gives a sample rate of 0 Hz".into()
        } else {
            format!("the decoder failed: {what}")
        })
    })
}

/// Adds interleaved samples; a mono file that turns stereo midway becomes stereo.
fn append(frames: &mut Frames, interleaved: &[f32], channels: usize) {
    if channels > 1
        && let Frames::Mono(samples) = frames
    {
        *frames = Frames::Stereo(samples.iter().map(|&s| [s, s]).collect());
    }
    match (frames, channels) {
        (_, 0) => {}
        (Frames::Mono(samples), _) => samples.extend_from_slice(interleaved),
        (Frames::Stereo(pairs), 1) => pairs.extend(interleaved.iter().map(|&s| [s, s])),
        (Frames::Stereo(pairs), _) => {
            pairs.extend(interleaved.chunks_exact(channels).map(|f| [f[0], f[1]]))
        }
    }
}

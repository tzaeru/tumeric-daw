//! Test-signal generators for exercising effects without an instrument.

use anyhow::{Result, anyhow, bail};
use sampler_core::{Frames, LoadError};
use song::{SignalKind, TestSignal};
use std::f64::consts::TAU;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::SystemTime;

/// A running generator for one [`TestSignal`]. Construct on the main thread (audio files are
/// decoded and resampled there); [`fill`](Self::fill) is real-time safe.
pub struct SignalSource {
    generator: Generator,
    amplitude: f32,
}

enum Generator {
    Sine {
        phase: f64,
        step: f64,
    },
    Sweep {
        start_hz: f64,
        ratio: f64,
        length: u64,
        position: u64,
        phase: f64,
        sample_rate: f64,
    },
    Noise {
        state: u32,
    },
    Impulses {
        period: f64,
        until_next: f64,
    },
    Wav {
        frames: Arc<Vec<[f32; 2]>>,
        position: usize,
    },
}

const NOISE_SEED: u32 = 0x9E37_79B9;
/// Sample rates accepted for audio-file test signals.
const FILE_RATES: std::ops::RangeInclusive<u32> = 1_000..=768_000;
/// The longest audio-file test signal after resampling: about 5.8 minutes at 48 kHz.
const MAX_FILE_FRAMES: u64 = 1 << 24;

impl SignalSource {
    /// Prepares `signal` at `sample_rate`; `files` keeps a file in use from being decoded
    /// again.
    pub fn new(signal: &TestSignal, sample_rate: f64, files: &mut SignalFiles) -> Result<Self> {
        if !signal.amplitude.is_finite() {
            bail!("signal level must be finite");
        }
        let generator = match &signal.kind {
            SignalKind::Sine { hz } if !hz.is_finite() => bail!("sine frequency must be finite"),
            SignalKind::Sine { hz } => Generator::Sine {
                phase: 0.0,
                step: *hz as f64 / sample_rate,
            },
            SignalKind::Sweep {
                start_hz,
                end_hz,
                seconds,
            } => {
                let positive = |v: f32| v > 0.0 && v.is_finite();
                if !(positive(*start_hz) && positive(*end_hz) && positive(*seconds)) {
                    bail!("sweep needs positive frequencies and duration");
                }
                Generator::Sweep {
                    start_hz: *start_hz as f64,
                    ratio: *end_hz as f64 / *start_hz as f64,
                    length: (*seconds as f64 * sample_rate).round().max(1.0) as u64,
                    position: 0,
                    phase: 0.0,
                    sample_rate,
                }
            }
            SignalKind::Noise => Generator::Noise { state: NOISE_SEED },
            SignalKind::Impulses { hz } => {
                if !(*hz > 0.0 && hz.is_finite()) {
                    bail!("impulse rate must be positive");
                }
                Generator::Impulses {
                    period: sample_rate / *hz as f64,
                    until_next: 0.0,
                }
            }
            SignalKind::Wav { path } => Generator::Wav {
                frames: files.load(path, sample_rate)?,
                position: 0,
            },
        };
        Ok(Self {
            generator,
            amplitude: signal.amplitude,
        })
    }

    /// Restarts from the beginning: phase 0, first impulse, start of the sweep or file.
    pub fn reset(&mut self) {
        match &mut self.generator {
            Generator::Sine { phase, .. } => *phase = 0.0,
            Generator::Sweep {
                position, phase, ..
            } => {
                *position = 0;
                *phase = 0.0;
            }
            Generator::Noise { state } => *state = NOISE_SEED,
            Generator::Impulses { until_next, .. } => *until_next = 0.0,
            Generator::Wav { position, .. } => *position = 0,
        }
    }

    /// Writes the next `left.len()` frames.
    pub fn fill(&mut self, left: &mut [f32], right: &mut [f32]) {
        let amplitude = self.amplitude;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let [a, b] = self.next_frame();
            *l = a * amplitude;
            *r = b * amplitude;
        }
    }

    fn next_frame(&mut self) -> [f32; 2] {
        let mono = match &mut self.generator {
            Generator::Sine { phase, step } => {
                let s = (*phase * TAU).sin();
                *phase = (*phase + *step).fract();
                s as f32
            }
            Generator::Sweep {
                start_hz,
                ratio,
                length,
                position,
                phase,
                sample_rate,
            } => {
                let s = (*phase * TAU).sin();
                let progress = *position as f64 / *length as f64;
                *phase = (*phase + *start_hz * ratio.powf(progress) / *sample_rate).fract();
                *position = (*position + 1) % *length;
                if *position == 0 {
                    *phase = 0.0;
                }
                s as f32
            }
            Generator::Noise { state } => {
                // xorshift32: cheap, allocation-free and reproducible.
                *state ^= *state << 13;
                *state ^= *state >> 17;
                *state ^= *state << 5;
                (*state as f64 / u32::MAX as f64 * 2.0 - 1.0) as f32
            }
            Generator::Impulses { period, until_next } => {
                let s = if *until_next <= 0.0 {
                    *until_next += *period;
                    1.0
                } else {
                    0.0
                };
                *until_next -= 1.0;
                s
            }
            Generator::Wav { frames, position } => {
                let frame = frames.get(*position).copied().unwrap_or([0.0; 2]);
                *position = if *position + 1 >= frames.len() {
                    0
                } else {
                    *position + 1
                };
                return frame;
            }
        };
        [mono, mono]
    }
}

/// The signal file last loaded, while a source still plays it. A change of a signal's level
/// or gate rebuilds its source, which then shares the decoded file instead of decoding it
/// again.
#[derive(Default)]
pub struct SignalFiles {
    last: Option<(FileKey, Weak<Vec<[f32; 2]>>)>,
}

/// A file at a rate, as it was on disk.
#[derive(PartialEq)]
struct FileKey {
    path: PathBuf,
    sample_rate: u64,
    modified: Option<SystemTime>,
    length: u64,
}

impl SignalFiles {
    /// The file at `path` as stereo frames at `sample_rate`: the ones already loaded if the
    /// file has not changed and a source still has them, else [`load_audio_file`].
    pub fn load(&mut self, path: &Path, sample_rate: f64) -> Result<Arc<Vec<[f32; 2]>>> {
        let metadata = std::fs::metadata(path).ok();
        let key = FileKey {
            path: path.to_path_buf(),
            sample_rate: sample_rate.to_bits(),
            modified: metadata.as_ref().and_then(|m| m.modified().ok()),
            length: metadata.map_or(0, |m| m.len()),
        };
        if let Some((last, frames)) = &self.last
            && *last == key
            && let Some(frames) = frames.upgrade()
        {
            return Ok(frames);
        }
        let frames = Arc::new(load_audio_file(path, sample_rate)?);
        self.last = Some((key, Arc::downgrade(&frames)));
        Ok(frames)
    }
}

/// Reads an audio file in any format the sampler decodes (WAV, FLAC, MP3, Ogg Vorbis, AIFF)
/// as stereo frames at `sample_rate`, resampling linearly if needed. A file too long for a
/// test signal is refused as soon as its header, or its decoding, gets past the limit.
pub fn load_audio_file(path: &Path, sample_rate: f64) -> Result<Vec<[f32; 2]>> {
    let max_seconds = MAX_FILE_FRAMES as f64 / sample_rate;
    let data = sampler_core::decode_file_up_to(path, max_seconds).map_err(|e| match e {
        LoadError::TooLong => anyhow!(
            "{} is too long for a test signal (over {:.1} minutes)",
            path.display(),
            max_seconds / 60.0
        ),
        e => anyhow!("{}: {e}", path.display()),
    })?;
    if !FILE_RATES.contains(&data.sample_rate) {
        bail!(
            "{} has an implausible sample rate of {} Hz",
            path.display(),
            data.sample_rate
        );
    }
    Ok(resample(data.frames, data.sample_rate as f64, sample_rate))
}

/// `frames` at `to` Hz instead of `from`, interpolated linearly.
fn resample(frames: Frames, from: f64, to: f64) -> Vec<[f32; 2]> {
    if (from - to).abs() < 1e-9 {
        return match frames {
            Frames::Stereo(frames) => frames,
            Frames::Mono(samples) => samples.into_iter().map(|s| [s, s]).collect(),
        };
    }
    let last = frames.len() as i64 - 1;
    let length = ((frames.len() as f64) * to / from).round().max(1.0) as usize;
    (0..length)
        .map(|i| {
            let position = i as f64 * from / to;
            let index = position.floor() as i64;
            let t = (position - index as f64) as f32;
            let a = frames.at(index.min(last));
            let b = frames.at((index + 1).min(last));
            [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
        })
        .collect()
}

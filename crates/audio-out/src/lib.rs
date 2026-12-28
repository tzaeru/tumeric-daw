//! Audio output for the engine: the default cpal device, or a timer thread that renders and
//! discards the audio (null output) for silent automated runs.
//!
//! A driver error does not end playback. After the stream reports one, the next
//! [`AudioOutput::poll`] takes the engine back, keeps it running on a silent timer thread
//! (commands, meters and plugins carry on) and reopens the default device, retrying with
//! backoff until it opens. Underruns that cpal recovers from itself are only counted, unless
//! nothing plays between them.
//!
//! The device's audio thread runs with real-time priority, which the kernel takes back by
//! killing the process if the thread runs too long without blocking; `rt_guard` asks for the
//! one and keeps it within the other.
//!
//! ```no_run
//! # fn main() -> anyhow::Result<()> {
//! let plan = audio_out::OutputPlan::new(audio_out::OutputOptions::default())?;
//! let (mut handle, engine) = engine::create(engine::EngineConfig::new(plan.sample_rate()));
//! let gain = audio_out::MasterGain::new(0.0);
//! let mut output = plan.start(engine, gain.clone());
//! // Every GUI frame:
//! output.poll();
//! let line = output.status().to_string();
//! // On exit, drop the output (and with it the engine) before the handle.
//! drop(output);
//! # Ok(()) }
//! ```

mod rt_guard;

use anyhow::{Context, Result, anyhow};
use cpal::ErrorKind;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use engine::Engine;
use rt_guard::RtGuard;
use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const NULL_RATE: f64 = 48_000.0;
/// Largest callback the i16 path converts at once (it renders in pieces beyond that).
const CONVERT_FRAMES: usize = 4096;
const FIRST_RETRY: Duration = Duration::from_millis(200);
const MAX_RETRY: Duration = Duration::from_secs(5);
/// How long the device may keep quiet before cpal looks what state it is in.
const DEVICE_TIMEOUT: Duration = Duration::from_secs(2);
/// Underruns in a row, with nothing played in between, that mean the device is gone.
const DEAD_AFTER: u32 = 20;
/// How long a stopped driver gets to hand the engine back.
const RETURN_TIMEOUT: Duration = Duration::from_secs(2);

/// The master volume, shared with the audio callback.
#[derive(Clone)]
pub struct MasterGain(Arc<AtomicU32>);

impl MasterGain {
    pub fn new(db: f32) -> Self {
        let gain = Self(Arc::new(AtomicU32::new(0)));
        gain.set_db(db);
        gain
    }

    /// -60 dB and below is silence.
    pub fn set_db(&self, db: f32) {
        self.set_linear(if db <= -60.0 {
            0.0
        } else {
            10f32.powf(db / 20.0)
        });
    }

    pub fn set_linear(&self, gain: f32) {
        self.0.store(gain.max(0.0).to_bits(), Ordering::Relaxed);
    }

    pub fn linear(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
}

/// Applies the master gain and a hard clip at full scale, so a misbehaving plugin cannot
/// blast the speakers. NaN and infinite samples (which `clamp` would pass or turn into full
/// scale) become silence.
fn finish(samples: &mut [f32], gain: f32) {
    for s in samples {
        let v = *s * gain;
        *s = if v.is_finite() {
            v.clamp(-1.0, 1.0)
        } else {
            0.0
        };
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutputOptions {
    /// Render on a timer thread and discard the audio instead of opening a device.
    pub null_audio: bool,
    /// Frames per callback to ask the device for, clamped to its supported range; `None`
    /// keeps the device default. Falls back to the default if the device refuses.
    pub buffer_frames: Option<u32>,
}

impl Default for OutputOptions {
    fn default() -> Self {
        Self {
            null_audio: false,
            buffer_frames: Some(512),
        }
    }
}

/// Where audio goes, chosen before the engine exists because it fixes the sample rate.
pub struct OutputPlan {
    options: OutputOptions,
    device: Option<DeviceChoice>,
}

impl OutputPlan {
    /// The default output device at its default rate, or the null output.
    pub fn new(options: OutputOptions) -> Result<Self> {
        let device = if options.null_audio {
            None
        } else {
            Some(DeviceChoice::default_device(None)?)
        };
        Ok(Self { options, device })
    }

    pub fn sample_rate(&self) -> f64 {
        self.device
            .as_ref()
            .map_or(NULL_RATE, |d| d.supported.sample_rate() as f64)
    }

    /// Starts rendering `engine`, which lives on the audio thread from now on. If the device
    /// cannot be opened, the output starts out recovering: the engine runs silently and
    /// [`AudioOutput::poll`] keeps trying to open the device.
    pub fn start(self, engine: Engine, gain: MasterGain) -> AudioOutput {
        let sample_rate = self.sample_rate();
        let mut output = AudioOutput::idle(self.options, gain, sample_rate);
        let started = match self.device {
            Some(choice) => choice.start(engine, &output),
            None => Ok(null_driver(engine, sample_rate)),
        };
        output.install(started);
        output
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioState {
    Running,
    /// The stream failed or could not be opened; the engine runs silently while the device
    /// is reopened with backoff.
    Recovering,
    /// The audio thread never handed the engine back. Nothing plays until restart.
    Lost,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AudioStatus {
    pub state: AudioState,
    /// The last stream error or failed reopen.
    pub last_error: Option<String>,
    /// Times the output was reopened after an error.
    pub recoveries: u32,
    /// Underruns the driver recovered from by itself.
    pub xruns: u32,
    /// Callbacks played as silence because the engine could not keep up (see `rt_guard`).
    pub overloads: u32,
}

/// One line for a status bar, e.g. "audio recovered after an error ×2: …".
impl fmt::Display for AudioStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.state, self.recoveries) {
            (AudioState::Running, 0) => f.write_str("audio ok")?,
            (AudioState::Running, n) => write!(f, "audio recovered after an error ×{n}")?,
            (AudioState::Recovering, _) => f.write_str("audio interrupted, reopening")?,
            (AudioState::Lost, _) => f.write_str("audio stopped")?,
        }
        if self.xruns > 0 {
            write!(f, ", {} xruns", self.xruns)?;
        }
        if self.overloads > 0 {
            write!(f, ", {} overloads", self.overloads)?;
        }
        match &self.last_error {
            Some(error) if self.state != AudioState::Running || self.recoveries > 0 => {
                write!(f, ": {error}")
            }
            _ => Ok(()),
        }
    }
}

/// A running output. Dropping it stops the audio and drops the engine on this thread.
pub struct AudioOutput {
    /// Holds the engine; `None` only when it was lost.
    driver: Option<Driver>,
    null_target: bool,
    buffer_frames: Option<u32>,
    gain: MasterGain,
    shared: Arc<Shared>,
    /// The device (or null output) in use, e.g. "Speakers, 48000 Hz, 2 ch, 512-frame buffer".
    pub description: String,
    sample_rate: f64,
    retry: Option<Retry>,
    recoveries: u32,
    last_error: Option<String>,
    /// Test hook: opening fails this many more times.
    refuse_starts: u32,
}

struct Retry {
    at: Instant,
    delay: Duration,
}

impl AudioOutput {
    /// An output without a driver yet.
    fn idle(options: OutputOptions, gain: MasterGain, sample_rate: f64) -> Self {
        Self {
            driver: None,
            null_target: options.null_audio,
            buffer_frames: options.buffer_frames,
            gain,
            shared: Arc::new(Shared::default()),
            description: String::new(),
            sample_rate,
            retry: None,
            recoveries: 0,
            last_error: None,
            refuse_starts: 0,
        }
    }

    /// Recovers from stream errors and retries reopening. Call it regularly (every GUI
    /// frame); it returns at once when there is nothing to do.
    pub fn poll(&mut self) {
        if self.shared.failed.load(Ordering::Acquire) && self.retry.is_none() {
            let Some(engine) = self.take_engine() else {
                return;
            };
            // The failed stream is gone, so its error callback cannot race these.
            let error = self.shared.error.lock().ok().and_then(|mut e| e.take());
            self.shared.failed.store(false, Ordering::Release);
            self.last_error = Some(error.unwrap_or_else(|| "audio stream failed".into()));
            self.driver = Some(null_driver(engine, self.sample_rate).0);
            self.retry = Some(Retry {
                at: Instant::now(),
                delay: Duration::ZERO,
            });
        }
        if self.retry.as_ref().is_some_and(|r| Instant::now() >= r.at) {
            self.reopen();
        }
    }

    /// Reopens the output on the next [`poll`](Self::poll), as after a stream error with
    /// `reason`.
    pub fn restart(&self, reason: &str) {
        self.shared.fail(reason.to_owned());
    }

    pub fn status(&self) -> AudioStatus {
        AudioStatus {
            state: match (&self.driver, &self.retry) {
                (None, _) => AudioState::Lost,
                (Some(_), Some(_)) => AudioState::Recovering,
                (Some(_), None) => AudioState::Running,
            },
            last_error: self.last_error.clone(),
            recoveries: self.recoveries,
            xruns: self.shared.xruns.load(Ordering::Relaxed),
            overloads: self.shared.overloads.load(Ordering::Relaxed),
        }
    }

    /// Stops the current driver and returns the engine; without it the output is lost.
    fn take_engine(&mut self) -> Option<Engine> {
        let engine = self.driver.take()?.stop();
        if engine.is_none() {
            self.last_error = Some("the audio thread did not hand the engine back".into());
            self.retry = None;
        }
        engine
    }

    fn reopen(&mut self) {
        let Some(engine) = self.take_engine() else {
            return;
        };
        let started = if self.refuse_starts > 0 {
            self.refuse_starts -= 1;
            Err(Box::new(Failed {
                engine: Some(engine),
                error: anyhow!("refused by the test hook"),
            }))
        } else if self.null_target {
            Ok(null_driver(engine, self.sample_rate))
        } else {
            match DeviceChoice::default_device(Some(self.sample_rate as u32)) {
                Ok(choice) => choice.start(engine, self),
                Err(error) => Err(Box::new(Failed {
                    engine: Some(engine),
                    error,
                })),
            }
        };
        self.install(started);
    }

    /// Puts a started driver in place, or runs the engine silently and schedules a retry.
    fn install(&mut self, started: Started) {
        match started {
            Ok((driver, description)) => {
                self.driver = Some(driver);
                self.description = description;
                if self.retry.take().is_some() {
                    self.recoveries += 1;
                }
            }
            Err(failed) => {
                let Failed { engine, error } = *failed;
                self.last_error = Some(format!("{error:#}"));
                let Some(engine) = engine else {
                    self.retry = None;
                    return;
                };
                self.driver = Some(null_driver(engine, self.sample_rate).0);
                let delay = self
                    .retry
                    .as_ref()
                    .map_or(FIRST_RETRY, |r| r.delay * 2)
                    .clamp(FIRST_RETRY, MAX_RETRY);
                self.retry = Some(Retry {
                    at: Instant::now() + delay,
                    delay,
                });
            }
        }
    }
}

impl Drop for AudioOutput {
    fn drop(&mut self) {
        if let Some(driver) = self.driver.take() {
            drop(driver.stop());
        }
    }
}

/// What the error callback and [`AudioOutput::restart`] report to the main thread.
#[derive(Default)]
struct Shared {
    failed: AtomicBool,
    xruns: AtomicU32,
    /// Underruns since the last callback.
    xruns_in_a_row: AtomicU32,
    overloads: AtomicU32,
    error: Mutex<Option<String>>,
}

impl Shared {
    /// The stream's error callback (never the data callback, so it may lock). Underruns are
    /// only counted; cpal restarts the stream after those itself. A sound server that went
    /// away looks like one underrun after another, without end.
    fn report(&self, error: cpal::Error) {
        match error.kind() {
            ErrorKind::Xrun => {
                self.xruns.fetch_add(1, Ordering::Relaxed);
                if self.xruns_in_a_row.fetch_add(1, Ordering::Relaxed) + 1 < DEAD_AFTER {
                    return;
                }
            }
            // The stream plays on: on the new default device, or without the priority.
            ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied => return,
            _ => {}
        }
        // A broken stream repeats its error in a tight loop; keep the first.
        if !self.failed.load(Ordering::Acquire) {
            self.fail(match error.kind() {
                ErrorKind::Xrun => "the sound device stopped".into(),
                _ => error.to_string(),
            });
        }
    }

    fn fail(&self, message: String) {
        if let Ok(mut error) = self.error.lock() {
            *error = Some(message);
        }
        self.failed.store(true, Ordering::Release);
    }
}

/// Holds the engine on the audio thread and sends it home when dropped, which happens when
/// a stream's callback or a null thread ends.
struct EngineSlot {
    engine: Option<Engine>,
    home: mpsc::Sender<Engine>,
}

impl Drop for EngineSlot {
    fn drop(&mut self) {
        if let Some(engine) = self.engine.take() {
            let _ = self.home.send(engine);
        }
    }
}

enum Driver {
    Device {
        stream: cpal::Stream,
        home: mpsc::Receiver<Engine>,
    },
    Null {
        stop: Arc<AtomicBool>,
        thread: JoinHandle<()>,
        home: mpsc::Receiver<Engine>,
    },
}

impl Driver {
    /// Stops the audio and returns the engine, or `None` if it never came back.
    fn stop(self) -> Option<Engine> {
        let home = match self {
            Driver::Device { stream, home } => {
                drop(stream);
                home
            }
            Driver::Null { stop, thread, home } => {
                stop.store(true, Ordering::Release);
                let _ = thread.join();
                home
            }
        };
        home.recv_timeout(RETURN_TIMEOUT).ok()
    }
}

/// A started driver and its description, or the engine back with the reason.
type Started = Result<(Driver, String), Box<Failed>>;

struct Failed {
    engine: Option<Engine>,
    error: anyhow::Error,
}

fn usable(format: cpal::SampleFormat) -> bool {
    matches!(format, cpal::SampleFormat::F32 | cpal::SampleFormat::I16)
}

/// The configuration to play at `rate` with: the one cpal would rather have as a default
/// (stereo, then float), as ALSA lists mono and 16 bits first.
fn config_at(
    configs: impl Iterator<Item = cpal::SupportedStreamConfigRange>,
    rate: u32,
) -> Option<cpal::SupportedStreamConfig> {
    configs
        .filter(|c| usable(c.sample_format()))
        .filter(|c| (c.min_sample_rate()..=c.max_sample_rate()).contains(&rate))
        .max_by(|a, b| a.cmp_default_heuristics(b))
        .map(|c| c.with_sample_rate(rate))
}

struct DeviceChoice {
    device: cpal::Device,
    supported: cpal::SupportedStreamConfig,
    name: String,
}

impl DeviceChoice {
    /// The default output device, at `sample_rate` if given, else at its default rate.
    fn default_device(sample_rate: Option<u32>) -> Result<Self> {
        let device = cpal::default_host()
            .default_output_device()
            .ok_or_else(|| anyhow!("no default audio output device"))?;
        let name = device
            .description()
            .map(|d| d.to_string())
            .unwrap_or_else(|_| "default device".into());
        let default = device
            .default_output_config()
            .context("reading the output device's default configuration")?;
        let rate = sample_rate.unwrap_or(default.sample_rate());
        let supported = if default.sample_rate() == rate && usable(default.sample_format()) {
            default
        } else {
            config_at(device.supported_output_configs()?, rate)
                .ok_or_else(|| anyhow!("{name} cannot play floats or 16 bits at {rate} Hz"))?
        };
        Ok(Self {
            device,
            supported,
            name,
        })
    }

    /// Opens and starts a stream with the requested buffer size, else the default one.
    fn start(self, engine: Engine, output: &AudioOutput) -> Started {
        let channels = self.supported.channels() as usize;
        let mut sizes = Vec::new();
        if let Some(frames) = output.buffer_frames {
            sizes.push(cpal::BufferSize::Fixed(
                match *self.supported.buffer_size() {
                    cpal::SupportedBufferSize::Range { min, max } => frames.clamp(min, max),
                    cpal::SupportedBufferSize::Unknown => frames,
                },
            ));
        }
        sizes.push(cpal::BufferSize::Default);

        let (home_tx, home) = mpsc::channel();
        let mut engine = Some(engine);
        let mut error = anyhow!("no buffer size to try");
        for size in sizes {
            let config = cpal::StreamConfig {
                buffer_size: size,
                ..self.supported.config()
            };
            let mut callback = Callback {
                slot: EngineSlot {
                    engine: engine.take(),
                    home: home_tx.clone(),
                },
                gain: output.gain.clone(),
                channels,
                scratch: Vec::new(),
                sample_rate: config.sample_rate,
                promoted: false,
                guard: RtGuard::default(),
                shared: output.shared.clone(),
            };
            let shared = output.shared.clone();
            let on_error = move |e| shared.report(e);
            let built = match self.supported.sample_format() {
                cpal::SampleFormat::I16 => {
                    callback.scratch = vec![0.0; CONVERT_FRAMES * channels];
                    self.device.build_output_stream(
                        config,
                        move |data: &mut [i16], _: &cpal::OutputCallbackInfo| {
                            callback.render_i16(data)
                        },
                        on_error,
                        Some(DEVICE_TIMEOUT),
                    )
                }
                _ => self.device.build_output_stream(
                    config,
                    move |data: &mut [f32], _: &cpal::OutputCallbackInfo| callback.render(data),
                    on_error,
                    Some(DEVICE_TIMEOUT),
                ),
            };
            let started = built
                .context("opening the audio output stream")
                .and_then(|stream| {
                    stream.play().context("starting the audio output stream")?;
                    Ok(stream)
                });
            match started {
                Ok(stream) => {
                    let buffer = match size {
                        cpal::BufferSize::Fixed(frames) => format!("{frames}-frame buffer"),
                        cpal::BufferSize::Default => "default buffer".into(),
                    };
                    let description = format!(
                        "{}, {} Hz, {channels} ch, {buffer}",
                        self.name, config.sample_rate
                    );
                    return Ok((Driver::Device { stream, home }, description));
                }
                Err(e) => {
                    // The refused callback was dropped, sending the engine back.
                    error = e;
                    engine = home.recv_timeout(RETURN_TIMEOUT).ok();
                    if engine.is_none() {
                        break;
                    }
                }
            }
        }
        Err(Box::new(Failed { engine, error }))
    }
}

/// The cpal data callback's state. Rendering neither allocates nor locks.
struct Callback {
    slot: EngineSlot,
    gain: MasterGain,
    channels: usize,
    /// Float buffer for the i16 path.
    scratch: Vec<f32>,
    sample_rate: u32,
    /// Whether real-time priority was asked for, which the first callback does.
    promoted: bool,
    guard: RtGuard,
    shared: Arc<Shared>,
}

impl Callback {
    fn render(&mut self, data: &mut [f32]) {
        if !std::mem::replace(&mut self.promoted, true) {
            rt_guard::promote((data.len() / self.channels) as u32, self.sample_rate);
        }
        self.shared.xruns_in_a_row.store(0, Ordering::Relaxed);
        let admitted = self.guard.begin();
        match &mut self.slot.engine {
            Some(engine) if admitted => engine.process_interleaved(data, self.channels),
            Some(_) => {
                self.shared.overloads.fetch_add(1, Ordering::Relaxed);
                data.fill(0.0);
            }
            None => data.fill(0.0),
        }
        finish(data, self.gain.linear());
        self.guard.end();
    }

    fn render_i16(&mut self, data: &mut [i16]) {
        let mut scratch = std::mem::take(&mut self.scratch);
        for chunk in data.chunks_mut(scratch.len()) {
            let float = &mut scratch[..chunk.len()];
            self.render(float);
            for (out, s) in chunk.iter_mut().zip(float.iter()) {
                *out = (s * i16::MAX as f32) as i16;
            }
        }
        self.scratch = scratch;
    }
}

fn null_driver(engine: Engine, sample_rate: f64) -> (Driver, String) {
    let (home_tx, home) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let mut slot = EngineSlot {
        engine: Some(engine),
        home: home_tx,
    };
    let thread = {
        let stop = stop.clone();
        std::thread::Builder::new()
            .name("null-audio".into())
            .spawn(move || run_null(&mut slot, sample_rate, &stop))
            .expect("spawning the null audio thread")
    };
    let description = format!("no audio device (null output), {sample_rate} Hz");
    (Driver::Null { stop, thread, home }, description)
}

/// Keeps the engine running at `sample_rate` frames per second of wall-clock time.
fn run_null(slot: &mut EngineSlot, sample_rate: f64, stop: &AtomicBool) {
    const BLOCK: usize = 512;
    let Some(engine) = slot.engine.as_mut() else {
        return;
    };
    let mut buffer = vec![0.0f32; 2 * BLOCK];
    let start = Instant::now();
    let mut done: u64 = 0;
    while !stop.load(Ordering::Acquire) {
        let due = (start.elapsed().as_secs_f64() * sample_rate) as u64;
        // After a stall, skip ahead instead of racing to catch up.
        if due.saturating_sub(done) > sample_rate as u64 {
            done = due - BLOCK as u64;
        }
        while done < due {
            let frames = ((due - done) as usize).min(BLOCK);
            engine.process_interleaved(&mut buffer[..2 * frames], 2);
            done += frames as u64;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::{EngineConfig, EngineHandle};
    use song::{SignalGate, SignalKind, Song, Source, TestSignal, Track, TrackId};

    const TRACK: TrackId = TrackId(1);

    /// A null output playing a sine gated by a held live note.
    fn held_note() -> (EngineHandle, AudioOutput) {
        let plan = OutputPlan::new(OutputOptions {
            null_audio: true,
            ..OutputOptions::default()
        })
        .unwrap();
        let (mut handle, engine) = engine::create(EngineConfig::new(plan.sample_rate()));
        let mut song = Song::new("t");
        let signal = TestSignal {
            kind: SignalKind::Sine { hz: 440.0 },
            amplitude: 0.5,
            gate: SignalGate::Notes,
        };
        song.tracks
            .push(Track::new(TRACK, "sine", Source::TestSignal(signal)));
        handle.sync(&song).unwrap();
        handle.play().unwrap();
        handle.note_on(TRACK, 69, 1.0).unwrap();
        let output = plan.start(engine, MasterGain::new(0.0));
        (handle, output)
    }

    /// The master peak over the next 100 ms.
    fn peak_soon(handle: &EngineHandle) -> f32 {
        handle.master_meter();
        std::thread::sleep(Duration::from_millis(100));
        handle.master_meter().max_peak()
    }

    #[test]
    fn a_device_reopened_at_the_engines_rate_plays_stereo_floats() {
        use cpal::SampleFormat::{F32, I16, I32};
        // What an ALSA device lists: 16 bits before float, mono before stereo.
        let listed = |formats: &'static [cpal::SampleFormat]| {
            formats.iter().flat_map(|&format| {
                (1..=8).map(move |channels| {
                    let buffer = cpal::SupportedBufferSize::Unknown;
                    cpal::SupportedStreamConfigRange::new(channels, 44_100, 96_000, buffer, format)
                })
            })
        };
        let config = config_at(listed(&[I16, I32, F32]), 48_000).unwrap();
        assert_eq!((config.channels(), config.sample_format()), (2, F32));
        assert_eq!(config.sample_rate(), 48_000);
        // 32 bits are not played, though cpal would rather have them than 16.
        let config = config_at(listed(&[I16, I32]), 48_000).unwrap();
        assert_eq!((config.channels(), config.sample_format()), (2, I16));
        assert!(config_at(listed(&[I32]), 48_000).is_none());
        assert!(config_at(listed(&[F32]), 192_000).is_none());
    }

    #[test]
    fn recovery_keeps_the_engine_and_its_held_note_and_backs_off_meanwhile() {
        let (handle, mut output) = held_note();
        assert!(peak_soon(&handle) > 0.4);
        let before = handle.playhead().sample;

        output.restart("simulated driver error");
        output.poll();
        let status = output.status();
        assert_eq!(status.state, AudioState::Running);
        assert_eq!(status.recoveries, 1);
        assert_eq!(status.last_error.as_deref(), Some("simulated driver error"));
        assert_eq!(
            status.to_string(),
            "audio recovered after an error ×1: simulated driver error"
        );
        assert!(peak_soon(&handle) > 0.4, "the held note stopped");
        assert!(handle.playhead().sample > before, "the playhead was reset");

        // While reopening fails the engine renders silently; the second attempt waits
        // FIRST_RETRY, the third twice that.
        output.refuse_starts = 2;
        output.restart("simulated driver error");
        output.poll();
        assert_eq!(output.status().state, AudioState::Recovering);
        assert!(
            peak_soon(&handle) > 0.4,
            "silent fallback stopped the engine"
        );
        output.poll();
        assert_eq!(output.status().state, AudioState::Recovering);
        std::thread::sleep(FIRST_RETRY);
        output.poll();
        assert_eq!(output.status().state, AudioState::Recovering);
        std::thread::sleep(FIRST_RETRY);
        output.poll();
        assert_eq!(output.status().state, AudioState::Recovering);
        std::thread::sleep(FIRST_RETRY + Duration::from_millis(50));
        output.poll();
        let status = output.status();
        assert_eq!(status.state, AudioState::Running);
        assert_eq!(status.recoveries, 2);
        assert!(peak_soon(&handle) > 0.4, "the held note stopped");

        // Underruns are cpal's to mend, until nothing plays between them any more.
        for _ in 1..DEAD_AFTER {
            output.shared.report(ErrorKind::Xrun.into());
        }
        output.shared.report(ErrorKind::RealtimeDenied.into());
        output.poll();
        assert_eq!(output.status().recoveries, 2);
        output.shared.report(ErrorKind::Xrun.into());
        output.poll();
        let status = output.status();
        assert_eq!((status.state, status.recoveries), (AudioState::Running, 3));
        assert_eq!(status.xruns, DEAD_AFTER);
        assert!(peak_soon(&handle) > 0.4, "the held note stopped");
    }
}

//! Rendering on a single thread, faster than real time: whole songs, seamless loops of them,
//! or scripted sessions that play live notes and tweak parameters at exact sample positions.

use crate::wav::LoopPoints;
use crate::{Engine, EngineConfig, EngineEvent, EngineHandle, create};
use anyhow::{Result, bail};
use song::{LoopRegion, Song};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

/// When to stop rendering after the music ends: once no plugin reports any more tail (see
/// [`EngineHandle::tail_frames`]) and the output has stayed silent for a while, or at a cap.
/// The silence that ended the tail is trimmed to [`KEPT_SILENCE_SECONDS`].
#[derive(Clone, Debug)]
pub struct TailOptions {
    /// Output below this level counts as silence.
    pub threshold_db: f32,
    /// Silence that ends the tail. Long enough to wait out the gaps between slow echoes of
    /// plugins that do not report their tail.
    pub silence_seconds: f32,
    /// Stop after this much tail regardless.
    pub max_seconds: f32,
}

impl Default for TailOptions {
    fn default() -> Self {
        Self {
            threshold_db: -90.0,
            silence_seconds: 2.0,
            max_seconds: 30.0,
        }
    }
}

/// Silence left at the end of a rendered tail, after its last audible sample.
pub const KEPT_SILENCE_SECONDS: f64 = 0.1;

#[derive(Clone, Debug)]
pub struct RenderOptions {
    pub sample_rate: f64,
    pub block_size: usize,
    pub plugin_dirs: Vec<PathBuf>,
    pub tail: TailOptions,
    /// Shared with another thread, which can follow [`render_song`] and stop it.
    pub progress: Option<Arc<RenderProgress>>,
}

/// How far [`render_song`] has come, read from another thread, which can also cancel it. Who
/// writes the result to a file reports that too ([`start_encoding`](Self::start_encoding))
/// and stops once [`is_cancelled`](Self::is_cancelled).
#[derive(Debug, Default)]
pub struct RenderProgress {
    /// Frames rendered.
    done: AtomicU64,
    /// Frames up to the end of the last clip (for a loop, of its first pass); 0 until the
    /// render starts.
    music: AtomicU64,
    /// The loop pass being rendered, from 1; 0 when not rendering a loop.
    pass: AtomicU32,
    /// The most passes the loop takes, as known so far.
    passes: AtomicU32,
    /// The render is done and its file is being encoded and written.
    encoding: AtomicBool,
    cancelled: AtomicBool,
    /// For an export of several renders (layers): the one rendering, from 1, and how many.
    layer: AtomicU32,
    layers: AtomicU32,
}

impl RenderProgress {
    /// The part of the music rendered so far, 0 to 1; `None` before the render starts.
    pub fn fraction(&self) -> Option<f32> {
        let music = self.music.load(Ordering::Relaxed);
        let done = self.done.load(Ordering::Relaxed);
        (music > 0).then(|| (done as f64 / music as f64).min(1.0) as f32)
    }

    /// Whether the music is done and the tail is being rendered.
    pub fn in_tail(&self) -> bool {
        let music = self.music.load(Ordering::Relaxed);
        music > 0 && self.done.load(Ordering::Relaxed) >= music && self.loop_pass().is_none()
    }

    /// The pass of the loop being rendered (from 1) and the most it will take, when rendering
    /// a loop. The total can grow when a plugin reports a long tail; the render may also stop
    /// early, once passes repeat.
    pub fn loop_pass(&self) -> Option<(u32, u32)> {
        let pass = self.pass.load(Ordering::Relaxed);
        (pass > 0).then(|| (pass, self.passes.load(Ordering::Relaxed).max(pass)))
    }

    /// Whether the render is done and its file is being encoded and written.
    pub fn is_encoding(&self) -> bool {
        self.encoding.load(Ordering::Relaxed)
    }

    pub fn start_encoding(&self) {
        self.encoding.store(true, Ordering::Relaxed);
    }

    /// Starts render `layer` (from 1) of `layers`, from nothing rendered.
    pub fn start_layer(&self, layer: u32, layers: u32) {
        for counter in [&self.done, &self.music] {
            counter.store(0, Ordering::Relaxed);
        }
        self.pass.store(0, Ordering::Relaxed);
        self.encoding.store(false, Ordering::Relaxed);
        self.layer.store(layer, Ordering::Relaxed);
        self.layers.store(layers, Ordering::Relaxed);
    }

    /// The render of a layered export under way and how many there are.
    pub fn layer(&self) -> Option<(u32, u32)> {
        let layer = self.layer.load(Ordering::Relaxed);
        (layer > 0).then(|| (layer, self.layers.load(Ordering::Relaxed)))
    }

    /// Asks the render (and the encoding after it) to stop; it fails with "cancelled" soon
    /// after.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
}

impl RenderOptions {
    pub fn new(sample_rate: f64) -> Self {
        Self {
            sample_rate,
            block_size: 512,
            plugin_dirs: Vec::new(),
            tail: TailOptions::default(),
            progress: None,
        }
    }

    fn engine_config(&self) -> EngineConfig {
        EngineConfig {
            max_block: self.block_size,
            plugin_dirs: self.plugin_dirs.clone(),
            ..EngineConfig::new(self.sample_rate)
        }
    }
}

/// Planar stereo audio.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rendered {
    pub sample_rate: f64,
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

impl Rendered {
    pub fn frames(&self) -> usize {
        self.left.len()
    }

    pub fn seconds(&self) -> f64 {
        self.frames() as f64 / self.sample_rate
    }

    /// Appends the frames of `other`.
    fn extend(&mut self, other: &Rendered) {
        self.left.extend_from_slice(&other.left);
        self.right.extend_from_slice(&other.right);
    }
}

/// An engine and its handle driven from one thread. Commands sent through
/// [`handle`](Self::handle) take effect at the start of the next [`render`](Self::render), so
/// rendering in pieces places live notes and parameter changes on exact samples.
pub struct OfflineSession {
    // Dropped first if `Drop` could not hand the plugins back: processors before instances.
    engine: Engine,
    handle: EngineHandle,
    output: Rendered,
    events: Vec<EngineEvent>,
    block: usize,
}

impl OfflineSession {
    pub fn new(config: EngineConfig) -> Self {
        let block = config.max_block.max(1);
        let sample_rate = config.sample_rate;
        let (handle, engine) = create(config);
        Self {
            handle,
            engine,
            output: Rendered {
                sample_rate,
                ..Rendered::default()
            },
            events: Vec::new(),
            block,
        }
    }

    pub fn handle(&mut self) -> &mut EngineHandle {
        &mut self.handle
    }

    /// Frames rendered so far.
    pub fn frames(&self) -> usize {
        self.output.frames()
    }

    pub fn output(&self) -> &Rendered {
        &self.output
    }

    /// Hands over the audio rendered so far and starts collecting afresh; [`frames`](Self::frames)
    /// counts from zero again.
    pub fn take_output(&mut self) -> Rendered {
        let sample_rate = self.output.sample_rate;
        std::mem::replace(
            &mut self.output,
            Rendered {
                sample_rate,
                ..Rendered::default()
            },
        )
    }

    /// Engine events (plugin logs, parameter changes, errors) collected while rendering.
    pub fn take_events(&mut self) -> Vec<EngineEvent> {
        std::mem::take(&mut self.events)
    }

    /// Renders exactly `frames` more frames, servicing the handle between blocks.
    pub fn render(&mut self, frames: usize) {
        let mut left = vec![0.0; self.block];
        let mut right = vec![0.0; self.block];
        let mut remaining = frames;
        while remaining > 0 {
            let count = remaining.min(self.block);
            self.engine.process(&mut left[..count], &mut right[..count]);
            self.output.left.extend_from_slice(&left[..count]);
            self.output.right.extend_from_slice(&right[..count]);
            self.events.extend(self.handle.poll());
            remaining -= count;
        }
    }

    /// Renders and drops as many frames as the engine's output is late
    /// ([`EngineHandle::output_latency`]), so that what is rendered next starts where the
    /// transport is now. For the start of a render: the transport runs that far ahead of the
    /// output from then on.
    pub fn skip_latency(&mut self) {
        let kept = self.frames();
        self.render(self.handle.output_latency());
        self.output.left.truncate(kept);
        self.output.right.truncate(kept);
    }

    /// Renders while a plugin still reports a tail or until the output has stayed below the
    /// tail threshold for `silence_seconds`, for at most `max_seconds`, then trims that
    /// silence to [`KEPT_SILENCE_SECONDS`]. Returns the frames added.
    pub fn render_tail(&mut self, tail: &TailOptions) -> usize {
        let rate = self.output.sample_rate;
        let threshold = 10f32.powf(tail.threshold_db / 20.0);
        let needed = ((tail.silence_seconds.max(0.0) as f64 * rate) as usize).max(1);
        let limit = (tail.max_seconds.max(0.0) as f64 * rate) as usize;
        let start = self.frames();
        let mut silent = 0;
        while self.frames() - start < limit && (silent < needed || self.handle.tail_frames() > 0) {
            let before = self.frames();
            self.render(self.block.min(limit - (before - start)));
            for (l, r) in self.output.left[before..]
                .iter()
                .zip(&self.output.right[before..])
            {
                silent = if l.abs().max(r.abs()) < threshold {
                    silent + 1
                } else {
                    0
                };
            }
        }
        let keep = (KEPT_SILENCE_SECONDS * rate) as usize;
        let end = (self.frames() - silent + keep).min(self.frames());
        self.output.left.truncate(end);
        self.output.right.truncate(end);
        end - start
    }

    /// Removes every track, lets the engine hand the plugins back and deactivates them, then
    /// returns the audio.
    pub fn finish(mut self) -> Rendered {
        self.shut_down();
        std::mem::take(&mut self.output)
    }

    fn shut_down(&mut self) {
        if self.handle.unload().is_err() {
            // A full queue: let the engine take the queued commands first.
            self.engine.process(&mut [], &mut []);
            let _ = self.handle.unload();
        }
        for _ in 0..100 {
            self.engine.process(&mut [], &mut []);
            self.handle.poll();
            if self.handle.pending_retirements() == 0 {
                break;
            }
        }
    }
}

/// Also on early returns (a failed render): plugins are deactivated on this thread before
/// their instances go.
impl Drop for OfflineSession {
    fn drop(&mut self) {
        self.shut_down();
    }
}

/// A session playing `song`, every plugin and signal ready. Fails if one cannot be prepared.
fn start_session(song: &Song, options: &RenderOptions) -> Result<OfflineSession> {
    song.validate()?;
    let mut session = OfflineSession::new(options.engine_config());
    let report = session.handle().sync(song)?;
    if let Some(error) = report.errors.first() {
        match error.track.and_then(|id| song.track(id)) {
            Some(track) => bail!("track {:?}: {}", track.name, error.message),
            None => bail!("master: {}", error.message),
        }
    }
    Ok(session)
}

/// Renders `frames` more frames, a tenth of a second at a time when `progress` is followed, so
/// progress shows and a cancel stops it soon. `done` is added to the frames rendered for the
/// progress.
fn render_followed(
    session: &mut OfflineSession,
    frames: usize,
    done: usize,
    options: &RenderOptions,
) -> Result<()> {
    let Some(progress) = &options.progress else {
        session.render(frames);
        return Ok(());
    };
    let chunk = (options.sample_rate / 10.0).max(1.0) as usize;
    let mut rendered = 0;
    while rendered < frames {
        if progress.is_cancelled() {
            bail!("cancelled");
        }
        let count = chunk.min(frames - rendered);
        session.render(count);
        rendered += count;
        progress
            .done
            .store((done + rendered) as u64, Ordering::Relaxed);
    }
    Ok(())
}

/// Renders `song` from the start to the end of its last clip, then its tail. The loop region
/// is ignored. Notes a timing lane delays past the end still play: the music runs on by the
/// longest delay. The render starts on the song's first frame, whatever latency its plugins
/// have. Fails if any plugin or test signal cannot be prepared.
pub fn render_song(song: &Song, options: &RenderOptions) -> Result<Rendered> {
    let mut session = start_session(song, options)?;
    let handle = session.handle();
    handle.set_loop_enabled(false)?;
    handle.seek(0)?;
    handle.play()?;
    session.skip_latency();
    let rate = options.sample_rate;
    let delay = (song::sequence::latest_note_delay(song) * rate).ceil() as usize;
    let end = song.timing().tick_to_sample(song.length(), rate) as usize + delay;
    if let Some(progress) = &options.progress {
        progress.music.store(end.max(1) as u64, Ordering::Relaxed);
    }
    render_followed(&mut session, end, 0, options)?;
    if let Some(progress) = &options.progress {
        progress.done.store(end.max(1) as u64, Ordering::Relaxed);
    }
    session.handle().stop()?;
    session.render_tail(&options.tail);
    Ok(session.finish())
}

/// What an export renders.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LoopExport {
    /// The song from its start to the end of its last clip, then its tail.
    #[default]
    Off,
    /// One pass of the loop region, rendered warm (see `render_loop`).
    Loop,
    /// The song from its start to the loop start, then one warm pass of the loop.
    IntroAndLoop,
}

impl LoopExport {
    pub fn label(self) -> &'static str {
        match self {
            LoopExport::Off => "Off",
            LoopExport::Loop => "Loop",
            LoopExport::IntroAndLoop => "Intro + loop",
        }
    }

    /// Whether this asks for an intro that `song` does not have, its loop starting at the
    /// song's start: then it renders a plain loop.
    pub fn lacks_intro(self, song: &Song) -> bool {
        self == LoopExport::IntroAndLoop && export_loop_region(song).start == 0
    }
}

/// Rendered audio and the loop it holds, if any.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Export {
    pub audio: Rendered,
    pub looping: Option<LoopPoints>,
}

/// Renders `song` as `mode` asks: [`render_song`] for [`LoopExport::Off`], else a seamless
/// loop (see `render_loop`).
pub fn render_export(song: &Song, options: &RenderOptions, mode: LoopExport) -> Result<Export> {
    match mode {
        LoopExport::Off => Ok(Export {
            audio: render_song(song, options)?,
            looping: None,
        }),
        LoopExport::Loop => render_loop(song, options, false),
        LoopExport::IntroAndLoop => render_loop(song, options, true),
    }
}

/// The region a loop export loops: the song's loop region, or else from the start to the end
/// of the last clip rounded up to a whole bar (at least one bar).
pub fn export_loop_region(song: &Song) -> LoopRegion {
    if let Some(region) = song.loop_region.filter(|r| r.end > r.start) {
        return region;
    }
    let bar = song.timing().ticks_per_bar().max(1);
    LoopRegion {
        start: 0,
        end: song.length().div_ceil(bar).max(1) * bar,
    }
}

/// Two passes this close (the largest difference of any sample, -90 dBFS) count as the same.
const CONVERGED: f32 = 3.162_277_7e-5;
/// Reported tails longer than this (a frozen reverb, say) add no more passes.
const MAX_TAIL_COVER_SECONDS: f64 = 120.0;
/// The crossfades that join the loop's ends and the intro to the loop.
const CROSSFADE_SECONDS: f64 = 0.02;

/// Renders one seamless pass of the song's [loop region](export_loop_region), after `intro`
/// the song up to it.
///
/// The pass is rendered warm: the engine plays the loop over and over, as looping playback
/// does, so the tails of the loop's end (reverbs, echoes, releasing notes) ring into its start
/// as they will when the file loops; the last pass is kept. Enough passes are rendered to cover
/// the longest a tail may ring, then one more: the tail cap of `options.tail` (30 s by
/// default), or the longest finite tail a plugin reports if that is longer (up to 120 s), and
/// at least two passes. The render stops sooner once a pass repeats the one before within
/// -90 dBFS over its head: the part the earlier passes' tails can reach (what plugins still
/// report at the pass's start, at least the tail's silence window, 2 s), since what plays
/// later in a pass may never repeat (free-running LFOs). The loop lasts the region's duration
/// rounded to whole samples ([`song::Timing::loop_samples`]), and starts on the region's first
/// frame, whatever latency the plugins have.
///
/// Plugins with free-running modulation may never repeat exactly, so the joins are crossfaded
/// over 20 ms: the file's loop starts on the head of the pass that followed the kept one (what
/// really comes after the kept pass's end) and fades into the kept pass; the intro's last 20 ms
/// fade into the kept pass's last 20 ms (what precedes the loop's start on every repeat). The
/// gains sum to one, since both sides are renders of the same music.
fn render_loop(song: &Song, options: &RenderOptions, intro: bool) -> Result<Export> {
    let region = export_loop_region(song);
    let mut looped = song.clone();
    looped.loop_region = Some(region);
    let rate = options.sample_rate;
    let samples = looped.timing().loop_samples(region.start, region.end, rate);
    let (loop_start, length) = (
        samples.start as usize,
        (samples.end - samples.start) as usize,
    );
    let intro_frames = if intro { loop_start } else { 0 };
    if u32::try_from(intro_frames + length + 1).is_err() {
        bail!("the loop is too long for a WAV file");
    }

    let mut session = start_session(&looped, options)?;
    let handle = session.handle();
    handle.set_loop_enabled(true)?;
    handle.seek(if intro { 0 } else { region.start })?;
    handle.play()?;
    session.skip_latency();
    if let Some(progress) = &options.progress {
        let first_pass = intro_frames + length;
        progress
            .music
            .store(first_pass.max(1) as u64, Ordering::Relaxed);
    }
    render_followed(&mut session, intro_frames, 0, options)?;
    // Empty without an intro.
    let mut audio = session.take_output();

    // How long a tail may ring, in frames, and so how many passes to render at most.
    let seconds = |s: f64| (s.max(0.0) * rate) as u64;
    let mut cover = seconds(options.tail.max_seconds as f64);
    let most_passes = |cover: u64| (cover.div_ceil(length.max(1) as u64) as usize + 1).max(2);
    let silence = seconds(options.tail.silence_seconds as f64);
    // What the passes so far may still ring into the next one.
    let mut reach = silence;
    let mut previous: Option<Rendered> = None;
    let mut passes = 0;
    let pass = loop {
        passes += 1;
        if let Some(progress) = &options.progress {
            progress.pass.store(passes as u32, Ordering::Relaxed);
            let total = most_passes(cover) as u32;
            progress.passes.store(total, Ordering::Relaxed);
        }
        let done = intro_frames + (passes - 1) * length;
        render_followed(&mut session, length, done, options)?;
        let pass = session.take_output();
        let head = (reach.min(length as u64)) as usize;
        let repeats = previous
            .as_ref()
            .is_some_and(|before| largest_difference(before, &pass, head) <= CONVERGED);
        // The transport runs ahead of the output by the latency, so a tail reaches that much
        // further into what is rendered next.
        let late = session.handle().output_latency() as u64;
        let tail = session.handle().tail_frames().saturating_add(late);
        if tail != u64::MAX {
            cover = cover.max(tail.min(seconds(MAX_TAIL_COVER_SECONDS)));
        }
        reach = if tail == u64::MAX {
            length as u64
        } else {
            tail.max(silence)
        };
        if repeats || passes >= most_passes(cover) {
            break pass;
        }
        previous = Some(pass);
    };
    let fade = ((CROSSFADE_SECONDS * rate) as usize).min(length / 2);
    session.render(fade);
    let next_head = session.take_output();
    drop(session);

    // The loop: the kept pass, entered from the head of the pass after it.
    let mut body = pass;
    crossfade(&next_head, 0, &mut body, fade);
    if intro_frames > 0 {
        let fade = fade.min(intro_frames);
        // The kept pass's end, which precedes the loop's start on every repeat.
        let mut end = Rendered {
            sample_rate: rate,
            left: body.left[length - fade..].to_vec(),
            right: body.right[length - fade..].to_vec(),
        };
        crossfade(&audio, intro_frames - fade, &mut end, fade);
        audio.left.truncate(intro_frames - fade);
        audio.right.truncate(intro_frames - fade);
        audio.extend(&end);
    }
    audio.extend(&body);
    // The frame at the loop end repeats its start: see `LoopPoints`.
    audio.left.push(body.left[0]);
    audio.right.push(body.right[0]);
    let start = intro_frames as u32;
    Ok(Export {
        audio,
        looping: Some(LoopPoints {
            start,
            end: start + length as u32,
        }),
    })
}

/// The largest difference between two renders, sample by sample, over their first `frames`.
fn largest_difference(a: &Rendered, b: &Rendered, frames: usize) -> f32 {
    let left = a.left.iter().zip(&b.left);
    let right = a.right.iter().zip(&b.right);
    left.take(frames)
        .chain(right.take(frames))
        .map(|(x, y)| (x - y).abs())
        .fold(0.0, f32::max)
}

/// Fades `frames` frames of `from` (from frame `from_at`) into the start of `into`, in place:
/// the start is all `from`, the end all `into`, with gains along a raised cosine that sum to
/// one.
fn crossfade(from: &Rendered, from_at: usize, into: &mut Rendered, frames: usize) {
    for i in 0..frames {
        let x = (i as f64 + 0.5) / frames as f64;
        let gain = (0.5 - 0.5 * (std::f64::consts::PI * x).cos()) as f32;
        for (source, target) in [(&from.left, &mut into.left), (&from.right, &mut into.right)] {
            let (a, b) = (source[from_at + i], target[i]);
            target[i] = a + (b - a) * gain;
        }
    }
}

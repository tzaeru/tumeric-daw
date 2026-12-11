//! Exporting the song to a WAV, Ogg Vorbis or MP3 file on a background thread, through the
//! engine's offline renderer with fresh plugin instances: the whole song, or a seamless loop
//! of it.

use anyhow::Result;
use engine::offline::{LoopExport, RenderOptions, RenderProgress};
use engine::wav::LoopPoints;
use export_file::{GodotImport, GodotLoop};
use song::{ExportedFormat, ExportedLoop, LastExport, Song};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

pub use engine::wav::WavFormat;
pub use export_file::ExportFormat;

#[derive(Clone, Debug, PartialEq)]
pub struct ExportSettings {
    pub sample_rate: u32,
    pub format: ExportFormat,
    /// The whole song, or a loop of it, which Godot loops seamlessly.
    pub looping: LoopExport,
    /// A file per layer and the Godot resource that plays them in step (see
    /// [`export_file::layers`]), written to the resource's path.
    pub layers: bool,
}

impl Default for ExportSettings {
    fn default() -> Self {
        Self {
            sample_rate: 48_000,
            format: ExportFormat::default(),
            looping: LoopExport::Off,
            layers: false,
        }
    }
}

impl ExportSettings {
    /// The settings of a song's last export.
    pub fn of(last: &LastExport) -> Self {
        Self {
            sample_rate: last.sample_rate,
            format: match last.format {
                ExportedFormat::WavPcm16 => ExportFormat::Wav(WavFormat::Pcm16),
                ExportedFormat::WavFloat32 => ExportFormat::Wav(WavFormat::Float32),
                ExportedFormat::Vorbis { quality } => ExportFormat::Vorbis { quality },
                ExportedFormat::Mp3 { vbr } => ExportFormat::Mp3 { vbr },
            },
            looping: match last.looping {
                ExportedLoop::Off => LoopExport::Off,
                ExportedLoop::Loop => LoopExport::Loop,
                ExportedLoop::IntroAndLoop => LoopExport::IntroAndLoop,
            },
            layers: last.layers,
        }
    }

    /// An export to `path` with these settings, as the song remembers it.
    pub fn to_last_export(&self, path: PathBuf) -> LastExport {
        LastExport {
            path,
            format: match self.format {
                ExportFormat::Wav(WavFormat::Pcm16) => ExportedFormat::WavPcm16,
                ExportFormat::Wav(WavFormat::Float32) => ExportedFormat::WavFloat32,
                ExportFormat::Vorbis { quality } => ExportedFormat::Vorbis { quality },
                ExportFormat::Mp3 { vbr } => ExportedFormat::Mp3 { vbr },
            },
            sample_rate: self.sample_rate,
            looping: match self.looping {
                LoopExport::Off => ExportedLoop::Off,
                LoopExport::Loop => ExportedLoop::Loop,
                LoopExport::IntroAndLoop => ExportedLoop::IntroAndLoop,
            },
            layers: self.layers,
        }
    }

    /// "Ogg Vorbis, quality 6, 48000 Hz, Intro + loop", and ", layers" for a layered export.
    pub fn label(&self) -> String {
        let looping = match self.looping {
            LoopExport::Off => "no loop",
            looping => looping.label(),
        };
        let layers = if self.layers { ", layers" } else { "" };
        format!(
            "{}, {} Hz, {looping}{layers}",
            self.format.label(),
            self.sample_rate
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExportSummary {
    pub path: PathBuf,
    pub format: ExportFormat,
    pub seconds: f64,
    pub peak: f32,
    /// Samples beyond full scale: clipped in the file if the format clips, else for players
    /// to clip.
    pub over_full_scale: usize,
    /// The loop the file holds, in samples.
    pub looping: Option<LoopPoints>,
    /// What to set in Godot to loop the file.
    pub godot: Option<GodotLoop>,
    /// The `.import` file the loop was set in, in a Godot project; for layers, the first
    /// layer's, or one that failed.
    pub godot_import: Option<GodotImport>,
    /// For a layered export (`path` is its resource): the layers, in the resource's order.
    pub layers: Vec<String>,
}

/// Renders `song` (with plugin states already stored in it and its paths resolved) and writes
/// it to `path` in `settings.format`. `progress` follows the render and the encoding, and can
/// cancel either: then nothing is written, and an earlier file at `path` stays as it was.
pub fn export(
    song: &Song,
    path: &Path,
    settings: &ExportSettings,
    plugin_dirs: Vec<PathBuf>,
    progress: Option<Arc<RenderProgress>>,
) -> Result<ExportSummary> {
    let options = RenderOptions {
        plugin_dirs,
        progress,
        ..RenderOptions::new(settings.sample_rate as f64)
    };
    let (looping, format) = (settings.looping, settings.format);
    let (files, layers) = match settings.layers {
        false => (
            vec![export_file::export(song, looping, &options, path, format)?],
            vec![],
        ),
        true => {
            let written = export_file::export_layers(song, looping, &options, path, format)?;
            written.layers.into_iter().map(|(l, w)| (w, l)).unzip()
        }
    };
    let audio = || files.iter().map(|f| &f.audio);
    let samples = || audio().flat_map(|a| a.left.iter().chain(&a.right));
    let first = &files[0];
    let failed = files
        .iter()
        .map(|f| &f.godot_import)
        .find(|i| matches!(i, Some(GodotImport::Failed(_))));
    Ok(ExportSummary {
        path: path.to_path_buf(),
        format,
        seconds: first.audio.seconds(),
        peak: samples().fold(0.0, |peak, s| peak.max(s.abs())),
        over_full_scale: samples().filter(|s| s.abs() > 1.0).count(),
        looping: first.looping,
        godot: first.godot,
        godot_import: failed.unwrap_or(&first.godot_import).clone(),
        layers,
    })
}

/// An export running on its own thread (plugins are instantiated there).
pub struct ExportJob {
    pub path: PathBuf,
    pub progress: Arc<RenderProgress>,
    format: ExportFormat,
    result: Receiver<Result<ExportSummary>>,
}

impl ExportJob {
    pub fn start(
        song: Song,
        path: PathBuf,
        settings: ExportSettings,
        plugin_dirs: Vec<PathBuf>,
    ) -> Self {
        let (sender, result) = channel();
        let format = settings.format;
        let target = path.clone();
        let progress = Arc::new(RenderProgress::default());
        let shared = Some(progress.clone());
        std::thread::spawn(move || {
            let result = export(&song, &target, &settings, plugin_dirs, shared);
            let _ = sender.send(result);
        });
        Self {
            path,
            progress,
            format,
            result,
        }
    }

    /// "42%" while the music renders, then "tail"; for a loop, "loop pass 3 of 9" from its second
    /// pass on; then "encoding" (an Ogg Vorbis or MP3 file) or "writing" (a WAV file). A
    /// layered export says which layer renders: "layer 2 of 3: 42%".
    pub fn progress_text(&self) -> String {
        match self.progress.layer() {
            Some((layer, of)) => format!("layer {layer} of {of}: {}", self.render_text()),
            None => self.render_text(),
        }
    }

    fn render_text(&self) -> String {
        if self.progress.is_encoding() {
            return match self.format {
                ExportFormat::Wav(_) => "writing".into(),
                _ => "encoding".into(),
            };
        }
        match (self.progress.loop_pass(), self.progress.fraction()) {
            (Some((pass, of)), _) if pass > 1 => format!("loop pass {pass} of {of}"),
            _ if self.progress.in_tail() => "tail".into(),
            (_, Some(fraction)) => format!("{:.0}%", fraction * 100.0),
            (_, None) => "starting".into(),
        }
    }

    /// Stops the render or the encoding (nothing is written) and waits up to `timeout` for its
    /// thread to let the plugins go.
    pub fn cancel(&self, timeout: std::time::Duration) {
        self.progress.cancel();
        let _ = self.result.recv_timeout(timeout);
    }

    /// The outcome once the render has finished.
    pub fn poll(&self) -> Option<Result<ExportSummary>> {
        match self.result.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(anyhow::anyhow!(
                "the export thread stopped unexpectedly"
            ))),
        }
    }
}

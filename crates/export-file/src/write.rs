//! Writing an export to its file, through a part file renamed into place.

use crate::format::ExportFormat;
use crate::godot::{GodotLoop, fit_for_godot};
use crate::godot_import::{GodotImport, set_import_loop};
use anyhow::{Context, Result, bail};
use audio_encode::{MAX_CONTEXT_FRAMES, Stereo, encode_mp3, encode_vorbis};
use engine::offline::{Export, LoopExport, RenderOptions, RenderProgress, Rendered, render_export};
use engine::wav::{LoopPoints, write_wav};
use song::Song;
use std::path::{Path, PathBuf};

/// An export as written.
#[derive(Clone, Debug, PartialEq)]
pub struct Written {
    pub audio: Rendered,
    /// The loop: in a WAV file, as its `smpl` chunk holds it; in an Ogg Vorbis or MP3 file,
    /// from its start to the file's end.
    pub looping: Option<LoopPoints>,
    pub godot: Option<GodotLoop>,
    /// For an Ogg Vorbis or MP3 file in a Godot project: its `.import` file, with the loop
    /// set in it.
    pub godot_import: Option<GodotImport>,
}

/// Renders `song` as `looping` asks and writes it to `path` as `format` (see
/// [`write_export`]); `options.progress` follows both, and can cancel either.
pub fn export(
    song: &Song,
    looping: LoopExport,
    options: &RenderOptions,
    path: &Path,
    format: ExportFormat,
) -> Result<Written> {
    let rendered = render_export(song, options, looping)?;
    write_export(rendered, path, format, options.progress.as_deref())
}

/// Writes `export` to `path` as `format`. Ogg Vorbis files tag their loop with the
/// `LOOPSTART` and `LOOPLENGTH` comments some engines read (Godot does not). In a Godot
/// project, an Ogg Vorbis or MP3 file then gets its loop set in its `.import` file (see
/// [`godot_import`](crate::godot_import)); failing that is reported, not an error.
///
/// The file is written as [`part_path`] and renamed over `path` once whole, so an error, a
/// cancel or a crash midway leaves an earlier file at `path` as it was; the part file is
/// removed after an error or a cancel. `progress` is told the encoding has started, and a
/// cancel through it stops the encoding between blocks with a "cancelled" error.
pub fn write_export(
    export: Export,
    path: &Path,
    format: ExportFormat,
    progress: Option<&RenderProgress>,
) -> Result<Written> {
    format.check_sample_rate(export.audio.sample_rate.round() as u32)?;
    if let Some(progress) = progress {
        progress.start_encoding();
    }
    let cancelled = || progress.is_some_and(RenderProgress::is_cancelled);
    let (audio, looping, godot) = match format {
        ExportFormat::Wav(_) => {
            let godot = export.looping.map(|_| GodotLoop::DetectFromWav);
            (export.audio, export.looping, godot)
        }
        ExportFormat::Vorbis { .. } => fit_for_godot(export, false),
        ExportFormat::Mp3 { .. } => fit_for_godot(export, true),
    };
    let rate = audio.sample_rate.round() as u32;
    let stereo = Stereo::new(&audio.left, &audio.right);
    let write_bytes = |bytes: Vec<u8>| {
        write_through_part(path, &cancelled, |part| {
            std::fs::write(part, bytes).with_context(|| format!("cannot write {}", part.display()))
        })
    };
    match format {
        ExportFormat::Wav(wav) => write_through_part(path, &cancelled, |part| {
            write_wav(&audio, part, wav, looping)
        })?,
        ExportFormat::Vorbis { quality } => {
            let comments = looping.map_or_else(Vec::new, |l| {
                vec![
                    ("LOOPSTART", l.start.to_string()),
                    ("LOOPLENGTH", l.frames().to_string()),
                ]
            });
            write_bytes(encode_vorbis(
                rate,
                stereo,
                quality as f32,
                &comments,
                &cancelled,
            )?)?
        }
        ExportFormat::Mp3 { vbr } => {
            let context = SeamContext::around(stereo, looping);
            write_bytes(encode_mp3(rate, stereo, vbr, context.stereo(), &cancelled)?)?
        }
    }
    let godot_import = set_import_loop(path, format, godot);
    Ok(Written {
        audio,
        looping,
        godot,
        godot_import,
    })
}

/// Where a file is written before it is renamed into place: `song.ogg.part` for `song.ogg`.
pub fn part_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".part");
    name.into()
}

/// Has `write` fill the part file of `path`, then renames it over `path` unless `cancelled`
/// by then. After an error or a cancel the part file goes.
pub(crate) fn write_through_part(
    path: &Path,
    cancelled: &dyn Fn() -> bool,
    write: impl FnOnce(&Path) -> Result<()>,
) -> Result<()> {
    let part = part_path(path);
    let result = write(&part).and_then(|()| {
        if cancelled() {
            bail!("cancelled");
        }
        std::fs::rename(&part, path).with_context(|| format!("cannot write {}", path.display()))
    });
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result
}

/// What plays around the file's edges when it loops, for the MP3 encoder to code them as the
/// middle of the music: the loop's end before a loop that starts the file (an intro starts
/// from silence), and the loop's start after its end. A loop shorter than the context repeats
/// to fill it. (Vorbis takes no context: trimming more than its last packet's samples by the
/// last page's sample position is valid Ogg, but Godot's player trims only within the last
/// packet once it has looped.)
struct SeamContext {
    before: [Vec<f32>; 2],
    after: [Vec<f32>; 2],
}

impl SeamContext {
    fn around(audio: Stereo, looping: Option<LoopPoints>) -> Self {
        let mut context = SeamContext {
            before: [Vec::new(), Vec::new()],
            after: [Vec::new(), Vec::new()],
        };
        let Some(points) = looping else {
            return context;
        };
        let body = audio.slice(points.start as usize..points.end as usize);
        let length = body.frames();
        // The loop's frames from `first` on, round and round.
        let tiled = |channel: &[f32], first: usize| -> Vec<f32> {
            (0..MAX_CONTEXT_FRAMES)
                .map(|i| channel[(first + i) % length])
                .collect()
        };
        for (i, channel) in [body.left, body.right].into_iter().enumerate() {
            context.after[i] = tiled(channel, 0);
            if points.start == 0 {
                context.before[i] = tiled(channel, length - MAX_CONTEXT_FRAMES % length);
            }
        }
        context
    }

    fn stereo(&self) -> (Stereo<'_>, Stereo<'_>) {
        let [before_left, before_right] = &self.before;
        let [after_left, after_right] = &self.after;
        (
            Stereo::new(before_left, before_right),
            Stereo::new(after_left, after_right),
        )
    }
}

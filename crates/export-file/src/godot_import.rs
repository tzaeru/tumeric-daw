//! Godot's import settings for an exported Ogg Vorbis or MP3 file: the loop written into the
//! `.import` file beside it, so the game loops it without a trip to the import dock.
//!
//! An existing `.import` keeps every byte but its `loop` and `loop_offset` lines. A new one is
//! the least Godot 4.7.2 accepts and completes (uid, paths, the other params) on its next
//! import, verified with `godot --headless --import` and a scene printing the stream's `loop`
//! and `loop_offset`:
//!
//! ```text
//! [remap]
//!
//! importer="oggvorbisstr"
//! type="AudioStreamOggVorbis"
//!
//! [params]
//!
//! loop=true
//! loop_offset=1.752
//! ```
//!
//! (`importer="mp3"` and `type="AudioStreamMP3"` for an MP3.)

use crate::format::ExportFormat;
use crate::godot::{GodotLoop, offset_text};
use std::path::{Path, PathBuf};

/// What an export did to the `.import` file of an Ogg Vorbis or MP3 file in a Godot project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GodotImport {
    /// `loop` and `loop_offset` are set in this file.
    Written(PathBuf),
    /// It could not be written: why.
    Failed(String),
}

/// The end of an export's log line about Godot: what Godot will do with the file now that its
/// `.import` file says so, or else what to set in Godot's import dock.
pub fn godot_note(godot: Option<GodotLoop>, import: Option<&GodotImport>) -> Option<String> {
    let Some(GodotImport::Written(path)) = import else {
        return godot.map(GodotLoop::describe);
    };
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    Some(match godot {
        Some(GodotLoop::Offset { millis, frame }) => format!(
            "Godot will loop it from {}, set in {name}",
            offset_text(millis, frame)
        ),
        _ => format!("Godot will not loop it, set in {name}"),
    })
}

/// `song.ogg.import` for `song.ogg`.
pub fn import_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".import");
    name.into()
}

/// Sets the loop Godot plays the Ogg Vorbis or MP3 file at `path` with, `godot` (`None`: no
/// loop), in its `.import` file. `None` when Godot does not import the file: it is not in a
/// Godot project, or `format` is WAV (Godot's default *Detect From WAV* reads its loop).
pub(crate) fn set_import_loop(
    path: &Path,
    format: ExportFormat,
    godot: Option<GodotLoop>,
) -> Option<GodotImport> {
    let (importer, kind) = match format {
        ExportFormat::Wav(_) => return None,
        ExportFormat::Vorbis { .. } => ("oggvorbisstr", "AudioStreamOggVorbis"),
        ExportFormat::Mp3 { .. } => ("mp3", "AudioStreamMP3"),
    };
    let dir = std::path::absolute(path).ok()?.parent()?.to_path_buf();
    if !imported_by_godot(&dir) {
        return None;
    }
    let (looping, offset) = match godot {
        Some(GodotLoop::Offset { millis, .. }) => ("true", millis as f64 / 1000.0),
        _ => ("false", 0.0),
    };
    let params = [
        ("loop", looping.to_owned()),
        ("loop_offset", offset.to_string()),
    ];
    let import = import_path(path);
    let result = match std::fs::read_to_string(&import) {
        Ok(text) => std::fs::write(&import, with_params(&text, &params)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let fresh = format!("[remap]\n\nimporter=\"{importer}\"\ntype=\"{kind}\"\n");
            std::fs::write(&import, with_params(&fresh, &params))
        }
        Err(e) => Err(e),
    };
    Some(match result {
        Ok(()) => GodotImport::Written(import),
        Err(e) => GodotImport::Failed(format!("cannot write {}: {e}", import.display())),
    })
}

/// Whether Godot imports files in `dir` (see [`godot_project`]).
fn imported_by_godot(dir: &Path) -> bool {
    godot_project(dir).is_some()
}

/// The Godot project that imports files in `dir`: the nearest folder at or above it holding
/// `project.godot`, unless a folder on the way holds `.gdignore`, which makes Godot skip it.
pub fn godot_project(dir: &Path) -> Option<&Path> {
    for dir in dir.ancestors() {
        if dir.join(".gdignore").exists() {
            return None;
        }
        if dir.join("project.godot").is_file() {
            return Some(dir);
        }
    }
    None
}

/// `text`, an `.import` file, with `params` set in its `[params]` section and every other
/// byte as it was. A key the section lacks is added after its last line; a missing section
/// at the end.
fn with_params(text: &str, params: &[(&str, String)]) -> String {
    let mut lines: Vec<String> = text.split_inclusive('\n').map(str::to_owned).collect();
    let is_header = |line: &str| line.trim().starts_with('[');
    let start = match lines.iter().position(|l| l.trim() == "[params]") {
        Some(header) => header + 1,
        None => {
            if lines.last().is_some_and(|l| !l.ends_with('\n')) {
                lines.last_mut().unwrap().push('\n');
            }
            lines.push("\n[params]\n\n".into());
            lines.len()
        }
    };
    let end = (start..lines.len())
        .find(|&i| is_header(&lines[i]))
        .unwrap_or(lines.len());
    let mut missing = Vec::new();
    for (key, value) in params {
        let found = (start..end).find(|&i| {
            lines[i]
                .split_once('=')
                .is_some_and(|(k, _)| k.trim() == *key)
        });
        match found {
            Some(i) => {
                let ending = &lines[i][lines[i].trim_end().len()..];
                lines[i] = format!("{key}={value}{ending}");
            }
            None => missing.push(format!("{key}={value}\n")),
        }
    }
    if !missing.is_empty() {
        let last = (start..end).rev().find(|&i| !lines[i].trim().is_empty());
        let at = last.map_or(end, |i| i + 1);
        if at > 0 && !lines[at - 1].ends_with('\n') {
            lines[at - 1].push('\n');
        }
        lines.splice(at..at, missing);
    }
    lines.concat()
}

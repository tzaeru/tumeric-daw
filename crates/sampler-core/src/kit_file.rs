//! Kit files: a kit on its own (`*.tqkit`), so a whole instrument or drum kit loads into the
//! sampler at once. The file is the kit's JSON (`kit.rs`). Sample paths inside the kit file's
//! folder are stored relative to it, so a folder of samples and kits moves as a whole; they
//! resolve the way a song's do ([`crate::state::resolve_file`]).

use std::fmt;
use std::path::{Path, PathBuf};

use crate::Kit;
use crate::state::{map_kit_files, relative_file, resolve_file};

/// The extension of kit files, without the dot.
pub const KIT_FILE_EXTENSION: &str = "tqkit";

pub fn is_kit_file(path: &Path) -> bool {
    path.extension()
        .and_then(|x| x.to_str())
        .is_some_and(|x| x.eq_ignore_ascii_case(KIT_FILE_EXTENSION))
}

/// Why a kit file could not be read or written.
#[derive(Debug)]
pub enum KitFileError {
    Io(std::io::Error),
    NotAKit(serde_json::Error),
}

impl fmt::Display for KitFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KitFileError::Io(e) => write!(f, "{e}"),
            KitFileError::NotAKit(e) => write!(f, "not a kit file ({e})"),
        }
    }
}

impl std::error::Error for KitFileError {}

impl From<std::io::Error> for KitFileError {
    fn from(e: std::io::Error) -> Self {
        KitFileError::Io(e)
    }
}

/// The kit in the file at `path`, with its sample paths absolute: relative ones are joined to
/// the file's folder, and a missing sample is also looked for in `samples/` beside the file.
pub fn read_kit_file(path: &Path) -> Result<Kit, KitFileError> {
    let json = std::fs::read_to_string(path)?;
    let mut kit = Kit::from_json(&json).map_err(KitFileError::NotAKit)?;
    let folder = folder_of(path)?;
    map_kit_files(&mut kit, |file| resolve_file(file, &folder));
    Ok(kit)
}

/// Writes `kit` to `path` as readable JSON, with the sample paths inside the file's folder
/// relative to it. Other paths stay as they are. Replaces the file only once it is written in
/// full.
pub fn write_kit_file(path: &Path, kit: &Kit) -> Result<(), KitFileError> {
    let mut kit = kit.clone();
    let folder = folder_of(path)?;
    map_kit_files(&mut kit, |file| relative_file(file, &folder));
    let json = serde_json::to_string_pretty(&kit).expect("a kit always serialises");
    let mut partial = path.as_os_str().to_owned();
    partial.push(".partial");
    std::fs::write(&partial, json + "\n")?;
    std::fs::rename(&partial, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&partial);
    })?;
    Ok(())
}

fn folder_of(path: &Path) -> std::io::Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    Ok(absolute.parent().map(Path::to_path_buf).unwrap_or(absolute))
}

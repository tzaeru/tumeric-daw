//! User presets: one RON file per preset in the plugin's user folder.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

use super::Preset;

#[derive(Clone, Debug)]
pub struct UserPreset {
    pub path: PathBuf,
    pub preset: Preset,
}

/// The user folder: `overridden` (the plugin's environment variable) if set, else
/// `tumeric-daw/<plugin>/presets` in `data_home` (`$XDG_DATA_HOME`), else in
/// `home/.local/share`, else in `app_data` (`%APPDATA%`: all a Windows build has, under Wine
/// too, which hides `$HOME`).
pub(super) fn user_dir(
    plugin: &str,
    overridden: Option<OsString>,
    data_home: Option<OsString>,
    home: Option<OsString>,
    app_data: Option<OsString>,
) -> Option<PathBuf> {
    if let Some(dir) = overridden {
        return Some(dir.into());
    }
    let data = data_home
        .map(PathBuf::from)
        .or_else(|| home.map(|home| PathBuf::from(home).join(".local/share")))
        .or_else(|| app_data.map(PathBuf::from))?;
    Some(data.join(format!("tumeric-daw/{plugin}/presets")))
}

/// The readable presets in `dir`, sorted by name. A missing directory has none.
pub fn load_user(dir: &Path) -> Vec<UserPreset> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut presets: Vec<UserPreset> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "ron"))
        .filter_map(|path| {
            let text = std::fs::read_to_string(&path).ok()?;
            let preset = Preset::from_ron(&text).ok()?;
            Some(UserPreset { path, preset })
        })
        .collect();
    presets.sort_by_key(|user| user.preset.name.to_lowercase());
    presets
}

/// Writes `preset` to `dir` in a file named after it and returns the file's path. A file
/// already holding a preset of exactly this name is overwritten; one holding a different preset
/// whose name maps to the same file name ("My Bell" and "my bell!") is kept, and the new one
/// gets the next free name (`my-bell-2.ron`).
pub fn save_user(dir: &Path, preset: &Preset) -> io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let stem = file_stem(&preset.name);
    let path = (1..)
        .map(|n| match n {
            1 => dir.join(format!("{stem}.ron")),
            n => dir.join(format!("{stem}-{n}.ron")),
        })
        .find(|path| match std::fs::read_to_string(path) {
            Ok(text) => Preset::from_ron(&text).is_ok_and(|other| other.name == preset.name),
            Err(_) => !path.exists(),
        })
        .expect("an endless sequence of candidates");
    overwrite_user(&path, preset)?;
    Ok(path)
}

/// Replaces the user preset file at `path`.
pub fn overwrite_user(path: &Path, preset: &Preset) -> io::Result<()> {
    std::fs::write(path, preset.to_ron())
}

/// The file name for a preset name: lower-case letters and digits, `-` for anything else.
fn file_stem(name: &str) -> String {
    let stem: String = name
        .trim()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let stem = stem.trim_matches('-');
    if stem.is_empty() {
        "preset".into()
    } else {
        stem.into()
    }
}

//! What Music Maker remembers from one start to the next, apart from songs: small files in
//! `tumeric-daw/` in the config folder.

use eframe::egui;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The interface sizes the View menu offers, in percent of the screen's own scale.
pub const INTERFACE_SIZES: [u32; 8] = [75, 90, 100, 110, 125, 150, 175, 200];

/// `tumeric-daw/<name>` in `$XDG_CONFIG_HOME`, else in `~/.config`, else in `%APPDATA%` (all
/// that Windows sets).
pub fn file(name: &str) -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    let home = |home: OsString| PathBuf::from(home).join(".config");
    let config = var("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| var("HOME").map(home))
        .or_else(|| var("APPDATA").map(PathBuf::from))?;
    Some(config.join("tumeric-daw").join(name))
}

/// Writes `bytes` to `path` through a temporary file beside it, making the folder if need be,
/// so that a program killed meanwhile leaves the old file or the new one.
pub fn replace(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut part = path.as_os_str().to_owned();
    part.push(".part");
    std::fs::write(&part, bytes)?;
    std::fs::rename(&part, path)
}

/// Keeps the interface's size, however it is changed: egui itself takes Ctrl with + and -.
pub struct InterfaceSize {
    file: PathBuf,
    zoom: f32,
}

impl InterfaceSize {
    /// Gives `ctx` the size it had last time.
    pub fn restore(ctx: &egui::Context) -> Option<Self> {
        let file = file("music-maker-size")?;
        let percent = std::fs::read_to_string(&file).ok();
        let percent = percent.and_then(|text| text.trim().parse::<f32>().ok());
        let percent = percent.filter(|percent| (20.0..=500.0).contains(percent));
        let zoom = percent.unwrap_or(100.0) / 100.0;
        ctx.set_zoom_factor(zoom);
        Some(Self { file, zoom })
    }

    /// Writes the size down when it has changed. A size that cannot be kept is no loss.
    pub fn keep(&mut self, ctx: &egui::Context) {
        let zoom = ctx.zoom_factor();
        if (zoom - self.zoom).abs() < 1e-3 {
            return;
        }
        self.zoom = zoom;
        let _ = replace(&self.file, format!("{:.0}\n", zoom * 100.0).as_bytes());
    }
}

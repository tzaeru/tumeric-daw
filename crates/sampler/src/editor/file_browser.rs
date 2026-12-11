//! A small built-in file browser for picking samples and kit files: folders and the files it
//! is after, a typed path (absolute, relative to the folder shown, or `~/…`), double-click to
//! choose. For samples, Ctrl- and Shift-clicks pick several files at once.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use plugin_ui::egui::{self, Color32, Key, Modifiers, RichText};
use plugin_ui::theme::palette;
use sampler_core::{KIT_FILE_EXTENSION, is_audio_file, is_kit_file};

/// What the browser is choosing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// One or more audio files for zones.
    Samples,
    /// A kit file to load.
    LoadKit,
    /// Where to save the kit: an existing kit file or a new name.
    SaveKit,
}

impl Purpose {
    fn lists(self, path: &Path) -> bool {
        match self {
            Purpose::Samples => is_audio_file(path),
            Purpose::LoadKit | Purpose::SaveKit => is_kit_file(path),
        }
    }

    fn title(self) -> &'static str {
        match self {
            Purpose::Samples => "Choose a sample",
            Purpose::LoadKit => "Load a kit",
            Purpose::SaveKit => "Save the kit",
        }
    }

    fn action(self) -> &'static str {
        match self {
            Purpose::Samples => "Open",
            Purpose::LoadKit => "Load",
            Purpose::SaveKit => "Save",
        }
    }

    fn nothing_here(self) -> &'static str {
        match self {
            Purpose::Samples => "no folders or audio files here",
            Purpose::LoadKit | Purpose::SaveKit => "no folders or kit files here",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub is_dir: bool,
}

/// Subfolders (hidden ones left out) and the files `purpose` is after, folders first, by name.
pub fn list(dir: &Path, purpose: Purpose) -> std::io::Result<Vec<Entry>> {
    let mut entries: Vec<Entry> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let is_dir = e.path().is_dir();
            let wanted = is_dir || purpose.lists(Path::new(&name));
            (!name.starts_with('.') && wanted).then_some(Entry { name, is_dir })
        })
        .collect();
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(entries)
}

/// `~` and `~/…` in the home folder; anything else as typed.
pub fn expand_home(typed: &str) -> PathBuf {
    let typed = typed.trim();
    match (typed.strip_prefix('~'), home()) {
        (Some(""), Some(home)) => home,
        (Some(rest), Some(home)) if rest.starts_with('/') => home.join(&rest[1..]),
        _ => PathBuf::from(typed),
    }
}

/// A typed path: `~/` is the home folder, a relative path is inside `dir`.
pub fn resolve(dir: &Path, typed: &str) -> PathBuf {
    dir.join(expand_home(typed))
}

/// `$HOME`, or on Windows `%USERPROFILE%`.
fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

/// `path` with the kit file extension added unless it has it.
pub fn with_kit_extension(path: PathBuf) -> PathBuf {
    if is_kit_file(&path) {
        return path;
    }
    let mut name = OsString::from(path);
    name.push(format!(".{KIT_FILE_EXTENSION}"));
    PathBuf::from(name)
}

pub struct FileBrowser {
    pub purpose: Purpose,
    pub dir: PathBuf,
    pub entries: Vec<Entry>,
    pub typed: String,
    /// Files picked with Ctrl or Shift, in list order; the typed name is the pick otherwise.
    pub picked: Vec<String>,
    /// The entry a Shift-click range starts from.
    anchor: Option<usize>,
    /// A folder that cannot be listed, or why the chosen file could not be used.
    pub error: Option<String>,
    /// A click on a folder's row just opened it. Were that the first click of a double-click,
    /// the second is not meant for the row that is under the pointer now.
    entered_by_click: bool,
}

/// What the user did with the browser this frame.
pub enum Outcome {
    Open,
    /// One file, or several samples for consecutive keys.
    Chosen(Vec<PathBuf>),
    Cancelled,
}

impl FileBrowser {
    /// Opens in the folder of `current` (a file path) when it exists, else in `fallback`, else
    /// in the home folder's `Music`, else the home folder.
    pub fn new(purpose: Purpose, current: &str, fallback: Option<&Path>) -> Self {
        let current = Path::new(current);
        let dir = current
            .parent()
            .filter(|d| d.is_dir())
            .map(Path::to_path_buf)
            .or_else(|| fallback.filter(|d| d.is_dir()).map(Path::to_path_buf))
            .or_else(|| home().map(|h| h.join("Music")).filter(|d| d.is_dir()))
            .or_else(home)
            .unwrap_or_else(|| PathBuf::from("/"));
        let typed = current
            .file_name()
            .filter(|_| current.is_file())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut browser = Self {
            purpose,
            dir,
            entries: Vec::new(),
            typed,
            picked: Vec::new(),
            anchor: None,
            error: None,
            entered_by_click: false,
        };
        browser.refresh();
        browser
    }

    pub fn refresh(&mut self) {
        match list(&self.dir, self.purpose) {
            Ok(entries) => {
                self.entries = entries;
                self.error = None;
            }
            Err(e) => {
                self.entries.clear();
                self.error = Some(format!("{}: {e}", self.dir.display()));
            }
        }
    }

    pub fn enter(&mut self, dir: PathBuf) {
        self.dir = dir;
        self.typed.clear();
        self.picked.clear();
        self.anchor = None;
        self.refresh();
    }

    /// A click on entry `index`, a file: alone it picks that file; for samples, Ctrl adds or
    /// removes it and Shift picks every file from the last click to it.
    pub fn click(&mut self, index: usize, mut modifiers: Modifiers) {
        let Some(entry) = self.entries.get(index) else {
            return;
        };
        if self.purpose != Purpose::Samples {
            modifiers = Modifiers::NONE;
        }
        let name = entry.name.clone();
        let files_between = |from: usize, to: usize| -> Vec<String> {
            self.entries[from.min(to)..=from.max(to)]
                .iter()
                .filter(|e| !e.is_dir)
                .map(|e| e.name.clone())
                .collect()
        };
        if modifiers.shift
            && let Some(anchor) = self.anchor
        {
            self.picked = files_between(anchor, index);
        } else if modifiers.command || modifiers.ctrl {
            if self.picked.is_empty() && !self.typed.is_empty() {
                self.picked.push(self.typed.clone());
            }
            if let Some(found) = self.picked.iter().position(|p| *p == name) {
                self.picked.remove(found);
            } else {
                self.picked.push(name);
            }
            let order = |n: &String| self.entries.iter().position(|e| e.name == *n);
            self.picked.sort_by_key(order);
            self.anchor = Some(index);
        } else {
            self.picked = vec![name];
            self.anchor = Some(index);
        }
        self.typed = match self.picked.as_slice() {
            [one] => one.clone(),
            _ => String::new(),
        };
    }

    pub fn up(&mut self) {
        if let Some(parent) = self.dir.parent() {
            self.enter(parent.to_path_buf());
        }
    }

    /// Goes into a typed folder, or returns the typed file when it can be chosen.
    pub fn submit(&mut self) -> Option<Vec<PathBuf>> {
        if self.typed.trim().is_empty() {
            return None;
        }
        let path = resolve(&self.dir, &self.typed);
        if path.is_dir() {
            // Without the `..` a typed path may hold, so Up goes up from where it led.
            self.enter(path.canonicalize().unwrap_or(path));
            None
        } else {
            self.chosen().ok()
        }
    }

    /// The files to open, or the kit file to save to, or why there are none yet.
    pub fn chosen(&self) -> Result<Vec<PathBuf>, String> {
        if self.picked.len() > 1 {
            return Ok(self.picked.iter().map(|name| self.dir.join(name)).collect());
        }
        if self.typed.trim().is_empty() {
            return Err(match self.purpose {
                Purpose::SaveKit => "pick a kit file or type a new name".into(),
                _ => "pick or type a file".into(),
            });
        }
        let path = resolve(&self.dir, &self.typed);
        if self.purpose == Purpose::SaveKit {
            let path = with_kit_extension(path);
            return match path.parent() {
                _ if path.is_dir() => Err(format!("{} is a folder", path.display())),
                Some(folder) if !folder.is_dir() => {
                    Err(format!("{} does not exist", folder.display()))
                }
                _ => Ok(vec![path]),
            };
        }
        if path.is_dir() {
            Err(format!("{} is a folder: Enter opens it", path.display()))
        } else if !path.is_file() {
            Err(format!("{} does not exist", path.display()))
        } else if !self.purpose.lists(&path) {
            Err(match self.purpose {
                Purpose::Samples => "not a wav, flac, mp3, ogg or aiff file".into(),
                _ => format!("not a .{KIT_FILE_EXTENSION} kit file"),
            })
        } else {
            Ok(vec![path])
        }
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Outcome {
        let mut outcome = Outcome::Open;
        let mut enter: Option<PathBuf> = None;
        let mut clicked: Option<usize> = None;
        let mut row_clicked = false;
        let mut up = false;
        let modifiers = ctx.input(|i| i.modifiers);
        egui::Modal::new(egui::Id::new("sample-browser")).show(ctx, |ui| {
            ui.set_width(520.0);
            ui.label(
                RichText::new(self.purpose.title())
                    .heading()
                    .color(palette::TITLE),
            );
            ui.horizontal(|ui| {
                up = ui.button("Up").clicked();
                ui.label(RichText::new(self.dir.display().to_string()).color(palette::TEXT_DIM));
            });
            egui::ScrollArea::vertical()
                .max_height(300.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for (index, entry) in self.entries.iter().enumerate() {
                        let label = if entry.is_dir {
                            format!("{}/", entry.name)
                        } else {
                            entry.name.clone()
                        };
                        let selected = !entry.is_dir
                            && (self.typed == entry.name || self.picked.contains(&entry.name));
                        let response = ui.selectable_label(selected, label);
                        if !response.clicked() {
                            continue;
                        }
                        row_clicked = true;
                        if self.entered_by_click && response.double_clicked() {
                            continue;
                        }
                        if entry.is_dir {
                            enter = Some(self.dir.join(&entry.name));
                        } else if response.double_clicked() {
                            outcome = Outcome::Chosen(vec![self.dir.join(&entry.name)]);
                        } else {
                            clicked = Some(index);
                        }
                    }
                    if self.entries.is_empty() {
                        ui.weak(self.purpose.nothing_here());
                    }
                });
            ui.horizontal(|ui| {
                ui.label("File");
                if self.picked.len() > 1 {
                    ui.label(format!(
                        "{} files, for consecutive keys from the zone's root",
                        self.picked.len()
                    ));
                    return;
                }
                let hint = match self.purpose {
                    Purpose::SaveKit => "new name, /absolute/path or ~/path",
                    _ => "name, /absolute/path or ~/path",
                };
                let field = ui.add(
                    egui::TextEdit::singleline(&mut self.typed)
                        .hint_text(hint)
                        .desired_width(440.0),
                );
                if field.changed() {
                    self.picked.clear();
                }
                if field.lost_focus()
                    && ui.input(|i| i.key_pressed(Key::Enter))
                    && let Some(paths) = self.submit()
                {
                    outcome = Outcome::Chosen(paths);
                }
            });
            if let Some(error) = &self.error {
                ui.colored_label(Color32::LIGHT_RED, error);
            }
            let chosen = self.chosen();
            ui.horizontal(|ui| {
                let action = egui::Button::new(self.purpose.action());
                if ui.add_enabled(chosen.is_ok(), action).clicked()
                    && let Ok(paths) = &chosen
                {
                    outcome = Outcome::Chosen(paths.clone());
                }
                if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                    outcome = Outcome::Cancelled;
                }
                match &chosen {
                    Err(problem) => {
                        ui.weak(problem);
                    }
                    Ok(paths) if self.purpose == Purpose::SaveKit && paths[0].exists() => {
                        ui.weak("replaces the file");
                    }
                    Ok(_) => {}
                }
            });
        });
        if let Some(index) = clicked {
            self.click(index, modifiers);
        }
        if up {
            self.up();
        }
        if row_clicked {
            self.entered_by_click = false;
        }
        if let Some(dir) = enter {
            self.enter(dir);
            self.entered_by_click = true;
        }
        outcome
    }
}

//! The state behind the built-in file browser: what is being chosen, the folder, the
//! listing and the typed name.

use export_file::ExportFormat;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    OpenSong,
    SaveSong,
    /// Where to export the song in this format.
    Export(ExportFormat),
    /// The Godot resource of a layered export, its layers' files beside it.
    ExportLayers,
    /// An audio file to loop as a track's test signal.
    SignalFile,
    /// An Ableton Live set to import.
    ImportSet,
    /// The folder an imported song goes to.
    ImportFolder,
    /// A folder the importer also searches for samples.
    SampleFolder,
}

impl Purpose {
    pub fn title(self) -> &'static str {
        match self {
            Purpose::OpenSong => "Open song",
            Purpose::SaveSong => "Save song as",
            Purpose::Export(_) => "Export song",
            Purpose::ExportLayers => "Export layers for Godot",
            Purpose::SignalFile => "Choose an audio file to loop",
            Purpose::ImportSet => "Import Ableton Live set",
            Purpose::ImportFolder => "Folder for the imported song",
            Purpose::SampleFolder => "Folder with samples",
        }
    }

    /// The extension added to a typed name that lacks it: empty when choosing a folder, or a
    /// file of any audio format.
    pub fn extension(self) -> &'static str {
        match self {
            Purpose::OpenSong | Purpose::SaveSong => "ron",
            Purpose::Export(format) => format.extension(),
            Purpose::ExportLayers => "tres",
            Purpose::ImportSet => "als",
            Purpose::SignalFile | Purpose::ImportFolder | Purpose::SampleFolder => "",
        }
    }

    /// Whether the file at `path` is listed.
    pub fn lists(self, path: &Path) -> bool {
        match self {
            Purpose::SignalFile => sampler_core::is_audio_file(path),
            _ if self.picks_folder() => false,
            _ => path
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case(self.extension())),
        }
    }

    /// The files listed, as "no folders or ... here" names them; `None` for folders only.
    pub fn listed_files(self) -> Option<String> {
        match self {
            Purpose::SignalFile => Some("audio files".into()),
            _ if self.picks_folder() => None,
            _ => Some(format!(".{} files", self.extension())),
        }
    }

    /// Whether the chosen file must already exist.
    pub fn opens(self) -> bool {
        matches!(
            self,
            Purpose::OpenSong | Purpose::SignalFile | Purpose::ImportSet
        )
    }

    /// Whether a folder is chosen (the one shown, or a subfolder named in it).
    pub fn picks_folder(self) -> bool {
        matches!(self, Purpose::ImportFolder | Purpose::SampleFolder)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub is_dir: bool,
}

/// Subfolders (hidden ones left out) and the files `purpose` lists, folders first, by name.
pub fn list(dir: &Path, purpose: Purpose) -> std::io::Result<Vec<Entry>> {
    let mut entries: Vec<Entry> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let is_dir = e.path().is_dir();
            let listed = is_dir || purpose.lists(Path::new(&name));
            (!name.starts_with('.') && listed).then_some(Entry { name, is_dir })
        })
        .collect();
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(entries)
}

/// The user's home folder: `$HOME`, or on Windows `%USERPROFILE%`.
pub fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

/// `name` inside `dir`, with `extension` added unless it already has it or is empty. An
/// absolute or `~/` name ignores `dir`.
pub fn resolve(dir: &Path, name: &str, extension: &str) -> PathBuf {
    let name = name.trim();
    let path = match name.strip_prefix("~/") {
        Some(rest) => home()
            .map(|home| home.join(rest))
            .unwrap_or_else(|| dir.join(rest)),
        None => dir.join(name),
    };
    let has = path
        .extension()
        .is_some_and(|x| x.eq_ignore_ascii_case(extension));
    if has || extension.is_empty() {
        path
    } else {
        let mut with = path.into_os_string();
        with.push(".");
        with.push(extension);
        with.into()
    }
}

/// A file being chosen.
pub struct FileChooser {
    pub purpose: Purpose,
    pub dir: PathBuf,
    pub name: String,
    pub entries: Vec<Entry>,
    pub error: Option<String>,
    /// A click on a folder's row just opened it. Were that the first click of a double-click,
    /// the second is not meant for the row that is under the pointer now.
    pub entered_by_click: bool,
    /// The name field has been given the keyboard, once.
    pub focused: bool,
}

impl FileChooser {
    pub fn new(purpose: Purpose, dir: PathBuf, name: String) -> Self {
        let mut chooser = Self {
            purpose,
            dir,
            name,
            entries: Vec::new(),
            error: None,
            entered_by_click: false,
            focused: false,
        };
        chooser.refresh();
        chooser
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

    pub fn enter(&mut self, name: &str) {
        self.dir = if name == ".." {
            self.dir
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| self.dir.clone())
        } else {
            self.dir.join(name)
        };
        self.refresh();
    }

    /// The path to use, or why there is none yet.
    pub fn chosen(&self) -> Result<PathBuf, String> {
        if self.purpose.picks_folder() {
            let path = resolve(&self.dir, &self.name, "");
            if path.is_file() {
                return Err(format!("{} is a file", path.display()));
            }
            return Ok(path);
        }
        if self.name.trim().is_empty() {
            return Err("type or pick a file name".into());
        }
        let path = resolve(&self.dir, &self.name, self.purpose.extension());
        if self.purpose.opens() && !path.is_file() {
            return Err(format!("{} does not exist", path.display()));
        }
        Ok(path)
    }
}

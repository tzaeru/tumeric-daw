//! The songs opened or saved lately, newest first, for File > Recent. The list is kept in
//! `tumeric-daw/music-maker-recent` in the config folder, one path a line, so it lasts
//! from one start to the next.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

/// How many songs File > Recent lists.
pub const LIMIT: usize = 10;

/// The recent songs. A list made with [`Default`] has no file and lives only in memory, as
/// in tests and scripted runs.
#[derive(Clone, Debug, Default)]
pub struct RecentSongs {
    paths: Vec<PathBuf>,
    file: Option<PathBuf>,
}

impl RecentSongs {
    /// The list kept in the config folder, empty if there is none yet.
    pub fn load() -> Self {
        match list_file(
            std::env::var_os("XDG_CONFIG_HOME"),
            std::env::var_os("HOME"),
            std::env::var_os("APPDATA"),
        ) {
            Some(file) => Self::at(file),
            None => Self::default(),
        }
    }

    /// The list kept in `file`, which every change rewrites.
    pub fn at(file: PathBuf) -> Self {
        let mut recent = Self {
            paths: Vec::new(),
            file: Some(file),
        };
        recent.reload();
        recent
    }

    pub fn paths(&self) -> &[PathBuf] {
        &self.paths
    }

    /// Puts `path` first, made absolute. The file is read again first, so songs another
    /// Music Maker window added since are kept.
    pub fn add(&mut self, path: &Path) -> io::Result<()> {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        self.reload();
        self.paths.retain(|p| *p != path);
        self.paths.insert(0, path);
        self.paths.truncate(LIMIT);
        self.write()
    }

    pub fn clear(&mut self) -> io::Result<()> {
        self.paths.clear();
        self.write()
    }

    fn reload(&mut self) {
        if let Some(text) = self
            .file
            .as_ref()
            .and_then(|file| std::fs::read_to_string(file).ok())
        {
            self.paths = parse(&text);
        }
    }

    fn write(&self) -> io::Result<()> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        // A path that is not UTF-8 or holds a line break stays out of the file.
        let mut text = String::new();
        for path in self.paths.iter().filter_map(|p| p.to_str()) {
            if !path.contains('\n') {
                text.push_str(path);
                text.push('\n');
            }
        }
        std::fs::write(file, text)
    }
}

fn parse(text: &str) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = Vec::new();
    for line in text.lines().filter(|line| !line.is_empty()) {
        let path = PathBuf::from(line);
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    paths.truncate(LIMIT);
    paths
}

/// What the menu shows for each path: its file name, or with its folder's name before it
/// where two songs share a file name.
pub fn labels(paths: &[PathBuf]) -> Vec<String> {
    let name = |path: &Path| {
        path.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string())
    };
    paths
        .iter()
        .map(|path| {
            let shared = paths
                .iter()
                .filter(|other| other.file_name() == path.file_name())
                .count()
                > 1;
            let folder = path.parent().and_then(Path::file_name);
            match folder {
                Some(folder) if shared => format!("{}/{}", folder.to_string_lossy(), name(path)),
                _ => name(path),
            }
        })
        .collect()
}

/// `tumeric-daw/music-maker-recent` in `config_home` (`$XDG_CONFIG_HOME`), else in
/// `home/.config`, else in `app_data` (`%APPDATA%`, all that Windows sets).
fn list_file(
    config_home: Option<OsString>,
    home: Option<OsString>,
    app_data: Option<OsString>,
) -> Option<PathBuf> {
    let config = config_home
        .map(PathBuf::from)
        .or_else(|| home.map(|home| PathBuf::from(home).join(".config")))
        .or_else(|| app_data.map(PathBuf::from))?;
    Some(config.join("tumeric-daw/music-maker-recent"))
}

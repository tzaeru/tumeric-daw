//! Keeps unsaved work safe from a crash: a plugin that goes down takes the whole program
//! with it.
//!
//! Every session has a folder of its own under `tumeric-daw/recovery` in the data folder,
//! with a lock held for as long as it runs. While the song has unsaved changes a copy of it,
//! with the plugins as they sound, is written there every few seconds. The folder goes when
//! the session ends as it should. One that is there with its lock free was left behind by a
//! session that did not; the next start offers its song (see `views::recovery`).

use crate::config;
use anyhow::{Context, Result};
use song::Song;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

/// How often a song that keeps changing is written.
const EVERY: Duration = Duration::from_secs(5);
/// How often one is written again that does not seem to: plugins can change without a word.
const AT_LEAST_EVERY: Duration = Duration::from_secs(30);

const SONG: &str = "song.ron";
/// The file the song was opened from or saved to, as text; not there for a new song.
const PATH: &str = "path";
const LOCK: &str = "lock";

/// `tumeric-daw/recovery` in `$XDG_DATA_HOME`, else in `~/.local/share`, else in `%APPDATA%`.
pub fn folder() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    let data = var("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| var("HOME").map(|home| PathBuf::from(home).join(".local/share")))
        .or_else(|| var("APPDATA").map(PathBuf::from))?;
    Some(data.join("tumeric-daw/recovery"))
}

/// This session's folder.
pub struct Recovery {
    folder: PathBuf,
    /// Locked until the session ends, however it ends.
    lock: Option<File>,
    /// What the song's [changes](crate::session::Session::changes) and number were when it
    /// was last written; `None` while nothing is kept.
    kept: Option<(u64, u64)>,
    last_write: Option<Instant>,
    writer: Option<JoinHandle<std::io::Result<()>>>,
}

impl Recovery {
    /// Makes the session's folder in `root`.
    pub fn start(root: &Path) -> Result<Self> {
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
        let name = format!(
            "{}-{}",
            now.unwrap_or_default().as_millis(),
            std::process::id()
        );
        let folder = root.join(name);
        let start = || -> std::io::Result<File> {
            fs::create_dir_all(&folder)?;
            let lock = File::create(folder.join(LOCK))?;
            lock.lock()?;
            Ok(lock)
        };
        let lock = start().with_context(|| format!("making {}", folder.display()))?;
        Ok(Self {
            folder,
            lock: Some(lock),
            kept: None,
            last_write: None,
            writer: None,
        })
    }

    /// Whether a song at `state` (its changes and number) is to be written now.
    pub fn is_due(&self, state: (u64, u64)) -> bool {
        let pause = match self.kept == Some(state) {
            true => AT_LEAST_EVERY,
            false => EVERY,
        };
        self.last_write.is_none_or(|at| at.elapsed() >= pause)
            && self.writer.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// Writes `song`, at `state`, on a thread of its own. The error is that of the last write.
    pub fn keep(&mut self, song: Song, path: Option<PathBuf>, state: (u64, u64)) -> Result<()> {
        let last = self.settle();
        self.kept = Some(state);
        self.last_write = Some(Instant::now());
        let folder = self.folder.clone();
        self.writer = Some(std::thread::spawn(move || write(&folder, &song, path)));
        last
    }

    /// Waits for the write that runs, if one does.
    pub fn settle(&mut self) -> Result<()> {
        match self.writer.take().map(JoinHandle::join) {
            Some(Ok(result)) => {
                result.with_context(|| format!("writing to {}", self.folder.display()))
            }
            _ => Ok(()),
        }
    }

    /// Forgets the copy: the song has no unsaved changes.
    pub fn forget(&mut self) {
        if self.kept.take().is_some() {
            let _ = self.settle();
            let _ = fs::remove_file(self.folder.join(SONG));
            self.last_write = None;
        }
    }
}

impl Drop for Recovery {
    fn drop(&mut self) {
        let _ = self.settle();
        // The program is going down with a panic: this is what the copy is for.
        if std::thread::panicking() {
            return;
        }
        self.lock = None;
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn write(folder: &Path, song: &Song, path: Option<PathBuf>) -> std::io::Result<()> {
    let text = song.to_ron().map_err(std::io::Error::other)?;
    match path.map(|path| std::path::absolute(&path).unwrap_or(path)) {
        Some(path) => config::replace(&folder.join(PATH), path.to_string_lossy().as_bytes())?,
        None => drop(fs::remove_file(folder.join(PATH))),
    }
    config::replace(&folder.join(SONG), text.as_bytes())
}

/// A song that a session which ended badly left behind.
pub struct LeftBehind {
    folder: PathBuf,
    /// Held so that no other start offers it too.
    lock: File,
    /// The file it was opened from or saved to.
    pub path: Option<PathBuf>,
    /// When it was written.
    pub when: SystemTime,
}

impl LeftBehind {
    /// The songs left behind in `root`, the latest first.
    pub fn find(root: &Path) -> Vec<Self> {
        let folders = fs::read_dir(root).into_iter().flatten().flatten();
        let mut found: Vec<Self> = folders.filter_map(|f| Self::open(f.path())).collect();
        found.sort_by_key(|left| std::cmp::Reverse(left.when));
        found
    }

    fn open(folder: PathBuf) -> Option<Self> {
        let lock = File::open(folder.join(LOCK)).ok()?;
        lock.try_lock().ok()?;
        let Ok(song) = fs::metadata(folder.join(SONG)) else {
            // It had nothing unsaved.
            drop(lock);
            let _ = fs::remove_dir_all(&folder);
            return None;
        };
        let path = fs::read_to_string(folder.join(PATH)).ok();
        Some(Self {
            lock,
            path: path.map(PathBuf::from),
            when: song.modified().unwrap_or(SystemTime::UNIX_EPOCH),
            folder,
        })
    }

    pub fn load(&self) -> Result<Song> {
        let path = self.folder.join(SONG);
        let text =
            fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
        Ok(Song::from_ron(&text)?)
    }

    /// What to call it: its file's name, or that it had none.
    pub fn name(&self) -> String {
        let name = self.path.as_ref().and_then(|path| path.file_name());
        name.map_or("A song never saved".into(), |n| {
            n.to_string_lossy().into_owned()
        })
    }

    /// Deletes it.
    pub fn discard(self) {
        drop(self.lock);
        let _ = fs::remove_dir_all(&self.folder);
    }
}

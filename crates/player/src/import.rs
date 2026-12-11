//! Importing an Ableton Live set on a background thread (the importer decodes and copies
//! samples), and the import report split into blocks for the report window.

use crate::files;
use als_import::Imported;
use anyhow::{Context, Result, anyhow};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// Whether `path` names a Live set.
pub fn is_live_set(path: &Path) -> bool {
    path.extension()
        .is_some_and(|x| x.eq_ignore_ascii_case("als"))
}

/// Where an import goes unless the user picks another folder: `music-maker` beside the set.
pub fn default_out_dir(set: &Path) -> PathBuf {
    set.parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .join("music-maker")
}

/// The song file an import of `set` into `out` writes, replacing one of the same name.
pub fn song_file(set: &Path, out: &Path) -> PathBuf {
    let name = set.file_stem().unwrap_or_default().to_string_lossy();
    out.join(format!("{name}.ron"))
}

/// What an import produced: for the status bar, the report window and opening the song.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportSummary {
    pub set_name: String,
    pub song_path: PathBuf,
    pub report_path: PathBuf,
    /// The import report, Markdown.
    pub report: String,
    /// The report as the report window draws it, split once.
    pub blocks: Vec<Block>,
    pub tracks: usize,
    /// Settings and sounds that became approximations.
    pub approximated: usize,
    /// Missing samples a sound of the same kind stands in for.
    pub substituted: usize,
    /// Missing samples nothing stands in for.
    pub missing: usize,
    /// Devices and settings with no counterpart.
    pub left_out: usize,
}

impl ImportSummary {
    pub fn new(imported: &Imported) -> Self {
        let report = &imported.converted.report;
        let markdown = report.to_markdown();
        ImportSummary {
            set_name: report.set_name.clone(),
            song_path: imported.song_path.clone(),
            report_path: imported.report_path.clone(),
            blocks: report_blocks(&markdown),
            report: markdown,
            tracks: imported.converted.song.tracks.len(),
            approximated: report.tracks.iter().map(|t| t.approximations.len()).sum(),
            substituted: report.substitutions.len(),
            missing: report.missing.len(),
            left_out: report.left_out_count(),
        }
    }

    /// "imported witch4: 7 tracks; 12 approximated, 4 samples substituted, 2 missing".
    pub fn status(&self) -> String {
        let plural = |n: usize| if n == 1 { "" } else { "s" };
        let tracks = format!("{} track{}", self.tracks, plural(self.tracks));
        let mut notes = Vec::new();
        if self.approximated > 0 {
            notes.push(format!("{} approximated", self.approximated));
        }
        if self.substituted > 0 {
            let n = self.substituted;
            notes.push(format!("{n} sample{} substituted", plural(n)));
        }
        if self.missing > 0 {
            let n = self.missing;
            notes.push(format!("{n} sample{} missing", plural(n)));
        }
        if self.left_out > 0 {
            notes.push(format!("{} left out", self.left_out));
        }
        let notes = if notes.is_empty() {
            "nothing approximated or missing".to_owned()
        } else {
            notes.join(", ")
        };
        format!(
            "imported {}: {tracks}; {notes} (File > Import report)",
            self.set_name
        )
    }
}

/// The import report that sits beside a song the importer wrote: `<song name>.import.md`.
pub fn report_file(song: &Path) -> PathBuf {
    let name = song.file_stem().unwrap_or_default().to_string_lossy();
    song.with_file_name(format!("{name}.import.md"))
}

/// An import report as the report window shows it: from this session's import, or read from
/// the `.import.md` beside the open song.
#[derive(Clone, Debug, PartialEq)]
pub struct ReportView {
    /// The line above the report: the import's summary, or where the report was read from.
    pub heading: String,
    pub song_path: PathBuf,
    pub report_path: PathBuf,
    /// Markdown.
    pub report: String,
    pub blocks: Vec<Block>,
}

impl ReportView {
    pub fn of_import(summary: &ImportSummary) -> Self {
        Self {
            heading: summary.status(),
            song_path: summary.song_path.clone(),
            report_path: summary.report_path.clone(),
            report: summary.report.clone(),
            blocks: summary.blocks.clone(),
        }
    }

    /// The report beside the song at `song_path`.
    pub fn read(song_path: &Path) -> Result<Self> {
        let report_path = report_file(song_path);
        let report = std::fs::read_to_string(&report_path)
            .with_context(|| format!("reading {}", report_path.display()))?;
        Ok(Self {
            heading: format!(
                "The report of the import that wrote {}",
                file_name(song_path)
            ),
            song_path: song_path.to_path_buf(),
            blocks: report_blocks(&report),
            report_path,
            report,
        })
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

/// What to import and where.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportRequest {
    pub set: PathBuf,
    pub out: PathBuf,
    /// Searched for missing samples by file name, before the set's own folder.
    pub sample_dirs: Vec<PathBuf>,
}

/// The import dialog's fields: the set, and the folders as typed.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportSetup {
    pub set: PathBuf,
    /// Where the song goes; [`default_out_dir`] to start with.
    pub out: String,
    /// A folder also searched for samples; empty for none.
    pub samples: String,
}

impl ImportSetup {
    pub fn new(set: PathBuf) -> Self {
        ImportSetup {
            out: default_out_dir(&set).display().to_string(),
            samples: String::new(),
            set,
        }
    }

    /// The import to run, or why it cannot run yet.
    pub fn request(&self) -> Result<ImportRequest, String> {
        if self.out.trim().is_empty() {
            return Err("choose a folder for the song".into());
        }
        let out = files::resolve(Path::new(""), &self.out, "");
        if out.is_file() {
            return Err(format!("{} is a file", out.display()));
        }
        let mut sample_dirs = Vec::new();
        if !self.samples.trim().is_empty() {
            let dir = files::resolve(Path::new(""), &self.samples, "");
            if !dir.is_dir() {
                return Err(format!("{} is not a folder", dir.display()));
            }
            sample_dirs.push(dir);
        }
        Ok(ImportRequest {
            set: self.set.clone(),
            out,
            sample_dirs,
        })
    }
}

/// Runs the importer; a panic inside it becomes an error.
pub fn run(request: &ImportRequest) -> Result<ImportSummary> {
    let options = als_import::Options {
        sample_dirs: request.sample_dirs.clone(),
        ..als_import::Options::default()
    };
    let imported =
        std::panic::catch_unwind(|| als_import::import(&request.set, &request.out, &options))
            .map_err(|panic| {
                let why = panic
                    .downcast_ref::<String>()
                    .map(String::as_str)
                    .or_else(|| panic.downcast_ref::<&str>().copied())
                    .unwrap_or("unknown error");
                anyhow!("the importer failed: {why}")
            })?;
    Ok(ImportSummary::new(&imported?))
}

/// An import running on its own thread.
pub struct ImportJob {
    pub request: ImportRequest,
    result: Receiver<Result<ImportSummary>>,
}

impl ImportJob {
    pub fn start(request: ImportRequest) -> Self {
        let (sender, result) = channel();
        let job = request.clone();
        std::thread::spawn(move || {
            let _ = sender.send(run(&job));
        });
        Self { request, result }
    }

    /// The outcome once the import has finished.
    pub fn poll(&self) -> Option<Result<ImportSummary>> {
        match self.result.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                Some(Err(anyhow!("the import thread stopped unexpectedly")))
            }
        }
    }
}

/// One block of the report as the report window draws it. Text keeps its `code` spans;
/// [`spans`] splits them out.
#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Heading {
        level: usize,
        text: String,
    },
    Bullet(String),
    Text(String),
    /// Rows of cells; the first row is the header.
    Table(Vec<Vec<String>>),
    Gap,
}

/// Splits the Markdown the importer writes (headings, bullets, tables, paragraphs) into
/// blocks. Blank lines become one gap; a table's divider row is dropped. Arrows, which the
/// GUI's font lacks, are spelled with ASCII.
pub fn report_blocks(markdown: &str) -> Vec<Block> {
    let markdown = markdown.replace('→', "->").replace('›', ">");
    let mut blocks: Vec<Block> = Vec::new();
    for line in markdown.lines() {
        let line = line.trim_end();
        if line.trim().is_empty() {
            if !matches!(blocks.last(), None | Some(Block::Gap)) {
                blocks.push(Block::Gap);
            }
            continue;
        }
        if let Some(row) = table_row(line) {
            let divider = row
                .iter()
                .all(|cell| !cell.is_empty() && cell.chars().all(|c| matches!(c, '-' | ':')));
            match blocks.last_mut() {
                _ if divider => {}
                Some(Block::Table(rows)) => rows.push(row),
                _ => blocks.push(Block::Table(vec![row])),
            }
            continue;
        }
        let hashes = line.chars().take_while(|&c| c == '#').count();
        let block = if (1..=6).contains(&hashes) && line[hashes..].starts_with(' ') {
            Block::Heading {
                level: hashes,
                text: line[hashes..].trim().to_owned(),
            }
        } else if let Some(item) = line
            .trim_start()
            .strip_prefix("- ")
            .or_else(|| line.trim_start().strip_prefix("* "))
        {
            Block::Bullet(item.trim().to_owned())
        } else {
            Block::Text(line.trim().to_owned())
        };
        blocks.push(block);
    }
    if blocks.last() == Some(&Block::Gap) {
        blocks.pop();
    }
    blocks
}

fn table_row(line: &str) -> Option<Vec<String>> {
    let inner = line.trim().strip_prefix('|')?.strip_suffix('|')?;
    Some(
        inner
            .split('|')
            .map(|cell| cell.trim().to_owned())
            .collect(),
    )
}

/// `text` split at backticks into `(part, is_code)`, empty parts left out.
pub fn spans(text: &str) -> Vec<(&str, bool)> {
    text.split('`')
        .enumerate()
        .filter(|(_, part)| !part.is_empty())
        .map(|(i, part)| (part, i % 2 == 1))
        .collect()
}

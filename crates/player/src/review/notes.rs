//! The notes of a walk through the interface, kept as they are written: `round-3/notes.md` to
//! read, `round-3/answers.json` to go on from, and pictures of the window beside them.

use super::steps::{STEPS, Step};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::{Path, PathBuf};

const ANSWERS: &str = "answers.json";
pub const NOTES: &str = "notes.md";

/// How a step felt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Rating {
    Good,
    Okay,
    NeedsWork,
}

impl Rating {
    pub const ALL: [Rating; 3] = [Rating::Good, Rating::Okay, Rating::NeedsWork];

    pub fn name(self) -> &'static str {
        match self {
            Rating::Good => "Good",
            Rating::Okay => "Okay",
            Rating::NeedsWork => "Needs work",
        }
    }
}

/// What was said about one step.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StepNotes {
    pub rating: Option<Rating>,
    /// By question.
    pub answers: BTreeMap<String, String>,
    pub other: String,
    /// File names beside the notes.
    pub pictures: Vec<String>,
}

impl StepNotes {
    pub fn is_empty(&self) -> bool {
        self.rating.is_none()
            && self.other.trim().is_empty()
            && self.pictures.is_empty()
            && self.answers.values().all(|answer| answer.trim().is_empty())
    }
}

/// Everything said in a round, by step id.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Notes {
    /// The step to go on from.
    pub step: String,
    pub finished: bool,
    /// They are shown in the main window rather than in one of their own.
    pub embedded: bool,
    /// The window and its scale, as the notes were written.
    pub screen: String,
    pub steps: BTreeMap<String, StepNotes>,
}

impl Notes {
    pub fn of(&mut self, step: &Step) -> &mut StepNotes {
        self.steps.entry(step.id.to_owned()).or_default()
    }

    pub fn has(&self, step: &Step) -> bool {
        self.steps.get(step.id).is_some_and(|n| !n.is_empty())
    }

    /// The notes as Markdown, in the order of the steps.
    pub fn markdown(&self, round: u32) -> String {
        let mut text = format!(
            "# Music Maker: notes on the interface, round {round}\n\n\
             Written in the walk that `just ui-analysis` starts. The steps are in \
             `crates/player/src/review/steps.rs`; pictures are beside this file.\n"
        );
        if !self.screen.is_empty() {
            let _ = write!(text, "\n{}\n", self.screen);
        }
        let mut silent = Vec::new();
        for (index, step) in STEPS.iter().enumerate() {
            let Some(notes) = self.steps.get(step.id).filter(|n| !n.is_empty()) else {
                silent.push(step.title);
                continue;
            };
            let _ = write!(text, "\n## {}. {}", index + 1, step.title);
            if let Some(rating) = notes.rating {
                let _ = write!(text, ": {}", rating.name().to_lowercase());
            }
            text.push('\n');
            // Also answers to questions that have since been reworded.
            for (question, answer) in &notes.answers {
                if !answer.trim().is_empty() {
                    let _ = write!(text, "\n**{question}**\n\n{}\n", answer.trim());
                }
            }
            if !notes.other.trim().is_empty() {
                let _ = write!(text, "\n**Anything else**\n\n{}\n", notes.other.trim());
            }
            for picture in &notes.pictures {
                let _ = write!(text, "\n![{}]({picture})\n", step.title);
            }
        }
        if !silent.is_empty() {
            let _ = write!(text, "\nNothing said about: {}.\n", silent.join("; "));
        }
        text
    }
}

/// A round of notes and its folder.
pub struct Round {
    pub number: u32,
    pub folder: PathBuf,
    pub notes: Notes,
}

impl Round {
    /// The newest round in `folder`, or a new one when there is none or it was finished.
    pub fn open(folder: &Path) -> Result<Self> {
        let folder = std::path::absolute(folder)?;
        let newest = newest_round(&folder);
        if newest > 0 {
            let round = folder.join(format!("round-{newest}"));
            let text = std::fs::read_to_string(round.join(ANSWERS))
                .with_context(|| format!("reading {}", round.join(ANSWERS).display()))?;
            let notes: Notes = serde_json::from_str(&text)
                .with_context(|| format!("reading {}", round.join(ANSWERS).display()))?;
            if !notes.finished {
                return Ok(Self {
                    number: newest,
                    folder: round,
                    notes,
                });
            }
        }
        let round = Self {
            number: newest + 1,
            folder: folder.join(format!("round-{}", newest + 1)),
            notes: Notes::default(),
        };
        std::fs::create_dir_all(&round.folder)?;
        round.write()?;
        Ok(round)
    }

    pub fn notes_file(&self) -> PathBuf {
        self.folder.join(NOTES)
    }

    pub fn write(&self) -> Result<()> {
        let answers = serde_json::to_string_pretty(&self.notes)?;
        for (name, text) in [
            (ANSWERS, answers),
            (NOTES, self.notes.markdown(self.number)),
        ] {
            crate::config::replace(&self.folder.join(name), text.as_bytes())
                .with_context(|| format!("writing {}", self.folder.join(name).display()))?;
        }
        Ok(())
    }
}

/// The highest number among the `round-N` folders, or 0.
fn newest_round(folder: &Path) -> u32 {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .filter_map(|entry| {
            let name = entry.file_name();
            name.to_str()?.strip_prefix("round-")?.parse().ok()
        })
        .max()
        .unwrap_or(0)
}

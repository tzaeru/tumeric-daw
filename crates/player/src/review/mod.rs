//! The walk through the interface (`just ui-analysis`): step by step it opens an example, points
//! at a part of the window, says what to try and asks how it went. The answers are kept as
//! notes to work from ([`notes`]); [`crate::views::review`] draws its window.

pub mod notes;
pub mod steps;

use crate::studio::Studio;
use crate::templates;
use crate::views::Area;
use anyhow::{Context, Result};
use notes::{Notes, Round};
use std::path::PathBuf;
use steps::{Example, STEPS, Step};

/// Where the walk finds the example songs, and where the notes go.
#[derive(Clone, Debug)]
pub struct Folders {
    pub examples: PathBuf,
    pub notes: PathBuf,
}

pub struct Review {
    examples: PathBuf,
    round: Round,
    step: usize,
    /// The step's example waits: the user's own song has unsaved changes.
    pub waiting: bool,
    /// The part of the window being pointed at, and since when (egui's time).
    pub pointing: Option<(Area, Option<f64>)>,
    /// The last step is behind: the window says where the notes are.
    pub done: bool,
    pub closed: bool,
}

impl Review {
    /// Goes on with the newest round of notes, unless that one was finished.
    pub fn open(folders: &Folders) -> Result<Self> {
        let round = Round::open(&folders.notes)
            .with_context(|| format!("opening the notes in {}", folders.notes.display()))?;
        let step = STEPS.iter().position(|step| step.id == round.notes.step);
        Ok(Self {
            examples: folders.examples.clone(),
            round,
            step: step.unwrap_or(0),
            waiting: false,
            pointing: None,
            done: false,
            closed: false,
        })
    }

    pub fn step(&self) -> &'static Step {
        &STEPS[self.step]
    }

    pub fn index(&self) -> usize {
        self.step
    }

    pub fn notes(&self) -> &Notes {
        &self.round.notes
    }

    pub fn round(&self) -> &Round {
        &self.round
    }

    /// Changes the notes and writes them down.
    pub fn note(&mut self, change: impl FnOnce(&mut Notes)) -> Result<()> {
        change(&mut self.round.notes);
        self.round.write()
    }

    /// Goes to the step at `index` and sets its example up, unless that would lose unsaved
    /// changes to a song of the user's own.
    pub fn go_to(&mut self, index: usize, studio: &mut Studio) -> Result<()> {
        self.step = index.min(STEPS.len() - 1);
        self.done = false;
        let id = self.step().id;
        self.note(|notes| {
            notes.step = id.to_owned();
            notes.finished = false;
        })?;
        self.waiting = studio.session.is_dirty();
        match self.waiting {
            true => Ok(()),
            false => self.set_up(studio),
        }
    }

    /// Opens the step's example afresh, as a copy that belongs to no file.
    pub fn set_up(&mut self, studio: &mut Studio) -> Result<()> {
        self.waiting = false;
        let step = self.step();
        let song = match step.example {
            Example::New => {
                let instrument = studio.catalog.default_instrument();
                templates::one_track(instrument.map(|entry| entry.plugin_ref()).as_ref())
            }
            Example::Song(name) => {
                let path = self.examples.join(format!("{name}.ron"));
                engine::song_files::load(&path)
                    .with_context(|| format!("opening the example {}", path.display()))?
            }
        };
        studio.replace_song(song, None);
        studio.session.scratch = true;
        studio.views.bottom = Default::default();
        studio.views.show_help = false;
        (step.prepare)(studio);
        self.point();
        Ok(())
    }

    /// Points at the step's part of the window for a moment.
    pub fn point(&mut self) {
        self.pointing = self.step().area.map(|area| (area, None));
    }

    pub fn finish(&mut self) -> Result<()> {
        self.done = true;
        self.note(|notes| notes.finished = true)
    }

    /// The name for the next picture of the step.
    pub fn picture_name(&self) -> String {
        let id = self.step().id;
        let taken = |name: &str| self.round.folder.join(name).exists();
        (1..)
            .map(|n| format!("{id}-{n}.png"))
            .find(|name| !taken(name))
            .expect("some number is free")
    }
}

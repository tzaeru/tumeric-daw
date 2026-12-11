//! The studio's part of a proposal: opening the dialog, a request from start to stop, and
//! the pattern its answer becomes.

use super::{Instrument, Instruments, Job, Setup, prompt};
use crate::edit::arrangement;
use crate::studio::{LogLevel, Studio, notes_text};
use crate::views::BottomTab;
use anyhow::{Result, anyhow, bail};
use song::{Note, Tick, TrackId};
use std::time::Duration;

impl Studio {
    /// Opens the Propose dialog for a new pattern on `track`. With `place_at` (the dialog was
    /// asked for in the arrangement) a clip of the pattern goes there.
    pub fn open_propose(&mut self, track: TrackId, place_at: Option<Tick>) {
        if self.propose.is_some() || self.song().track(track).is_none() {
            return;
        }
        let open = self.pattern_of(track);
        let setup = Setup::new(self.song(), track, open, place_at);
        self.views.dialogs.propose = Some(setup);
    }

    /// Sends the request the dialog describes, on a background thread;
    /// [`poll`](Self::poll) takes the answer. A request that cannot be sent is explained in
    /// the dialog.
    pub fn start_propose(&mut self) {
        if self.propose.is_some() {
            return;
        }
        let Some(setup) = self.views.dialogs.propose.clone() else {
            return;
        };
        let error = match self.propose_job(&setup) {
            Ok(job) => {
                let name = &job.pattern.name;
                self.log.info(format!("asking Claude for {name:?}..."));
                self.propose = Some(job);
                None
            }
            Err(error) => Some(format!("{error:#}")),
        };
        if let Some(dialog) = &mut self.views.dialogs.propose {
            dialog.error = error;
        }
    }

    fn propose_job(&mut self, setup: &Setup) -> Result<Job> {
        if let Some(problem) = setup.problem() {
            bail!(problem);
        }
        let instruments = self.instruments(setup);
        let song = self.song();
        let prompt =
            prompt::build(song, setup, &instruments).ok_or_else(|| anyhow!("the track is gone"))?;
        let pattern = setup.pattern(song);
        let assistant = self.assistant.clone();
        Ok(Job::start(
            assistant,
            prompt,
            setup.track,
            setup.place_at,
            pattern,
        ))
    }

    /// What a request says of the instruments: the track's own, and the other tracks' when it
    /// tells what they play.
    fn instruments(&mut self, setup: &Setup) -> Instruments {
        let others = setup.alongside().is_some();
        let tracks: Vec<(TrackId, String)> = self
            .song()
            .tracks
            .iter()
            .filter(|track| others || track.id == setup.track)
            .map(|track| {
                let plugin = track.instrument().map(|slot| slot.plugin_id.as_str());
                let name = plugin.map_or("", |id| self.catalog.name_of(id));
                (track.id, name.to_owned())
            })
            .collect();
        let mut instruments = Instruments::new();
        for (track, name) in tracks {
            let keys = self.key_names(track);
            let keys = keys.map(|names| (*names).clone()).unwrap_or_default();
            instruments.insert(track, Instrument { name, keys });
        }
        instruments
    }

    /// Takes a finished request's answer: its pattern is added and the dialog closes, or the
    /// dialog says why nothing was added.
    pub(crate) fn poll_propose(&mut self) {
        let Some(result) = self.propose.as_ref().and_then(Job::poll) else {
            return;
        };
        let job = self.propose.take().expect("polled above");
        match result.and_then(|notes| self.add_proposed(&job, notes)) {
            Ok(summary) => {
                self.views.dialogs.propose = None;
                self.log.summary(LogLevel::Info, summary);
            }
            Err(error) => {
                let reason = format!("{error:#}");
                self.log.summary(
                    LogLevel::Error,
                    format!("no pattern was proposed: {reason}"),
                );
                if let Some(dialog) = &mut self.views.dialogs.propose {
                    dialog.error = Some(reason);
                }
            }
        }
    }

    /// Adds the job's pattern with `notes`, and its clip, as one undo step, and opens it.
    /// Returns the line for the log.
    fn add_proposed(&mut self, job: &Job, notes: Vec<Note>) -> Result<String> {
        let track = job.track;
        let mut pattern = job.pattern.clone();
        let (name, length, count) = (pattern.name.clone(), pattern.length, notes.len());
        pattern.notes = notes;
        let made =
            self.edit(|song| arrangement::add_pattern_clip(song, track, pattern, job.place_at));
        let (id, clip) = made.ok_or_else(|| anyhow!("the track is gone"))?;
        match clip {
            Some(clip) => {
                self.show_placed(track, id, clip);
                let end = self.song().arrangement[clip].start + length;
                self.views.arrangement.cursor = Some((track, end));
            }
            None => {
                self.select_pattern(track, id);
                self.views.bottom = BottomTab::Pattern;
            }
        }
        let on = self.song().track(track).map_or("", |t| t.name.as_str());
        Ok(format!("proposed {name:?} on {on}: {}", notes_text(count)))
    }

    /// Stops a running request (the CLI is killed); nothing is added.
    pub fn cancel_propose(&mut self) {
        if let Some(job) = self.propose.take() {
            job.cancel(Duration::from_secs(1));
            self.log.info("the pattern proposal was stopped");
        }
    }
}

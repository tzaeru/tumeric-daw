//! Proposing a pattern: the user says what a new pattern is about and how long it is, and
//! Claude answers with notes that become an ordinary pattern on the track.
//!
//! [`prompt`] writes the request from the song and the dialog's [`Setup`]; [`answer`] reads
//! the notes out of the reply. Both are pure. Between them sits an
//! [`Assistant`](assistant::Assistant), text in and text out: [`assistant::ClaudeCli`] runs
//! the `claude` command. A [`Job`] takes a request through the three on a background thread.
//! The studio's part (opening the dialog, starting and stopping a job, adding the pattern) is
//! `flow`.

pub mod answer;
pub mod assistant;
mod flow;
pub mod prompt;

use anyhow::{Result, anyhow};
use assistant::Assistant;
use song::{Highlight, Note, Pattern, PatternId, Song, Tick, TrackId};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

/// The longest pattern the dialog asks for, in bars.
pub const MAX_BARS: u32 = 16;
/// The longest description the dialog takes, in characters.
pub const MAX_ABOUT_CHARS: usize = 2000;
/// The longest name a pattern gets from its description, in characters.
const MAX_NAME_CHARS: usize = 24;

/// The Propose dialog's fields.
#[derive(Clone, Debug, PartialEq)]
pub struct Setup {
    /// The track the pattern is for.
    pub track: TrackId,
    /// The pattern open on that track when the dialog opened: the first of the patterns sent
    /// along, and the one whose highlight can be kept to.
    pub open: Option<PatternId>,
    /// Where a clip of the new pattern goes: set when the dialog was opened from the
    /// arrangement.
    pub place_at: Option<Tick>,
    /// What the pattern is about, in the user's words.
    pub about: String,
    pub bars: u32,
    /// Send the track's other patterns along.
    pub own_patterns: bool,
    /// Send what the other tracks play where the clip goes; only with `place_at`.
    pub other_tracks: bool,
    /// Ask to stay in the open pattern's highlighted scale or chord, when it has one.
    pub stay_in_highlight: bool,
    /// Why the last request added nothing.
    pub error: Option<String>,
    /// The description field has been given the keyboard.
    pub focused: bool,
}

impl Setup {
    /// A dialog for a new pattern on `track`, as long as `open` (the pattern open there)
    /// rounded up to whole bars, else one bar, with every kind of context switched on.
    pub fn new(
        song: &Song,
        track: TrackId,
        open: Option<PatternId>,
        place_at: Option<Tick>,
    ) -> Self {
        let bar = song.timing().ticks_per_bar().max(1);
        let open_length = open
            .and_then(|id| song.track(track)?.pattern(id))
            .map(|pattern| pattern.length);
        let bars = open_length.map_or(1, |length| length.div_ceil(bar).clamp(1, MAX_BARS as Tick));
        Self {
            track,
            open,
            place_at,
            about: String::new(),
            bars: bars as u32,
            own_patterns: true,
            other_tracks: true,
            stay_in_highlight: true,
            error: None,
            focused: false,
        }
    }

    /// The new pattern's length in ticks.
    pub fn length(&self, song: &Song) -> Tick {
        self.bars.clamp(1, MAX_BARS) as Tick * song.timing().ticks_per_bar().max(1)
    }

    /// The highlight of the pattern that was open, while it has one.
    pub fn highlight<'a>(&self, song: &'a Song) -> Option<&'a Highlight> {
        let open = song.track(self.track)?.pattern(self.open?)?;
        open.highlight.as_ref()
    }

    /// The scale or chord the request asks to stay in.
    pub fn scale<'a>(&self, song: &'a Song) -> Option<&'a Highlight> {
        self.highlight(song).filter(|_| self.stay_in_highlight)
    }

    /// Where the span starts whose other tracks the request tells about.
    pub fn alongside(&self) -> Option<Tick> {
        self.place_at.filter(|_| self.other_tracks)
    }

    /// Why the request cannot be sent yet.
    pub fn problem(&self) -> Option<&'static str> {
        self.about
            .trim()
            .is_empty()
            .then_some("say what the pattern is about")
    }

    /// The pattern to be, still without notes: named from the description, and highlighting
    /// the scale or chord it was asked to stay in.
    pub fn pattern(&self, song: &Song) -> Pattern {
        let mut pattern = Pattern::new(PatternId(0), name_from(&self.about), self.length(song));
        pattern.highlight = self.scale(song).cloned();
        pattern
    }
}

/// A short pattern name from a description: the words of its first clause that fit in
/// [`MAX_NAME_CHARS`] characters.
pub fn name_from(about: &str) -> String {
    let line = about.lines().map(str::trim).find(|line| !line.is_empty());
    let line = line.unwrap_or("");
    let clause = line.split([',', '.', ';', ':', '!', '?']).next();
    let clause = clause
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .unwrap_or(line);
    let mut name = String::new();
    for word in clause.split_whitespace() {
        let space = usize::from(!name.is_empty());
        if name.chars().count() + space + word.chars().count() > MAX_NAME_CHARS {
            break;
        }
        if space == 1 {
            name.push(' ');
        }
        name.push_str(word);
    }
    if name.is_empty() {
        // A first word longer than a name, or no words at all.
        name = clause.chars().take(MAX_NAME_CHARS).collect();
    }
    if name.is_empty() {
        name = "Proposal".into();
    }
    name
}

/// What the studio knows of a track's instrument that the song does not say.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Instrument {
    /// The plugin's name; empty for a track without one.
    pub name: String,
    /// The keys of a Tumeric Sampler kit that play a drum pad or another named zone.
    pub keys: BTreeMap<u8, String>,
}

/// The instruments of the tracks a request tells about.
pub type Instruments = BTreeMap<TrackId, Instrument>;

/// A request on its way, on a thread of its own.
pub struct Job {
    pub track: TrackId,
    /// Where a clip of the pattern goes.
    pub place_at: Option<Tick>,
    /// The pattern to be, without its notes.
    pub pattern: Pattern,
    pub started: Instant,
    cancel: Arc<AtomicBool>,
    result: Receiver<Result<Vec<Note>>>,
}

impl Job {
    /// Asks `assistant` for the notes of `pattern` with `prompt` (see [`prompt::build`]).
    pub fn start(
        assistant: Arc<dyn Assistant>,
        prompt: String,
        track: TrackId,
        place_at: Option<Tick>,
        pattern: Pattern,
    ) -> Self {
        let (sender, result) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let (stop, length) = (cancel.clone(), pattern.length);
        std::thread::spawn(move || {
            let answer = assistant.answer(&prompt::system(), &prompt, &stop);
            let notes = answer.and_then(|text| answer::parse(&text, length));
            let _ = sender.send(notes);
        });
        Self {
            track,
            place_at,
            pattern,
            started: Instant::now(),
            cancel,
            result,
        }
    }

    /// The notes, or why there are none, once the answer is in.
    pub fn poll(&self) -> Option<Result<Vec<Note>>> {
        match self.result.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                Some(Err(anyhow!("the request's thread stopped unexpectedly")))
            }
        }
    }

    /// Tells the assistant to give up (the CLI is killed) and waits up to `timeout` for it to
    /// have done so.
    pub fn cancel(&self, timeout: Duration) {
        self.cancel.store(true, Ordering::Relaxed);
        let _ = self.result.recv_timeout(timeout);
    }
}

impl Drop for Job {
    /// A job nobody waits for any more does not keep the CLI running.
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

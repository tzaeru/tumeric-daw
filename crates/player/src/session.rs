//! The open song with its file, unsaved-changes flag and undo history.

use crate::knobs::KnobStep;
use song::{LastExport, Song};
use std::path::PathBuf;

/// How many undo steps are kept.
const UNDO_LIMIT: usize = 200;

/// The song being edited. Every change goes through a
/// [`begin`](Self::begin)/[`end`](Self::end) gesture, so it can be undone and the engine
/// knows (through [`revision`](Self::revision)) when to sync.
pub struct Session {
    song: Song,
    pub path: Option<PathBuf>,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// A gesture (e.g. a drag) is open: its snapshot is on the undo stack.
    gesture: Option<Gesture>,
    revision: u64,
    saved_revision: Option<u64>,
    /// Plugin parameters changed since saving; they live in the plugins, not the song.
    plugins_dirty: bool,
    /// How often plugin changes were reported or the last export changed, for
    /// [`changes`](Self::changes).
    quiet_changes: u64,
    /// The song's last export changed since saving (it is no undo step).
    export_dirty: bool,
    /// A copy to try things on (the examples of the walk through the interface): until it is
    /// saved as a song of its own, nothing is lost when it goes.
    pub scratch: bool,
}

struct Gesture {
    touched: bool,
}

/// One step of the history: the song as it was (or will be), or plugin parameters changed.
enum Step {
    Song(Song),
    Knobs(KnobStep),
}

/// What [`Session::undo`] or [`Session::redo`] stepped over.
#[derive(Debug, PartialEq)]
pub enum Stepped {
    /// The song changed.
    Song,
    /// Plugin parameters are to go back to their `before` values (undo) or on to their
    /// `after` values (redo); they live in the plugins, so the caller sets them.
    Knobs(KnobStep),
}

impl Session {
    pub fn new(song: Song, path: Option<PathBuf>) -> Self {
        Self {
            song,
            path,
            undo: Vec::new(),
            redo: Vec::new(),
            gesture: None,
            revision: 0,
            // A freshly opened or new song has nothing to lose yet.
            saved_revision: Some(0),
            plugins_dirty: false,
            quiet_changes: 0,
            export_dirty: false,
            scratch: false,
        }
    }

    pub fn song(&self) -> &Song {
        &self.song
    }

    /// Increases with every change to the song, including undo and redo.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn is_dirty(&self) -> bool {
        if self.scratch && self.path.is_none() {
            return false;
        }
        self.plugins_dirty || self.export_dirty || self.saved_revision != Some(self.revision)
    }

    /// Records that plugin parameters changed (they are saved with the song's plugin states).
    pub fn mark_plugins_dirty(&mut self) {
        self.plugins_dirty = true;
        self.quiet_changes += 1;
    }

    /// Increases with every change to the song, its plugins or its last export.
    pub fn changes(&self) -> u64 {
        self.revision + self.quiet_changes
    }

    /// Remembers the song's last export, for Export again: a change to save, but not an undo
    /// step, and undo and redo keep it.
    pub fn remember_export(&mut self, export: LastExport) {
        if self.song.last_export.as_ref() != Some(&export) {
            self.song.last_export = Some(export);
            self.export_dirty = true;
            self.quiet_changes += 1;
        }
    }

    /// Counts the song as changed since it was saved, as one brought back after a crash is.
    pub fn mark_unsaved(&mut self) {
        self.saved_revision = None;
        self.quiet_changes += 1;
    }

    /// Forgets unsaved changes without saving (scripted runs quit without asking).
    pub fn mark_saved_quietly(&mut self) {
        self.saved_revision = Some(self.revision);
        self.plugins_dirty = false;
        self.export_dirty = false;
    }

    pub fn mark_saved(&mut self, path: PathBuf) {
        self.path = Some(path);
        self.mark_saved_quietly();
    }

    /// Opens a gesture whose changes undo as one step. `snapshot` is the song to return to,
    /// normally the current song with the live plugin states stored into it, so undoing the
    /// removal of a plugin brings back its sound. Nested calls are ignored.
    pub fn begin(&mut self, snapshot: Song) {
        if self.gesture.is_some() {
            return;
        }
        self.push_undo(Step::Song(snapshot));
        self.gesture = Some(Gesture { touched: false });
    }

    fn push_undo(&mut self, step: Step) {
        self.undo.push(step);
        if self.undo.len() > UNDO_LIMIT {
            self.undo.remove(0);
        }
    }

    /// Adds plugin parameter changes as an undo step. During a gesture it goes below the
    /// gesture's snapshot, which must stay on top until the gesture ends.
    pub fn push_knobs(&mut self, step: KnobStep) {
        match self.gesture {
            Some(_) => {
                let below = self.undo.len().saturating_sub(1);
                self.undo.insert(below, Step::Knobs(step));
            }
            None => self.push_undo(Step::Knobs(step)),
        }
        self.redo.clear();
        self.mark_plugins_dirty();
    }

    /// What Undo would undo, when it is plugin parameters: the step's label.
    pub fn undo_label(&self) -> Option<&str> {
        label(self.undo.last())
    }

    pub fn redo_label(&self) -> Option<&str> {
        label(self.redo.last())
    }

    /// The song for changing inside a gesture. Call only when something really changes: a
    /// gesture whose song was never borrowed leaves no undo step.
    pub fn song_mut(&mut self) -> &mut Song {
        match &mut self.gesture {
            Some(gesture) => gesture.touched = true,
            // An edit outside a gesture still gets its own undo step.
            None => {
                self.push_undo(Step::Song(self.song.clone()));
                self.redo.clear();
            }
        }
        self.revision += 1;
        &mut self.song
    }

    /// Closes the gesture; it becomes one undo step if it changed anything.
    pub fn end(&mut self) {
        let Some(gesture) = self.gesture.take() else {
            return;
        };
        let unchanged = !gesture.touched
            || matches!(self.undo.last(),
                Some(Step::Song(before)) if same_ignoring_plugin_states(before, &self.song));
        if unchanged {
            self.undo.pop();
        } else {
            // Only a real change makes the undone steps unreachable.
            self.redo.clear();
        }
    }

    pub fn in_gesture(&self) -> bool {
        self.gesture.is_some()
    }

    /// Replaces the song without an undo step, e.g. to write plugin states before saving.
    pub fn replace_quietly(&mut self, song: Song) {
        self.song = song;
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty() && self.gesture.is_none()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty() && self.gesture.is_none()
    }

    pub fn undo(&mut self) -> Option<Stepped> {
        if !self.can_undo() {
            return None;
        }
        let step = self.undo.pop().expect("checked");
        let (back, stepped) = self.step(step);
        self.redo.push(back);
        Some(stepped)
    }

    pub fn redo(&mut self) -> Option<Stepped> {
        if !self.can_redo() {
            return None;
        }
        let step = self.redo.pop().expect("checked");
        let (back, stepped) = self.step(step);
        self.undo.push(back);
        Some(stepped)
    }

    /// Takes a step from the history: a song becomes current (keeping the last export), and
    /// the step that leads back is returned for the other stack.
    fn step(&mut self, step: Step) -> (Step, Stepped) {
        match step {
            Step::Song(mut song) => {
                song.last_export = self.song.last_export.clone();
                self.revision += 1;
                let current = std::mem::replace(&mut self.song, song);
                (Step::Song(current), Stepped::Song)
            }
            Step::Knobs(knobs) => {
                self.mark_plugins_dirty();
                (Step::Knobs(knobs.clone()), Stepped::Knobs(knobs))
            }
        }
    }
}

fn label(step: Option<&Step>) -> Option<&str> {
    match step? {
        Step::Knobs(knobs) => Some(&knobs.label),
        Step::Song(_) => None,
    }
}

/// Whether two songs differ only in their plugins' saved states and bundle hints, which
/// undo snapshots carry but edits never change.
fn same_ignoring_plugin_states(a: &Song, b: &Song) -> bool {
    let strip = |song: &Song| {
        let mut song = song.clone();
        for slot in song.stored_slots_mut() {
            slot.state = None;
            slot.state_damage = None;
            slot.bundle = None;
        }
        song
    };
    a.tracks.len() == b.tracks.len() && strip(a) == strip(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> Session {
        Session::new(Song::new("test"), None)
    }

    /// One complete change, as a gesture of one step.
    fn edit(s: &mut Session, change: impl FnOnce(&mut Song)) {
        s.begin(s.song().clone());
        change(s.song_mut());
        s.end();
    }

    #[test]
    fn undo_history_and_dirty_state_follow_every_change() {
        let mut s = session();
        edit(&mut s, |song| song.bpm = 90.0);
        assert_eq!(s.song().bpm, 90.0);
        assert!(s.undo().is_some());
        assert_eq!(s.song().bpm, 120.0);
        assert!(s.redo().is_some());
        assert_eq!(s.song().bpm, 90.0);
        assert!(s.redo().is_none());

        // A gesture is one step, and an empty one is none.
        let mut s = session();
        s.begin(s.song().clone());
        for bpm in [100.0, 101.0, 102.0] {
            s.song_mut().bpm = bpm;
        }
        assert!(!s.can_undo(), "not while dragging");
        s.end();
        assert!(s.undo().is_some());
        assert_eq!(s.song().bpm, 120.0);
        assert!(!s.can_undo());

        s.begin(s.song().clone());
        s.end();
        assert!(!s.can_undo(), "untouched gesture leaves nothing");

        s.begin(s.song().clone());
        s.song_mut().bpm = 120.0;
        s.end();
        assert!(
            !s.can_undo(),
            "a gesture that changed nothing leaves nothing"
        );

        // A gesture that changes nothing keeps redo.
        let mut s = session();
        edit(&mut s, |song| song.bpm = 90.0);
        s.undo();
        // A click that touches the song without changing it, e.g. a drag that went nowhere.
        s.begin(s.song().clone());
        let bpm = s.song().bpm;
        s.song_mut().bpm = bpm;
        s.end();
        assert!(s.can_redo(), "redo survives");
        assert!(s.redo().is_some());
        assert_eq!(s.song().bpm, 90.0);

        // A new edit clears redo.
        let mut s = session();
        edit(&mut s, |song| song.bpm = 90.0);
        s.undo();
        edit(&mut s, |song| song.bpm = 80.0);
        assert!(!s.can_redo());

        // Dirty state and the revision.
        let mut s = Session::new(Song::new("x"), Some("x.ron".into()));
        assert!(!s.is_dirty());
        edit(&mut s, |song| song.bpm = 90.0);
        assert!(s.is_dirty());
        s.mark_saved("x.ron".into());
        assert!(!s.is_dirty());
        s.undo();
        assert!(s.is_dirty(), "undo after saving is a change");
        s.redo();
        assert!(s.is_dirty(), "dirty is judged by revision, not content");

        // Plugin changes make it dirty until saved.
        let mut s = session();
        s.mark_saved("a.ron".into());
        s.mark_plugins_dirty();
        assert!(s.is_dirty());
        s.mark_saved("a.ron".into());
        assert!(!s.is_dirty());

        // The revision counts every change; `changes` also counts plugin changes.
        let mut s = session();
        let r0 = s.revision();
        edit(&mut s, |song| song.bpm = 90.0);
        let r1 = s.revision();
        s.undo();
        assert!(r1 > r0 && s.revision() > r1);
        let c0 = s.changes();
        s.mark_plugins_dirty();
        assert!(s.changes() > c0);

        // The last export is saved with the song, but undo and redo keep it.
        let mut s = session();
        edit(&mut s, |song| song.bpm = 90.0);
        s.mark_saved("a.ron".into());
        let export = LastExport {
            path: "/game/a.ogg".into(),
            format: song::ExportedFormat::Vorbis { quality: 6 },
            sample_rate: 48_000,
            looping: song::ExportedLoop::Loop,
            layers: false,
        };
        s.remember_export(export.clone());
        assert!(s.is_dirty());
        s.undo();
        assert_eq!(s.song().last_export.as_ref(), Some(&export));
        s.redo();
        assert_eq!(s.song().last_export.as_ref(), Some(&export));
    }
}

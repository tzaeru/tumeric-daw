//! Recording what is played live into a pattern: a take collects the notes the engine reports
//! (see [`engine::PlayedNote`]) at their place in the pattern, and they join the pattern as
//! one edit when the take ends.

use crate::grid;
use song::{Note, PatternId, Tick, TrackId};

/// One recording pass into a pattern, from arming (or play) to stop (or disarming).
#[derive(Clone, Debug)]
pub struct Take {
    pub track: TrackId,
    pub pattern: PatternId,
    /// The pattern's length when the take started.
    length: Tick,
    /// The grid step starts snap to, or `None` to keep them as played.
    quantize: Option<Tick>,
    held: Vec<Held>,
    /// The notes recorded so far, in pattern ticks.
    pub notes: Vec<Note>,
}

/// A note still held: where it started in the pattern, and when.
#[derive(Clone, Copy, Debug)]
pub struct Held {
    pub key: u8,
    pub velocity: f32,
    pub start: Tick,
    /// Ticks into playback when it started.
    pub elapsed: f64,
}

impl Take {
    pub fn new(track: TrackId, pattern: PatternId, length: Tick, quantize: Option<Tick>) -> Self {
        Self {
            track,
            pattern,
            length: length.max(1),
            quantize,
            held: Vec::new(),
            notes: Vec::new(),
        }
    }

    /// A key went down at `position` in the pattern (`None`: outside every clip of it, so
    /// it is not recorded), `elapsed` ticks into playback.
    pub fn note_on(&mut self, key: u8, velocity: f32, position: Option<f64>, elapsed: f64) {
        self.end(key, elapsed);
        let Some(position) = position else { return };
        self.held.push(Held {
            key,
            velocity,
            start: grid::quantize(position, self.quantize.unwrap_or(1), self.length),
            elapsed,
        });
    }

    /// A key came up `elapsed` ticks into playback: its note is recorded, as long as it was
    /// held but cut at the pattern's end.
    pub fn note_off(&mut self, key: u8, elapsed: f64) {
        self.end(key, elapsed);
    }

    /// The notes still held.
    pub fn held(&self) -> &[Held] {
        &self.held
    }

    /// Ends the notes still held at `elapsed` and returns every note of the take.
    pub fn finish(mut self, elapsed: f64) -> Vec<Note> {
        let keys: Vec<u8> = self.held.iter().map(|h| h.key).collect();
        for key in keys {
            self.end(key, elapsed);
        }
        self.notes
    }

    fn end(&mut self, key: u8, elapsed: f64) {
        let Some(index) = self.held.iter().position(|h| h.key == key) else {
            return;
        };
        let held = self.held.remove(index);
        let played = (elapsed - held.elapsed).round().max(1.0) as Tick;
        self.notes.push(Note {
            start: held.start,
            length: played.min(self.length - held.start).max(1),
            key,
            velocity: held.velocity,
        });
    }
}

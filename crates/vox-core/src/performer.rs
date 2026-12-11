//! Plays a score: follows its keys with the inertia of a mouth and gives the state of the
//! voice at each moment.

use crate::phone::Shape;
use crate::score::{DRIVE_WIDTH, Drive, Key, SHAPE_WIDTH, Score};

/// The voice at one moment.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub shape: Shape,
    pub drive: Drive,
    /// Semitones around the speaking pitch.
    pub pitch: f32,
}

/// Glides to its target as two one-pole stages in series: a critically damped motion that
/// starts and ends gently and never overshoots.
#[derive(Clone, Copy, Debug)]
struct Follower<const W: usize> {
    target: [f32; W],
    middle: [f32; W],
    value: [f32; W],
    tau: f32,
    next_key: usize,
}

impl<const W: usize> Follower<W> {
    fn new() -> Self {
        Self {
            target: [0.0; W],
            middle: [0.0; W],
            value: [0.0; W],
            tau: 0.0,
            next_key: 0,
        }
    }

    fn snap(&mut self, value: [f32; W]) {
        self.target = value;
        self.middle = value;
        self.value = value;
    }

    /// Takes up the keys due by `clock`, then moves `ms` towards the target.
    fn follow(&mut self, keys: &[Key<W>], clock: f32, ms: f32) -> [f32; W] {
        while let Some(key) = keys.get(self.next_key).filter(|key| key.at <= clock) {
            self.target = key.target;
            self.tau = key.tau;
            self.next_key += 1;
            if key.tau <= 0.0 {
                self.snap(key.target);
            }
        }
        if self.tau > 0.0 {
            let step = 1.0 - (-ms / self.tau).exp();
            for index in 0..W {
                self.middle[index] += step * (self.target[index] - self.middle[index]);
                self.value[index] += step * (self.middle[index] - self.value[index]);
            }
        }
        self.value
    }
}

pub struct Performer {
    score: Score,
    clock: f32,
    shape: Follower<SHAPE_WIDTH>,
    drive: Follower<DRIVE_WIDTH>,
    pitch: Follower<1>,
    /// A held key stops the clock at the score's hold point.
    hold: bool,
    key_down: bool,
}

impl Performer {
    pub fn new() -> Self {
        Self {
            score: Score::empty(),
            clock: 0.0,
            shape: Follower::new(),
            drive: Follower::new(),
            pitch: Follower::new(),
            hold: false,
            key_down: false,
        }
    }

    pub fn start(&mut self, score: Score, hold: bool) {
        self.score = score;
        self.clock = 0.0;
        self.hold = hold;
        self.key_down = true;
        self.shape = Follower::new();
        self.drive = Follower::new();
        self.pitch = Follower::new();
        // The mouth is in place and the narrowing set before the first sound; only the
        // levels start from nothing.
        if let Some(first) = self.score.shape.keys().first() {
            self.shape.snap(first.target);
        }
        if let Some(first) = self.score.drive.keys().first() {
            let quiet = Drive {
                voice: 0.0,
                breath: 0.0,
                hiss: 0.0,
                creak: 0.0,
                ..Drive::from_array(first.target)
            };
            self.drive.snap(quiet.to_array());
        }
    }

    /// The key is let go: a held sound moves on.
    pub fn release(&mut self) {
        self.key_down = false;
    }

    pub fn is_holding(&self) -> bool {
        self.hold && self.key_down && self.clock >= self.score.hold_at
    }

    pub fn is_done(&self) -> bool {
        self.clock >= self.score.end
    }

    /// Moves `ms` on and returns the voice's state.
    pub fn advance(&mut self, ms: f32) -> Frame {
        if !self.is_holding() {
            self.clock += ms;
        }
        let clock = self.clock;
        Frame {
            shape: Shape::from_array(self.shape.follow(self.score.shape.keys(), clock, ms)),
            drive: Drive::from_array(self.drive.follow(self.score.drive.keys(), clock, ms)),
            pitch: self.pitch.follow(self.score.pitch.keys(), clock, ms)[0],
        }
    }
}

impl Default for Performer {
    fn default() -> Self {
        Self::new()
    }
}

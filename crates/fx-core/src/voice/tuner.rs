//! Steers the voice toward the guide's notes: how far, how soon and how firmly are all set,
//! from a gentle lean to the hard snap of pop vocal tuning.
//!
//! Each reading a note is chosen to aim for, of the guide's notes in the octaves around the
//! voice: the nearest one, where a note's distance from the note aimed for before counts as
//! well. It counts in full for a voice [`OFF_THE_NOTE`] semitones or more away from the note,
//! less the nearer the voice is, and not at all for a voice right on it. So a singer who
//! leaps to a note gets that note, a wobbling voice half way between two notes is not thrown
//! from one to the other, and a spoken voice, whose own pitch says little, is carried along
//! the guide's melody instead of jumping to whichever octave is nearest.
//!
//! If the note is within reach (the reach's edge is soft), the shift heads for `amount` of the
//! way there, gliding over the smooth time: none lands on the note at once, a short glide
//! flattens every wobble, a long one moves only where the voice sits on average, so vibrato
//! and slides between notes stay. The tuner's grip rises over the attack once there is a note
//! to steer to, which lets a sung note's start through as it was, and falls over the release
//! once there is none, so the voice drifts back to where it was sung.

use super::guide::Notes;

/// A silence or consonant longer than this starts a new phrase: its first note is met with no
/// grip, as the first one was.
const PHRASE_GAP_SECONDS: f32 = 0.12;
/// With less grip than this nothing is heard of the shift, so it can jump to a new note.
const SLACK: f32 = 0.02;
/// A voice this many semitones from a note, or more, is not singing it: the note's distance
/// from the one aimed for before then counts in full.
const OFF_THE_NOTE: f32 = 2.0;
/// A reach of an octave takes in every note, and has no edge.
const EVERY_NOTE: f32 = 12.0;
/// The note aimed for is remembered through this long a silence, so the next phrase carries
/// the line on.
const LINE_SECONDS: f32 = 2.0;
/// Over this last share of the reach the hold fades out.
const EDGE: f32 = 0.25;
/// Where the voice sits is its pitch averaged over about this long, a little under one cycle
/// of vibrato; a step of more than [`NEW_NOTE`] semitones is a new note and starts it afresh.
const CENTRE_MS: f32 = 120.0;
const NEW_NOTE: f32 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tuning {
    /// 0..1: how much of the way to the note the voice is moved.
    pub amount: f32,
    /// Notes further off than this many semitones are left alone.
    pub reach: f32,
    pub attack_ms: f32,
    pub smooth_ms: f32,
    pub release_ms: f32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Tuner {
    /// Where the shift is heading in semitones, smoothed.
    toward: f32,
    /// 0..1: how firmly the tuner holds.
    grip: f32,
    /// Seconds since the voice last had a pitch.
    gap: f32,
    /// The key number of the note aimed for, kept through a short silence.
    aim: Option<f32>,
    /// Where the voice sits: its pitch as a key number with the wobble averaged out.
    centre: f32,
}

impl Tuner {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// The shift in semitones for the next `seconds`. `pitch` is the voice's as a key number,
    /// `None` while it has none; `notes` are the ones to steer toward.
    pub fn step(&mut self, pitch: Option<f32>, notes: Notes, tuning: &Tuning, seconds: f32) -> f32 {
        let Some(pitch) = pitch else {
            self.gap += seconds;
            return self.grip * self.toward;
        };
        let fresh = self.gap > PHRASE_GAP_SECONDS;
        if fresh {
            self.grip = 0.0;
        }
        if self.gap > LINE_SECONDS {
            self.aim = None;
        }
        self.gap = 0.0;
        if fresh || (pitch - self.centre).abs() > NEW_NOTE {
            self.centre = pitch;
        } else {
            self.centre += (pitch - self.centre) * approach(CENTRE_MS, seconds);
        }

        // Whether a note is within reach is asked of where the voice sits, not of every
        // wobble, and the reach has a soft edge: full hold up to most of it, none beyond it.
        let centre = self.centre;
        let hold_on = |key: f32| {
            if tuning.reach >= EVERY_NOTE {
                return 1.0;
            }
            let short_of_reach = tuning.reach - (key - centre).abs();
            (short_of_reach / (EDGE * tuning.reach)).clamp(0.0, 1.0)
        };
        let line = self.aim;
        let cost = |key: f32| {
            let off = (key - pitch).abs();
            let leap = line.map_or(0.0, |line| (key - line).abs());
            off + (off / OFF_THE_NOTE).min(1.0) * leap
        };
        self.aim = around(notes, pitch)
            .filter(|&key| hold_on(key) > 0.0)
            .min_by(|&a, &b| cost(a).total_cmp(&cost(b)));
        let hold = self.aim.map_or(0.0, hold_on);
        if let Some(aim) = self.aim {
            let goal = tuning.amount * (aim - pitch);
            if self.grip < SLACK {
                self.toward = goal;
            } else {
                self.toward += (goal - self.toward) * approach(tuning.smooth_ms, seconds);
            }
        }
        let pace_ms = if hold > self.grip {
            tuning.attack_ms
        } else {
            tuning.release_ms
        };
        self.grip += (hold - self.grip) * approach(pace_ms, seconds);
        self.grip * self.toward
    }
}

/// Each of `notes` in the octave below `pitch` and in the one above, as key numbers.
fn around(notes: Notes, pitch: f32) -> impl Iterator<Item = f32> {
    (0..12)
        .filter(move |&class| notes.has(class))
        .flat_map(move |class| {
            let above = pitch + (class as f32 - pitch).rem_euclid(12.0);
            [above - 12.0, above]
        })
}

/// The share of the remaining way a value covers in `seconds`, when it covers 63 % in `ms`.
fn approach(ms: f32, seconds: f32) -> f32 {
    if ms <= 0.0 {
        1.0
    } else {
        1.0 - (-1000.0 * seconds / ms).exp()
    }
}

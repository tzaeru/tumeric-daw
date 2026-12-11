//! Steers the voice toward the guide's notes, gently: how far, how soon and how firmly are
//! all set.
//!
//! Each reading the nearest guide note in any octave is found, and the tuner aims for it
//! unless the note it was aiming for is nearly as close: a wobbling voice half way between two
//! notes is not thrown from one to the other. If the note is within reach (the reach's edge is
//! soft), the shift heads for `amount` of the way there, gliding over the smooth time: a short glide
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
/// Another note must be this many semitones closer than the one aimed for to take its place.
const STICKS: f32 = 0.6;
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
    /// The key number of the note aimed for.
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
            self.aim = None;
        }
        self.gap = 0.0;
        if fresh || (pitch - self.centre).abs() > NEW_NOTE {
            self.centre = pitch;
        } else {
            self.centre += (pitch - self.centre) * approach(CENTRE_MS, seconds);
        }

        let nearest = notes.nearest(pitch).map(|distance| pitch + distance);
        let still_played = self
            .aim
            .filter(|aim| notes.has(aim.round().rem_euclid(12.0) as usize));
        let aim = match (still_played, nearest) {
            (Some(kept), Some(near)) if (kept - pitch).abs() <= (near - pitch).abs() + STICKS => {
                Some(kept)
            }
            _ => nearest,
        };
        // Whether the note is within reach is asked of where the voice sits, not of every
        // wobble, and the reach has a soft edge: full hold up to most of it, none beyond it.
        let hold = aim.map_or(0.0, |aim| {
            let short_of_reach = tuning.reach - (aim - self.centre).abs();
            (short_of_reach / (EDGE * tuning.reach)).clamp(0.0, 1.0)
        });
        self.aim = aim.filter(|_| hold > 0.0);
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

/// The share of the remaining way a value covers in `seconds`, when it covers 63 % in `ms`.
fn approach(ms: f32, seconds: f32) -> f32 {
    if ms <= 0.0 {
        1.0
    } else {
        1.0 - (-1000.0 * seconds / ms).exp()
    }
}

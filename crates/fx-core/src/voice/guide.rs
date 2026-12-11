//! Hears which notes another line of music plays: the sidechain's primary notes, as pitch
//! classes (C, C♯, D…) in any octave.
//!
//! One narrow resonator per semitone, E1 to C8, listens to the sidechain thinned out to about
//! 12 kHz. A note sounds at its own semitone and at its harmonics, which land on other
//! semitones (the octave, the fifth above that, the next octave, the third…). So a note counts
//! as played by how strong the harmonic series that starts on it is, and only if the series'
//! own bottom is there: that is what tells an A from the D whose third harmonic an A is.
//! The strongest notes, up to a set number, are the guide.
//!
//! Semitones are close together at the bottom (E1 and F1 are 2.5 Hz apart), so a low resonator
//! needs a few tenths of a second to tell them apart. A bass note is known sooner than that by
//! its harmonics, which sit further apart.

use std::f32::consts::{PI, TAU};

use crate::svf::{Svf, SvfCoefficients};

/// The most notes the guide follows at once.
pub const MAX_NOTES: u32 = 4;

/// Key numbers (60 is middle C) of the resonators, and the highest note looked for.
const LOWEST_KEY: i32 = 28;
const HIGHEST_KEY: i32 = 108;
const HIGHEST_NOTE: i32 = 96;
const ANALYSIS_RATE: f32 = 12_000.0;
/// What is left above this before thinning out would fold down onto the resonators.
const TOP_HZ: f32 = 4_000.0;
const READ_SECONDS: f32 = 0.005;
/// A resonator's bandwidth as a share of its frequency. Two in a row leave a note a semitone
/// off 18 dB down.
const WIDTH: f32 = 0.045;
/// The harmonics looked for, as semitones above the note, and how much each counts.
const HARMONICS: [(i32, f32); 6] = [
    (0, 1.0),
    (12, 0.8),
    (19, 0.6),
    (24, 0.5),
    (28, 0.4),
    (31, 0.3),
];
/// How much the second harmonic counts as the series' bottom: a bass note's fundamental may
/// be below the resonators or below what its speaker plays.
const OCTAVE_AS_BOTTOM: f32 = 0.8;
/// A note joins the guide at this share of the strongest note's strength, and leaves below
/// the second.
const JOINS: f32 = 0.5;
const LEAVES: f32 = 0.35;
/// A sidechain quieter than this (-54 dB at its loudest semitone) plays no notes.
const SILENT: f32 = 0.002;
/// The resonators ring on after a note stops, the low ones for most of a second. So the
/// sidechain's own level is followed too, as its peak falling away over [`LEVEL_SECONDS`]:
/// once that has been silent for [`HANG_SECONDS`], no notes play, whatever still rings.
const LEVEL_SECONDS: f32 = 0.01;
const HANG_SECONDS: f32 = 0.06;
/// Louder than any sidechain should be: what a broken host sends beyond it is held here, so
/// the resonators cannot ring up without end.
const LOUDEST: f32 = 8.0;
/// Resonators above this share of the thinned rate would hear folded sound.
const HIGHEST_SHARE: f32 = 0.45;
const A4_KEY: f32 = 69.0;
const A4_HZ: f32 = 440.0;

/// The frequency of a key number, fractions allowed, with A4 (69) at 440 Hz.
pub fn key_hz(key: f32) -> f32 {
    A4_HZ * ((key - A4_KEY) / 12.0).exp2()
}

/// The key number of a frequency.
pub fn hz_key(hz: f32) -> f32 {
    A4_KEY + 12.0 * (hz / A4_HZ).log2()
}

/// A set of pitch classes: C is 0, C♯ 1, up to B, 11.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Notes(u16);

impl Notes {
    pub const NONE: Self = Self(0);
    /// Every semitone.
    pub const ALL: Self = Self(0x0FFF);

    pub fn of(classes: &[usize]) -> Self {
        Self(
            classes
                .iter()
                .fold(0, |bits, class| bits | 1 << (class % 12)),
        )
    }

    pub fn has(self, class: usize) -> bool {
        self.0 >> (class % 12) & 1 == 1
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn count(self) -> u32 {
        self.0.count_ones()
    }

    /// One bit per pitch class, C lowest.
    pub fn bits(self) -> u16 {
        self.0
    }

    /// How far it is in semitones from `key` (a key number, fractions allowed) to the nearest
    /// of these notes in any octave: positive when the note is above.
    pub fn nearest(self, key: f32) -> Option<f32> {
        (0..12)
            .filter(|&class| self.has(class))
            .map(|class| {
                let up = (class as f32 - key).rem_euclid(12.0);
                if up > 6.0 { up - 12.0 } else { up }
            })
            .min_by(|a, b| a.abs().total_cmp(&b.abs()))
    }
}

/// Two one-pole resonators in a row at one frequency, as complex numbers that turn by the
/// frequency's angle every sample.
#[derive(Clone, Copy, Debug, Default)]
struct Resonator {
    /// One sample's turn, already scaled by the decay.
    turn: (f32, f32),
    feed: f32,
    first: (f32, f32),
    second: (f32, f32),
}

impl Resonator {
    /// A resonator at `hz`; one above what the rate can carry never rings.
    fn new(hz: f32, rate: f32) -> Self {
        let decay = (-PI * WIDTH * hz / rate).exp();
        let angle = TAU * hz / rate;
        let carried = hz < HIGHEST_SHARE * rate;
        Self {
            turn: (decay * angle.cos(), decay * angle.sin()),
            feed: if carried { 1.0 - decay } else { 0.0 },
            ..Self::default()
        }
    }

    #[inline]
    fn push(&mut self, x: f32) {
        let (cos, sin) = self.turn;
        let first = (
            self.first.0 * cos - self.first.1 * sin + self.feed * x,
            self.first.0 * sin + self.first.1 * cos,
        );
        self.second = (
            self.second.0 * cos - self.second.1 * sin + self.feed * first.0,
            self.second.0 * sin + self.second.1 * cos + self.feed * first.1,
        );
        self.first = first;
    }

    /// The amplitude of a steady sine at the resonator's frequency. A ring that has died away
    /// is put to rest, so it never turns denormal.
    fn level(&mut self) -> f32 {
        let level = 2.0 * self.second.0.hypot(self.second.1);
        if level < 1e-12 && self.first.0.hypot(self.first.1) < 1e-12 {
            self.first = (0.0, 0.0);
            self.second = (0.0, 0.0);
        }
        level
    }

    fn reset(&mut self) {
        self.first = (0.0, 0.0);
        self.second = (0.0, 0.0);
    }
}

pub struct Guide {
    thinning: usize,
    until_kept: usize,
    lowpass: [Svf; 2],
    lowpass_coefficients: SvfCoefficients,
    resonators: Vec<Resonator>,
    levels: Vec<f32>,
    read_every: usize,
    until_read: usize,
    /// The sidechain's peak level, falling away, and how much of it is left a sample later.
    level: f32,
    level_kept: f32,
    /// Readings in a row that found the sidechain silent, and how many end the notes.
    silent_readings: usize,
    hang_readings: usize,
    limit: u32,
    notes: Notes,
}

impl Guide {
    pub fn new(sample_rate: f32) -> Self {
        let thinning = (sample_rate / ANALYSIS_RATE).round().max(1.0) as usize;
        let rate = sample_rate / thinning as f32;
        let resonators: Vec<Resonator> = (LOWEST_KEY..=HIGHEST_KEY)
            .map(|key| Resonator::new(key_hz(key as f32), rate))
            .collect();
        let read_every = ((rate * READ_SECONDS).round() as usize).max(1);
        Self {
            thinning,
            until_kept: thinning,
            lowpass: Default::default(),
            lowpass_coefficients: SvfCoefficients::butterworth(TOP_HZ, sample_rate),
            levels: vec![0.0; resonators.len()],
            resonators,
            read_every,
            until_read: read_every,
            level: 0.0,
            level_kept: (-1.0 / (LEVEL_SECONDS * rate)).exp(),
            silent_readings: 0,
            hang_readings: (HANG_SECONDS / READ_SECONDS).round() as usize,
            limit: MAX_NOTES,
            notes: Notes::NONE,
        }
    }

    pub fn reset(&mut self) {
        self.until_kept = self.thinning;
        for filter in &mut self.lowpass {
            filter.reset();
        }
        for resonator in &mut self.resonators {
            resonator.reset();
        }
        self.until_read = self.read_every;
        self.level = 0.0;
        self.silent_readings = 0;
        self.notes = Notes::NONE;
    }

    /// How many notes the guide follows at most, the strongest first.
    pub fn set_limit(&mut self, notes: u32) {
        self.limit = notes.clamp(1, MAX_NOTES);
    }

    /// The notes the sidechain plays now.
    pub fn notes(&self) -> Notes {
        self.notes
    }

    /// Takes one sample of the sidechain.
    #[inline]
    pub fn push(&mut self, sample: f32) {
        let coefficients = &self.lowpass_coefficients;
        let sample = sample.clamp(-LOUDEST, LOUDEST);
        let low = self.lowpass[0].process(sample, coefficients).low;
        let low = self.lowpass[1].process(low, coefficients).low;
        self.until_kept -= 1;
        if self.until_kept > 0 {
            return;
        }
        self.until_kept = self.thinning;
        self.level = low.abs().max(self.level * self.level_kept);
        for resonator in &mut self.resonators {
            resonator.push(low);
        }
        self.until_read -= 1;
        if self.until_read == 0 {
            self.until_read = self.read_every;
            self.read();
        }
    }

    fn read(&mut self) {
        for (level, resonator) in self.levels.iter_mut().zip(&mut self.resonators) {
            *level = resonator.level();
        }
        self.silent_readings = if self.level < SILENT {
            self.silent_readings + 1
        } else {
            0
        };
        let stopped = self.silent_readings > self.hang_readings;
        if stopped || self.levels.iter().all(|&level| level < SILENT) {
            self.notes = Notes::NONE;
            return;
        }

        let level = |key: i32| {
            self.levels
                .get((key - LOWEST_KEY) as usize)
                .copied()
                .unwrap_or(0.0)
        };
        let mut strengths = [0.0f32; 12];
        for key in LOWEST_KEY..=HIGHEST_NOTE {
            let bottom = level(key) + OCTAVE_AS_BOTTOM * level(key + 12);
            let series: f32 = HARMONICS
                .iter()
                .map(|&(above, weight)| weight * level(key + above))
                .sum();
            let class = key.rem_euclid(12) as usize;
            strengths[class] = strengths[class].max((bottom * series).sqrt());
        }

        let strongest = strengths.iter().copied().fold(0.0, f32::max);
        let mut picked = Notes::NONE;
        for _ in 0..self.limit {
            let next = (0..12)
                .filter(|&class| !picked.has(class))
                .max_by(|&a, &b| strengths[a].total_cmp(&strengths[b]));
            let Some(class) = next else { break };
            let share = if self.notes.has(class) { LEAVES } else { JOINS };
            if strengths[class] < share * strongest {
                break;
            }
            picked = Notes(picked.0 | 1 << class);
        }
        self.notes = picked;
    }
}

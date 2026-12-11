//! Tumeric Voice: changes the character of a sung or spoken voice (more feminine or masculine,
//! deeper or thinner, darker or brighter, breathier), moves its pitch, and gently steers it
//! toward the notes another line of music plays on the sidechain.
//!
//! Signal flow: the input is kept in two lines. A [`tracker`] follows the voice's pitch; a
//! [`guide`] hears the sidechain's notes; a [`tuner`] turns the two into a small pitch shift
//! that grows and lets go smoothly. The [`shifter`] re-lays the voice one glottal cycle at a
//! time, which moves pitch and formants apart from each other, and the [`tone`] stage adds the
//! shelves and the breath.
//!
//! One voice at a time: a choir or a chord has no single pitch to follow, and passes through
//! with only its formants and tone changed. The output is [`Shifter::latency`] late, dry signal
//! included, about 20 ms.

pub mod guide;
pub mod shifter;
pub mod tone;
pub mod tracker;
pub mod tuner;

use std::ops::RangeInclusive;

use crate::delay_line::DelayLine;
use crate::effect::{StereoEffect, Transport, clamp, finite, key_sample};
use crate::gain::{MIX, dry_wet};
use crate::smoothing::Smoother;

use guide::Guide;
pub use guide::{MAX_NOTES, Notes, hz_key, key_hz};
use shifter::{Shift, Shifter};
use tone::{Character, Tone};
use tracker::{Reading, Tracker};
use tuner::{Tuner, Tuning};

pub const GENDER: RangeInclusive<f32> = -1.0..=1.0;
pub const BODY: RangeInclusive<f32> = -1.0..=1.0;
pub const COLOUR: RangeInclusive<f32> = -1.0..=1.0;
pub const BREATH: RangeInclusive<f32> = 0.0..=1.0;
pub const SEMITONES: RangeInclusive<f32> = -12.0..=12.0;
pub const CENTS: RangeInclusive<f32> = -100.0..=100.0;
pub const FORMANT: RangeInclusive<f32> = -6.0..=6.0;
pub const AMOUNT: RangeInclusive<f32> = 0.0..=1.0;
pub const REACH: RangeInclusive<f32> = 0.25..=6.0;
pub const ATTACK_MS: RangeInclusive<f32> = 0.0..=500.0;
pub const SMOOTH_MS: RangeInclusive<f32> = 0.0..=500.0;
pub const RELEASE_MS: RangeInclusive<f32> = 10.0..=2000.0;
pub const NOTES: RangeInclusive<u32> = 1..=MAX_NOTES;

/// What the voice is steered toward.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TuneTo {
    /// The notes the sidechain plays, in any octave.
    #[default]
    Sidechain,
    /// The nearest semitone, whatever plays.
    Semitones,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VoiceSettings {
    /// -1 masculine, 1 feminine: moves the formants, and a little of the chest and the air.
    /// The pitch stays, so a melody stays in key.
    pub gender: f32,
    /// -1 thin, 1 deep.
    pub body: f32,
    /// -1 dark, 1 bright.
    pub colour: f32,
    /// 0..1: from the voice as it is to a whisper.
    pub breath: f32,
    /// Pitch shift in semitones, fractions allowed.
    pub semitones: f32,
    /// Fine pitch shift on top, in cents.
    pub cents: f32,
    /// Formant shift in semitones, on top of what Gender and Body do.
    pub formant: f32,
    pub tune_to: TuneTo,
    /// 0..1: how much of the way to the note the voice is moved. 0 switches tuning off.
    pub amount: f32,
    /// Notes further off than this many semitones leave the voice alone.
    pub reach: f32,
    /// How long the tuner takes to take hold once there is a note to steer toward.
    pub attack_ms: f32,
    /// How slowly the shift follows the voice: short flattens vibrato, long keeps it.
    pub smooth_ms: f32,
    /// How long the tuner takes to let go once there is no note within reach.
    pub release_ms: f32,
    /// How many of the sidechain's notes are followed at once, the strongest first.
    pub notes: u32,
    pub mix: f32,
}

impl Default for VoiceSettings {
    fn default() -> Self {
        Self {
            gender: 0.0,
            body: 0.0,
            colour: 0.0,
            breath: 0.0,
            semitones: 0.0,
            cents: 0.0,
            formant: 0.0,
            tune_to: TuneTo::Sidechain,
            amount: 0.6,
            reach: 2.0,
            attack_ms: 60.0,
            smooth_ms: 100.0,
            release_ms: 250.0,
            notes: 3,
            mix: 1.0,
        }
    }
}

/// What the effect is doing, for a display.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VoiceMeter {
    /// The voice's pitch as a key number (60 is middle C, fractions allowed) after the Pitch
    /// shift and before tuning; `None` while it has no pitch.
    pub pitch: Option<f32>,
    /// How far the tuner moves it, in semitones.
    pub tuning: f32,
    /// The notes it is steered toward.
    pub notes: Notes,
}

pub struct Voice {
    sample_rate: f32,
    settings: VoiceSettings,
    lines: [DelayLine; 2],
    tracker: Tracker,
    guide: Guide,
    tuner: Tuner,
    shifter: Shifter,
    tone: Tone,
    /// The pitch and formant ratios in force, set at every reading.
    shift: Shift,
    mix: Smoother,
    meter: VoiceMeter,
    primed: bool,
}

impl Voice {
    /// What the effect is doing now.
    pub fn meter(&self) -> VoiceMeter {
        self.meter
    }

    fn character(&self) -> Character {
        let settings = &self.settings;
        Character::new(
            clamp(settings.gender, &GENDER),
            clamp(settings.body, &BODY),
            clamp(settings.colour, &COLOUR),
            clamp(settings.formant, &FORMANT),
            clamp(settings.breath, &BREATH),
        )
    }

    fn tuning(&self) -> Tuning {
        let settings = &self.settings;
        Tuning {
            amount: clamp(settings.amount, &AMOUNT),
            reach: clamp(settings.reach, &REACH),
            attack_ms: clamp(settings.attack_ms, &ATTACK_MS),
            smooth_ms: clamp(settings.smooth_ms, &SMOOTH_MS),
            release_ms: clamp(settings.release_ms, &RELEASE_MS),
        }
    }

    /// The semitones the Pitch knobs ask for.
    fn transposition(&self) -> f32 {
        clamp(self.settings.semitones, &SEMITONES) + clamp(self.settings.cents, &CENTS) / 100.0
    }

    fn listens_to_sidechain(&self) -> bool {
        self.settings.tune_to == TuneTo::Sidechain && self.settings.amount > 0.0
    }

    /// Takes a reading of the voice: the shifter follows its cycle, and the tuner decides how
    /// far to move it until the next reading.
    fn heard(&mut self, reading: Reading) {
        self.shifter.follow(reading);
        let transposition = self.transposition();
        let pitch = match reading {
            Reading::Voiced { period } => Some(hz_key(self.sample_rate / period) + transposition),
            Reading::Unvoiced => None,
        };
        let notes = match self.settings.tune_to {
            TuneTo::Sidechain if self.listens_to_sidechain() => self.guide.notes(),
            TuneTo::Sidechain => Notes::NONE,
            TuneTo::Semitones => Notes::ALL,
        };
        let seconds = self.tracker.hop_samples() as f32 / self.sample_rate;
        let tuning = self.tuner.step(pitch, notes, &self.tuning(), seconds);
        self.shift = Shift {
            pitch: ((transposition + tuning) / 12.0).exp2(),
            formant: (self.character().formant / 12.0).exp2(),
        };
        self.meter = VoiceMeter {
            pitch,
            tuning,
            notes,
        };
    }
}

impl StereoEffect for Voice {
    type Settings = VoiceSettings;

    fn new(sample_rate: f32) -> Self {
        let shifter = Shifter::new(sample_rate);
        let line = DelayLine::new(shifter.memory());
        Self {
            sample_rate,
            settings: VoiceSettings::default(),
            lines: [line.clone(), line],
            tracker: Tracker::new(sample_rate),
            guide: Guide::new(sample_rate),
            tuner: Tuner::default(),
            shifter,
            tone: Tone::new(sample_rate),
            shift: Shift::NONE,
            mix: Smoother::new(VoiceSettings::default().mix, sample_rate),
            meter: VoiceMeter::default(),
            primed: false,
        }
    }

    fn reset(&mut self) {
        for line in &mut self.lines {
            line.clear();
        }
        self.tracker.reset();
        self.guide.reset();
        self.tuner.reset();
        self.shifter.reset();
        self.tone.reset();
        self.meter = VoiceMeter::default();
        self.primed = false;
    }

    fn set(&mut self, settings: &VoiceSettings) {
        let snap = !self.primed;
        self.primed = true;
        self.settings = *settings;
        self.guide.set_limit(settings.notes);
        self.tone.set(&self.character(), snap);
        self.mix.set(clamp(settings.mix, &MIX), snap);
        if snap {
            self.shift = Shift {
                pitch: (self.transposition() / 12.0).exp2(),
                formant: (self.character().formant / 12.0).exp2(),
            };
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], transport: &Transport) {
        self.process_keyed(left, right, &[], &[], transport);
    }

    fn process_keyed(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        key_left: &[f32],
        key_right: &[f32],
        _transport: &Transport,
    ) {
        let listening = self.listens_to_sidechain();
        let latency = self.shifter.latency();
        for (index, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
            let input = [finite(*l), finite(*r)];
            for (line, &sample) in self.lines.iter_mut().zip(&input) {
                line.push(sample);
            }
            if let Some(reading) = self.tracker.push(0.5 * (input[0] + input[1])) {
                self.heard(reading);
            }
            if listening {
                let key = key_sample(key_left, index) + key_sample(key_right, index);
                self.guide.push(0.5 * key);
            }
            let shifted = self.shifter.next(&self.lines, self.shift);
            let voice = self.tone.next(shifted);
            let mix = self.mix.next();
            *l = dry_wet(self.lines[0].at(latency + 1), voice[0], mix);
            *r = dry_wet(self.lines[1].at(latency + 1), voice[1], mix);
        }
    }

    fn tail_samples(&self) -> u32 {
        self.shifter.tail() as u32
    }

    fn latency_samples(&self) -> u32 {
        self.shifter.latency() as u32
    }
}

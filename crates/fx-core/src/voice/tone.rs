//! What the character sliders mean for the voice, and the last stage that colours it: a low
//! and a high shelf, and breath.
//!
//! Breath is the shifted voice multiplied by a sine whose frequency wanders at random around
//! zero. That smears every harmonic into a band of noise around where it was, so the result
//! hisses with the voice's own vowels and consonants, as a whisper does; only the part above
//! the chest register is kept. A sine, not noise itself, because it never exceeds its peak:
//! the whisper's peaks stay near the voice's. Breath fades the voice out as it fades the
//! whisper in.

use std::f32::consts::{FRAC_PI_2, PI, SQRT_2, TAU};

use crate::gain::db_to_gain;
use crate::one_pole::OnePole;
use crate::rng::Rng;
use crate::smoothing::Smoother;
use crate::svf::{Svf, SvfCoefficients};

/// At full Gender the formants move this many semitones: a woman's vocal tract is about a
/// sixth shorter than a man's.
const GENDER_FORMANT: f32 = 3.0;
/// A feminine voice has a little less chest, and its folds close more softly, which takes
/// off some of the upper harmonics and adds air; a masculine one the opposite.
const GENDER_LOW_DB: f32 = -1.5;
const GENDER_HIGH_DB: f32 = -3.5;
const GENDER_BREATH: f32 = 0.12;
/// At full Body the formants move this many semitones down, and the lows come up or go.
const BODY_FORMANT: f32 = -1.5;
const BODY_LOW_DB: (f32, f32) = (9.0, 7.0);
const BODY_HIGH_DB: f32 = -1.0;
const COLOUR_HIGH_DB: f32 = 9.0;
/// Where each shelf is half way (in dB) to its full gain.
const LOW_SHELF_HZ: f32 = 250.0;
const HIGH_SHELF_HZ: f32 = 2_000.0;
/// The sine that turns voice into breath strays this far from zero on average, and its
/// frequency wanders as fast: enough to fill the gaps between a low voice's harmonics.
const BREATH_SPREAD_HZ: f32 = 350.0;
const BREATH_NOISE_HZ: f32 = 350.0;
const BREATH_FROM_HZ: f32 = 800.0;
/// Makes up for some of what is lost below the chest register.
const BREATH_GAIN: f32 = 1.0;

/// What the sliders ask of the voice.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Character {
    /// Formant shift in semitones.
    pub formant: f32,
    pub low_db: f32,
    pub high_db: f32,
    /// 0..1, from voice to whisper.
    pub breath: f32,
}

impl Character {
    /// `gender` runs from -1 (masculine) to 1 (feminine), `body` from -1 (thin) to 1 (deep),
    /// `colour` from -1 (dark) to 1 (bright); `formant` is in semitones and `breath` 0..1.
    pub fn new(gender: f32, body: f32, colour: f32, formant: f32, breath: f32) -> Self {
        let body_low = if body < 0.0 {
            BODY_LOW_DB.0
        } else {
            BODY_LOW_DB.1
        };
        Self {
            formant: formant + GENDER_FORMANT * gender + BODY_FORMANT * body,
            low_db: GENDER_LOW_DB * gender + body_low * body,
            high_db: GENDER_HIGH_DB * gender + BODY_HIGH_DB * body + COLOUR_HIGH_DB * colour,
            breath: (breath + GENDER_BREATH * gender.max(0.0)).clamp(0.0, 1.0),
        }
    }
}

pub struct Tone {
    sample_rate: f32,
    lows: [OnePole; 2],
    highs: [OnePole; 2],
    /// Each shelf's gain less one: what is added of the lows and of the highs.
    more_low: Smoother,
    more_high: Smoother,
    breath: Smoother,
    noise: Rng,
    noise_band: OnePole,
    /// Brings the slow noise to a loudness of 1.
    noise_gain: f32,
    /// The wandering sine's phase, and its turn per sample at a frequency of
    /// [`BREATH_SPREAD_HZ`].
    breath_phase: f32,
    breath_turn: f32,
    above_chest: [Svf; 2],
    above_chest_coefficients: SvfCoefficients,
}

impl Tone {
    pub fn new(sample_rate: f32) -> Self {
        let g = (PI * BREATH_NOISE_HZ / sample_rate).tan();
        // White noise spread evenly over -1..1 has a power of 1/3, and the one-pole keeps
        // g / (1 + g) of it.
        let kept = g / (1.0 + g) / 3.0;
        Self {
            sample_rate,
            lows: [OnePole::new(LOW_SHELF_HZ, sample_rate); 2],
            highs: [OnePole::new(HIGH_SHELF_HZ, sample_rate); 2],
            more_low: Smoother::new(0.0, sample_rate),
            more_high: Smoother::new(0.0, sample_rate),
            breath: Smoother::new(0.0, sample_rate),
            noise: Rng::new(0x7075_6666),
            noise_band: OnePole::new(BREATH_NOISE_HZ, sample_rate),
            noise_gain: kept.sqrt().recip(),
            breath_phase: 0.0,
            breath_turn: TAU * BREATH_SPREAD_HZ / sample_rate,
            above_chest: Default::default(),
            above_chest_coefficients: SvfCoefficients::butterworth(BREATH_FROM_HZ, sample_rate),
        }
    }

    pub fn reset(&mut self) {
        for filter in self.lows.iter_mut().chain(&mut self.highs) {
            filter.reset();
        }
        self.noise_band.reset();
        self.breath_phase = 0.0;
        for filter in &mut self.above_chest {
            filter.reset();
        }
    }

    /// A shelf is the signal plus a share of its lows or highs. For a boost and a cut of the
    /// same size to mirror each other, the split moves with the gain: by its square root, away
    /// from the side that is boosted.
    pub fn set(&mut self, character: &Character, snap: bool) {
        let (low, high) = (db_to_gain(character.low_db), db_to_gain(character.high_db));
        for filter in &mut self.lows {
            filter.set_cutoff(LOW_SHELF_HZ / low.sqrt(), self.sample_rate);
        }
        for filter in &mut self.highs {
            filter.set_cutoff(HIGH_SHELF_HZ * high.sqrt(), self.sample_rate);
        }
        self.more_low.set(low - 1.0, snap);
        self.more_high.set(high - 1.0, snap);
        self.breath.set(character.breath, snap);
    }

    /// Colours one frame of the shifted voice.
    #[inline]
    pub fn next(&mut self, frame: [f32; 2]) -> [f32; 2] {
        let more_low = self.more_low.next();
        let more_high = self.more_high.next();
        let breath = self.breath.next();
        let mut shaped = [0.0; 2];
        for (channel, &x) in frame.iter().enumerate() {
            let low = self.lows[channel].lowpass(x);
            let high = self.highs[channel].highpass(x);
            shaped[channel] = x + more_low * low + more_high * high;
        }
        if breath <= 0.0 {
            return shaped;
        }
        let wander = self.noise_gain * self.noise_band.lowpass(self.noise.next_bipolar());
        self.breath_phase += self.breath_turn * wander;
        if self.breath_phase.abs() > PI {
            self.breath_phase -= TAU * (self.breath_phase / TAU).round();
        }
        let noise = SQRT_2 * self.breath_phase.sin();
        let (whisper, voice) = (breath * FRAC_PI_2).sin_cos();
        let mut out = [0.0; 2];
        for (channel, &x) in shaped.iter().enumerate() {
            let hiss = self.above_chest[channel]
                .process(x * noise, &self.above_chest_coefficients)
                .high;
            out[channel] = voice * x + BREATH_GAIN * whisper * hiss;
        }
        out
    }
}

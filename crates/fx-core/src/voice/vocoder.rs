//! A channel vocoder: the sidechain's sound, speaking with the voice's mouth.
//!
//! The voice and the sidechain (the carrier, usually a synth) each go through the same row of
//! band-pass filters. How loud the voice is in each band is followed, and the carrier's band
//! is brought to that level. The carrier's own level in the band is followed too and divided
//! out, so a dull carrier speaks as clearly as a bright one, and the result is as loud as the
//! voice whatever the carrier's level. The levels are powers, followed alike for both, so
//! each band comes out with the power the voice has in it. A band is brought up from at most
//! [`DEPTH`] below the carrier's loudest band of late: what the carrier does not play stays
//! quiet, and a note that dies away takes the words with it.
//!
//! A level takes a few milliseconds to rise, and a carrier's note may start faster than that.
//! So the carrier's peaks are followed too, and a band's peaks never come out more than
//! [`CREST`] times the voice's level in it.
//!
//! Consonants such as s, t and k are noise, which no carrier's notes can stand in for. Where
//! the voice has no pitch it passes as it is, as long as the carrier plays.

use crate::effect::flush_denormal;
use crate::svf::{Svf, SvfCoefficients};

/// The bands, evenly spaced in pitch from the lowest centre to the highest: three to the
/// octave.
const BANDS: usize = 20;
const LOWEST_HZ: f32 = 90.0;
const HIGHEST_HZ: f32 = 9_000.0;
/// Each of a band's two filters passes this much where the band meets its neighbour (-1.5 dB),
/// so the bands add up to an even whole.
const CROSSING: f32 = 0.84;
/// How fast a band's power is followed, up and down.
const RISE_MS: f32 = 4.0;
const FALL_MS: f32 = 20.0;
/// The highest a band's peaks come out, as a multiple of the voice's level in the band: about
/// what a sawtooth's peaks are to its level in a band of its upper harmonics.
const CREST: f32 = 4.0;
/// How long the carrier's loudest band stays in mind.
const LATELY_MS: f32 = 1_000.0;
/// A carrier band is brought up from at most this far below the loudest of late (-30 dB), and
/// never from below [`QUIET`] (-50 dB): both as amplitudes.
const DEPTH: f32 = 0.03;
const QUIET: f32 = 0.003;
/// How long the change between pitched and unpitched sound takes.
const CHANGE_MS: f32 = 6.0;
/// After the voice stops, the bands' levels fall 60 dB in this many of their fall times.
const FALLS_TO_SILENCE: f32 = 7.0;

/// One band: two filters in a row for the voice and for each channel of the carrier, and the
/// level each has in the band.
#[derive(Clone, Copy, Debug, Default)]
struct Band {
    voice: [Svf; 2],
    carrier: [[Svf; 2]; 2],
    /// The power of each in the band, and the carrier's squared peak falling away.
    voice_power: f32,
    carrier_power: f32,
    carrier_peak: f32,
}

pub struct Vocoder {
    coefficients: [SvfCoefficients; BANDS],
    bands: [Band; BANDS],
    /// The share of the way a power moves in one frame, up and down.
    rise: f32,
    fall: f32,
    /// The power of the carrier's loudest band, falling away slowly, and how much of it is
    /// left a frame later.
    lately: f32,
    lately_kept: f32,
    /// 0 while the voice has a pitch, 1 while it has none.
    unpitched: f32,
    change: f32,
    tail: usize,
}

impl Vocoder {
    pub fn new(sample_rate: f32) -> Self {
        let step = (HIGHEST_HZ / LOWEST_HZ).powf(1.0 / (BANDS - 1) as f32);
        // A band-pass passes 1 / sqrt(1 + Q² (f/f0 - f0/f)²) of a tone at f.
        let half_step = step.sqrt() - 1.0 / step.sqrt();
        let q = (1.0 / (CROSSING * CROSSING) - 1.0).sqrt() / half_step;
        let share = |ms: f32| 1.0 - (-1000.0 / (ms * sample_rate)).exp();
        Self {
            coefficients: std::array::from_fn(|band| {
                SvfCoefficients::new(LOWEST_HZ * step.powi(band as i32), q, sample_rate)
            }),
            bands: [Band::default(); BANDS],
            rise: share(RISE_MS),
            fall: share(FALL_MS),
            lately: 0.0,
            lately_kept: 1.0 - share(LATELY_MS),
            unpitched: 0.0,
            change: share(CHANGE_MS),
            tail: (FALLS_TO_SILENCE * FALL_MS / 1000.0 * sample_rate) as usize,
        }
    }

    pub fn reset(&mut self) {
        self.bands = [Band::default(); BANDS];
        self.lately = 0.0;
        self.unpitched = 0.0;
    }

    /// How long the output can sound after the voice stops, in frames.
    pub fn tail(&self) -> usize {
        self.tail
    }

    /// One frame of the carrier speaking as the voice does. `pitched` is whether the voice
    /// has a pitch now.
    #[inline]
    pub fn next(&mut self, voice: [f32; 2], carrier: [f32; 2], pitched: bool) -> [f32; 2] {
        let said = 0.5 * (voice[0] + voice[1]);
        let floor = (DEPTH * DEPTH * self.lately).max(QUIET * QUIET);
        let (rise, fall) = (self.rise, self.fall);
        let follow = |power: f32, now: f32| {
            let pace = if now > power { rise } else { fall };
            flush_denormal(power + (now - power) * pace)
        };
        let mut loudest = 0.0f32;
        let mut spoken = [0.0; 2];
        let mut sign = 1.0;
        for (band, coefficients) in self.bands.iter_mut().zip(&self.coefficients) {
            let heard = band_pass(&mut band.voice, said, coefficients);
            let played = [
                band_pass(&mut band.carrier[0], carrier[0], coefficients),
                band_pass(&mut band.carrier[1], carrier[1], coefficients),
            ];
            let (left, right) = (played[0] * played[0], played[1] * played[1]);
            band.voice_power = follow(band.voice_power, heard * heard);
            band.carrier_power = follow(band.carrier_power, 0.5 * (left + right));
            band.carrier_peak = left.max(right).max(band.carrier_peak * (1.0 - fall));
            loudest = loudest.max(band.carrier_power);
            let carrier_power = band
                .carrier_power
                .max(band.carrier_peak / (CREST * CREST))
                .max(floor);
            // Neighbouring bands turn a tone between them opposite ways, by more than a quarter
            // turn each: added with opposite signs they add up, not cancel.
            let gain = sign * (band.voice_power / carrier_power).sqrt();
            spoken[0] += gain * played[0];
            spoken[1] += gain * played[1];
            sign = -sign;
        }
        self.lately = loudest.max(self.lately * self.lately_kept);

        let unpitched = if pitched { 0.0 } else { 1.0 };
        self.unpitched += (unpitched - self.unpitched) * self.change;
        let carrier_plays = (loudest / floor).sqrt().min(1.0);
        let through = self.unpitched * carrier_plays;
        [
            (1.0 - self.unpitched) * spoken[0] + through * voice[0],
            (1.0 - self.unpitched) * spoken[1] + through * voice[1],
        ]
    }
}

/// `x` through a band's two filters, each with a gain of one at the band's centre.
#[inline]
fn band_pass(filters: &mut [Svf; 2], x: f32, coefficients: &SvfCoefficients) -> f32 {
    let once = coefficients.k * filters[0].process(x, coefficients).band;
    coefficients.k * filters[1].process(once, coefficients).band
}

//! Soft noise: pink (−3 dB per octave), so it hisses less than white noise and sits under the
//! tone. White noise through three one-pole low-passes at 16 Hz, 264 Hz and 3.9 kHz, summed with
//! a little of the white itself: Paul Kellet's economy pink filter, with its poles worked out
//! for the actual sample rate (the published coefficients are for 44.1 kHz). Within about
//! ±0.5 dB of a true pink slope from 30 Hz to 15 kHz at 44.1 and 48 kHz, ±1.2 dB at 96 kHz.

use std::f32::consts::TAU;

use fx_core::rng::Rng;

/// Pole frequencies and the gains of Kellet's filter at 44.1 kHz.
const POLES_HZ: [f32; 3] = [16.4, 264.0, 3_945.0];
const GAINS_AT_44K: [f32; 3] = [0.099_046, 0.296_516_4, 1.052_691_3];
const WHITE_GAIN: f32 = 0.1848;
const REFERENCE_RATE: f32 = 44_100.0;
/// Brings the sum to an RMS of about 0.35, a little under a full-scale saw's 0.58: noise sounds
/// louder than a tone of the same RMS.
const OUTPUT_GAIN: f32 = 0.2;

#[derive(Clone, Copy, Debug)]
pub(crate) struct SoftNoise {
    rng: Rng,
    states: [f32; 3],
    poles: [f32; 3],
    gains: [f32; 3],
}

impl SoftNoise {
    pub fn new(seed: u32, sample_rate: f32) -> Self {
        let pole = |hz: f32, rate: f32| (-TAU * hz / rate).exp();
        let poles = POLES_HZ.map(|hz| pole(hz, sample_rate));
        // Each one-pole keeps its DC gain, gain / (1 - pole), at every rate.
        let gains = std::array::from_fn(|i| {
            GAINS_AT_44K[i] * (1.0 - poles[i]) / (1.0 - pole(POLES_HZ[i], REFERENCE_RATE))
        });
        Self {
            rng: Rng::new(seed),
            states: [0.0; 3],
            poles,
            gains,
        }
    }

    pub fn reseed(&mut self, seed: u32) {
        self.rng = Rng::new(seed);
        self.states = [0.0; 3];
    }

    pub fn next(&mut self) -> f32 {
        let white = self.rng.next_bipolar();
        let mut sum = WHITE_GAIN * white;
        for ((state, pole), gain) in self.states.iter_mut().zip(self.poles).zip(self.gains) {
            *state = pole * *state + gain * white;
            sum += *state;
        }
        sum * OUTPUT_GAIN
    }
}

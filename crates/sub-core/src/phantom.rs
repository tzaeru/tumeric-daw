//! Phantom: harmonics that keep low notes audible on small speakers.
//!
//! A laptop, phone or handheld plays little below 150–300 Hz, so a bass line's fundamentals
//! simply vanish there. The ear still hears a note's pitch from its harmonics when the
//! fundamental is missing (the missing-fundamental effect, which organ builders use for their
//! "resultant" bass), so Phantom adds harmonics of each low note in the band a small speaker
//! does play.
//!
//! Bass enhancers made as effects have to derive harmonics with a distortion, which also
//! intermodulates everything else. A synth knows each voice's exact pitch and phase, so here the
//! harmonics are clean sines locked to the oscillator. Their level follows the fundamental
//! actually there after the drive and filters, measured by a band-pass tuned to the note: its
//! band and low outputs are in quadrature at the centre, so together they give the amplitude
//! with no ripple from the fundamental itself.
//!
//! How much to add comes from a model of the speaker: a 24 dB Butterworth high-pass at its
//! lowest frequency, the same filter the speaker check plays through. At full amount the
//! harmonics give back, through that speaker, exactly the energy it takes from the fundamental,
//! so every note comes through it as strongly as it would through a full-range one: a little for
//! a note just above the speaker's frequency, half the fundamental's energy at it, nearly all of
//! it an octave below. Nothing is added from twice that frequency up. The harmonics sit from the
//! speaker's frequency to two and a half octaves above it, favouring the lower ones, which carry
//! pitch best.
//!
//! Harmonics that all start in sine phase line up once a cycle into a spike several times their
//! RMS, which eats headroom and buzzes. Each harmonic is started at Schroeder's phase for its
//! share of the energy instead (Schroeder, "Synthesis of low-peak-factor signals and binary
//! sequences with low autocorrelation", IEEE Trans. Information Theory, 1970), which spreads
//! their peaks over the cycle. The spectrum, and so the pitch heard, is the same.

use std::f32::consts::TAU;
use std::f64::consts::TAU as TAU_64;

use fx_core::svf::{Svf, SvfCoefficients};

use crate::limits::PHANTOM_HARMONICS;

/// The measuring band-pass: narrow enough to keep the second harmonic and a sub an octave down
/// 13 dB out, wide enough to follow a note within about 25 ms.
const DETECTOR_Q: f32 = 3.0;
/// The amplitude is smoothed by a one-pole at this fraction of the note frequency.
const SMOOTHING_RATIO: f32 = 0.25;
/// Harmonics stay below this fraction of the sample rate.
const BAND_LIMIT: f32 = 0.45;
/// Samples between weight updates while a note's pitch moves.
const UPDATE_SAMPLES: u32 = 32;

/// `weights[n]` is harmonic n's share (n ≥ 2), scaled so that their energy through the speaker
/// is 1, or all zero if none falls in the band.
pub type Weights = [f32; PHANTOM_HARMONICS + 1];

/// The share of a sine's energy at `hz` the speaker passes: a 24 dB Butterworth high-pass at
/// `speaker_hz`, `r⁸ / (1 + r⁸)` with `r = hz / speaker_hz`.
pub fn speaker_passes(hz: f32, speaker_hz: f32) -> f32 {
    let r8 = (hz / speaker_hz).powi(8);
    r8 / (1.0 + r8)
}

/// Schroeder's phases for harmonics of these weights, in radians: harmonic n starts at
/// `−2π · Σ_{l<n} (n − l) · weights[l]²`.
pub fn phases(weights: &Weights) -> [f32; PHANTOM_HARMONICS + 1] {
    std::array::from_fn(|n| {
        let sum: f64 = (2..n)
            .map(|l| (n - l) as f64 * (weights[l] as f64).powi(2))
            .sum();
        (-TAU_64 * sum).rem_euclid(TAU_64) as f32
    })
}

/// How strongly a note at `note_hz` is lifted, as a share of its fundamental's amplitude: the
/// square root of the energy share the speaker takes, `1 / √(1 + r⁸)`, faded out between 1.5 and
/// 2 times `speaker_hz`. About 1 from an octave below the speaker down, 0.71 at it.
pub fn note_weight(note_hz: f32, speaker_hz: f32) -> f32 {
    let relative = note_hz / speaker_hz;
    let lost = 1.0 - speaker_passes(note_hz, speaker_hz);
    lost.sqrt() * (1.0 - smooth((relative - 1.5) / 0.5))
}

/// The harmonics Phantom adds to a note at `note_hz`.
pub fn weights(note_hz: f32, speaker_hz: f32, sample_rate: f32) -> Weights {
    let mut weights = [0.0; PHANTOM_HARMONICS + 1];
    for (n, weight) in weights.iter_mut().enumerate().skip(2) {
        let hz = n as f32 * note_hz;
        if hz >= BAND_LIMIT * sample_rate {
            break;
        }
        *weight = band(hz / speaker_hz) / (n as f32).sqrt();
    }
    let through_speaker: f32 = weights
        .iter()
        .enumerate()
        .map(|(n, w)| w * w * speaker_passes(n as f32 * note_hz, speaker_hz))
        .sum();
    if through_speaker > 0.0 {
        let scale = through_speaker.sqrt().recip();
        weights.iter_mut().for_each(|w| *w *= scale);
    }
    weights
}

/// Where the harmonics go, by frequency relative to the speaker's lowest: rising over the half
/// octave above it, flat for an octave, then falling to nothing an octave further up.
fn band(relative: f32) -> f32 {
    let octaves = relative.max(1e-6).log2();
    smooth(octaves / 0.5) * (1.0 - smooth(octaves - 1.5))
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// One voice's Phantom: the detector, the smoothed level and the weights for the note.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PhantomVoice {
    detector: Svf,
    coefficients: SvfCoefficients,
    smoothing: f32,
    level: f32,
    /// Each harmonic's weight times the cosine and the sine of its phase, the factors of
    /// `sin(nθ)` and `cos(nθ)` in `weight · sin(nθ + phase)`.
    sine_parts: Weights,
    cosine_parts: Weights,
    note_weight: f32,
    /// The note and speaker frequencies the coefficients and weights are for.
    tuned_to: (f32, f32),
    until_update: u32,
}

impl PhantomVoice {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            detector: Svf::default(),
            coefficients: SvfCoefficients::new(100.0, DETECTOR_Q, sample_rate),
            smoothing: 0.0,
            level: 0.0,
            sine_parts: [0.0; PHANTOM_HARMONICS + 1],
            cosine_parts: [0.0; PHANTOM_HARMONICS + 1],
            note_weight: 0.0,
            tuned_to: (0.0, 0.0),
            until_update: 0,
        }
    }

    pub fn reset(&mut self) {
        self.detector.reset();
        self.level = 0.0;
        self.tuned_to = (0.0, 0.0);
        self.until_update = 0;
    }

    /// The harmonics to add for `input`, the voice's filtered signal, at `note_hz` with the
    /// oscillator at `phase` (cycles).
    pub fn process(
        &mut self,
        input: f32,
        note_hz: f32,
        phase: f64,
        speaker_hz: f32,
        sample_rate: f32,
    ) -> f32 {
        self.retune(note_hz, speaker_hz, sample_rate);
        if self.note_weight == 0.0 {
            self.level = 0.0;
            return 0.0;
        }
        let out = self.detector.process(input, &self.coefficients);
        let amplitude = self.coefficients.k * out.band.hypot(out.low);
        self.level += self.smoothing * (amplitude - self.level);

        let (sin, cos) = (TAU * phase as f32).sin_cos();
        // sin(nθ) and cos(nθ) by the Chebyshev recurrence: x((n+1)θ) = 2 cos θ · x(nθ) − x((n−1)θ).
        let (mut sin_before, mut sin_now) = (0.0, sin);
        let (mut cos_before, mut cos_now) = (1.0, cos);
        let mut sum = 0.0;
        for (sine_part, cosine_part) in self.sine_parts[2..].iter().zip(&self.cosine_parts[2..]) {
            let sin_next = 2.0 * cos * sin_now - sin_before;
            let cos_next = 2.0 * cos * cos_now - cos_before;
            (sin_before, sin_now) = (sin_now, sin_next);
            (cos_before, cos_now) = (cos_now, cos_next);
            sum += sine_part * sin_next + cosine_part * cos_next;
        }
        self.note_weight * self.level * sum
    }

    fn retune(&mut self, note_hz: f32, speaker_hz: f32, sample_rate: f32) {
        if (note_hz, speaker_hz) == self.tuned_to {
            return;
        }
        if self.until_update > 0 && self.tuned_to.0 > 0.0 {
            self.until_update -= 1;
            return;
        }
        self.until_update = UPDATE_SAMPLES;
        self.tuned_to = (note_hz, speaker_hz);
        self.coefficients = SvfCoefficients::new(note_hz, DETECTOR_Q, sample_rate);
        self.smoothing = 1.0 - (-TAU * SMOOTHING_RATIO * note_hz / sample_rate).exp();
        let weights = weights(note_hz, speaker_hz, sample_rate);
        let phases = phases(&weights);
        for n in 0..weights.len() {
            let (sin, cos) = phases[n].sin_cos();
            self.sine_parts[n] = weights[n] * cos;
            self.cosine_parts[n] = weights[n] * sin;
        }
        self.note_weight = note_weight(note_hz, speaker_hz);
    }
}

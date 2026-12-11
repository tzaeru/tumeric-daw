//! The oscillator: sine (with its harmonics), triangle, saw and square read one phase and are
//! mixed by level, then the sub and the noise are added. fm-core's band-limited waves have their
//! fundamentals in phase with the sine, so any mix is one stable waveform whose fundamentals add.
//!
//! With Detune above zero the waves play as two copies, half the detune flat and half sharp,
//! spread apart in stereo; the sub and the noise stay single and centred. The second copy starts
//! from the first one's phase the moment it is needed, so it fades in without a click and every
//! note starts with both copies in step: a full fundamental at each attack. The copies stay two
//! until the note restarts, even if the detune returns to zero.

use fm_core::Waveform;
use fm_core::parts::periodic;

use crate::harmonic_sine;
use crate::limits;
use crate::noise::SoftNoise;
use crate::patch::SourcePatch;

/// Bounds for the phase step the band-limiting is told about.
const MIN_STEP: f64 = 1e-9;
const MAX_STEP: f64 = 0.5;
/// fm-core's pulse narrows from 50 % to this as its shape goes from 0 to 1.
const PULSE_NARROWEST: f32 = 0.01;

/// The source's settings for one sample, after the LFOs.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SourceSettings {
    pub sine: f32,
    pub triangle: f32,
    pub saw: f32,
    pub square: f32,
    pub noise: f32,
    pub sub: f32,
    pub harmonic_ratio: f32,
    /// fm-core's pulse shape for the pulse width.
    pub pulse_shape: f32,
    pub sub_factor: f64,
    pub detune_cents: f32,
}

impl SourceSettings {
    /// The settings a patch makes, with nothing modulated.
    pub fn of(source: &SourcePatch) -> Self {
        Self {
            sine: source.sine,
            triangle: source.triangle,
            saw: source.saw,
            square: source.square,
            noise: source.noise,
            sub: source.sub,
            harmonic_ratio: harmonic_sine::ratio(source.harmonics),
            pulse_shape: pulse_shape(source.pulse_width),
            sub_factor: source.sub_octave.factor(),
            detune_cents: source.detune_cents,
        }
    }
}

/// fm-core's pulse shape for a pulse width of 0.5 down to `limits::MIN_PULSE_WIDTH`.
pub(crate) fn pulse_shape(width: f32) -> f32 {
    let width = width.clamp(limits::MIN_PULSE_WIDTH, 0.5);
    (2.0 * width).ln() / (2.0 * PULSE_NARROWEST).ln()
}

/// One sample of the source.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SourceOutput {
    /// Left and right; equal while one copy plays.
    pub channels: [f32; 2],
    /// Whether two copies play, so the channels differ.
    pub stereo: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Source {
    /// The copies' phases in cycles: the first is the only one until Detune asks for two.
    copies: [f64; 2],
    stereo: bool,
    /// The note's own phase, undetuned: the sub follows it, and Phantom's harmonics lock to it.
    centre: f64,
    sub: f64,
    noise: SoftNoise,
}

impl Source {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            copies: [0.0; 2],
            stereo: false,
            centre: 0.0,
            sub: 0.0,
            noise: SoftNoise::new(1, sample_rate),
        }
    }

    /// Every phase back to 0, one copy.
    pub fn start(&mut self, seed: u32) {
        self.copies = [0.0; 2];
        self.stereo = false;
        self.centre = 0.0;
        self.sub = 0.0;
        self.noise.reseed(seed);
    }

    /// The undetuned phase in cycles, 0..1.
    pub fn centre_phase(&self) -> f64 {
        self.centre
    }

    /// `increment` is the note's frequency in cycles per sample.
    pub fn next(&mut self, settings: &SourceSettings, increment: f64) -> SourceOutput {
        let detune = settings.detune_cents;
        if detune > 0.0 && !self.stereo {
            self.stereo = true;
            self.copies[1] = self.copies[0];
        }
        let half_detune = (detune as f64 / 2.0 / 1200.0).exp2();
        let increments = [increment / half_detune, increment * half_detune];

        let mut channels = [0.0; 2];
        let mut mono = 0.0;
        if settings.sub > 0.0 {
            mono += settings.sub * (std::f32::consts::TAU * self.sub as f32).sin();
        }
        if settings.noise > 0.0 {
            mono += settings.noise * self.noise.next();
        }
        if self.stereo {
            let first = waves(settings, self.copies[0], increments[0]);
            let second = waves(settings, self.copies[1], increments[1]);
            let spread =
                limits::DETUNE_SPREAD * (detune / limits::DETUNE_FULL_SPREAD_CENTS).min(1.0);
            // In step the copies sum to one; drifting apart they lose 3 dB on average, which
            // the gain makes up as the detune grows.
            let gain =
                0.5 * (1.0 + (std::f32::consts::SQRT_2 - 1.0) * spread / limits::DETUNE_SPREAD);
            channels[0] = gain * (first * (1.0 + spread) + second * (1.0 - spread)) + mono;
            channels[1] = gain * (first * (1.0 - spread) + second * (1.0 + spread)) + mono;
        } else {
            let single = waves(settings, self.copies[0], increments[0]) + mono;
            channels = [single; 2];
        }

        for (phase, increment) in self.copies.iter_mut().zip(increments) {
            *phase = wrap(*phase + increment);
        }
        self.centre = wrap(self.centre + increment);
        self.sub = wrap(self.sub + increment * settings.sub_factor);
        SourceOutput {
            channels,
            stereo: self.stereo,
        }
    }
}

/// The periodic waves at `phase`, mixed.
fn waves(settings: &SourceSettings, phase: f64, increment: f64) -> f32 {
    let dt = increment.clamp(MIN_STEP, MAX_STEP) as f32;
    let mut sum = 0.0;
    if settings.sine > 0.0 {
        sum += settings.sine * harmonic_sine::sample(phase, increment, settings.harmonic_ratio);
    }
    for (level, waveform, shape) in [
        (settings.triangle, Waveform::Triangle, 0.0),
        (settings.saw, Waveform::Saw, 0.0),
        (settings.square, Waveform::Square, settings.pulse_shape),
    ] {
        if level > 0.0 {
            sum += level * periodic(waveform, phase, dt, shape).unwrap_or(0.0);
        }
    }
    sum
}

fn wrap(phase: f64) -> f64 {
    phase - phase.floor()
}

/// `cycles` cycles of the note's waveform (sub included, noise left out) in `points` samples,
/// for drawing. The sub needs two cycles to show at one octave down, four at two.
pub fn waveform(source: &SourcePatch, cycles: usize, points: usize) -> Vec<f32> {
    let mut settings = SourceSettings::of(source);
    settings.noise = 0.0;
    settings.detune_cents = 0.0;
    let mut oscillator = Source::new(48_000.0);
    let increment = cycles as f64 / points.max(1) as f64;
    (0..points)
        .map(|_| oscillator.next(&settings, increment).channels[0])
        .collect()
}

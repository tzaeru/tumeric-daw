//! The SID filter: a 12 dB/octave state-variable filter whose low-, band- and high-pass outputs
//! are summed by switch (low + high is a notch), with the cutoff set by an 11-bit register.
//!
//! The two chip models differ:
//! - 8580: the register maps linearly to about 30 Hz – 12 kHz, the resonance is stronger and
//!   the filter is clean.
//! - 6581: an S-shaped curve that stays dark over most of the register (it never closes below
//!   about 220 Hz), milder resonance, and saturation at the filter's input and output. The
//!   saturation is asymmetric, so it adds even harmonics as well as odd. It has no memory:
//!   bending the integrators' state instead would act once per sample and pile up.
//!
//! The filter is fx-core's topology-preserving (trapezoidal) state-variable filter, stable while
//! the cutoff moves, run at the filter rate (see `decimator`).

use fx_core::svf::{Svf, SvfCoefficients};

use crate::decimator::Cascade;
use crate::synth::MAX_OVERSAMPLING;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Model {
    #[default]
    Mos6581,
    Mos8580,
}

/// Register value to hertz, interpolated through these points.
const CURVE_6581: [(f32, f32); 13] = [
    (0.0, 220.0),
    (128.0, 230.0),
    (256.0, 250.0),
    (384.0, 300.0),
    (512.0, 420.0),
    (640.0, 780.0),
    (768.0, 1600.0),
    (896.0, 3000.0),
    (1024.0, 4500.0),
    (1280.0, 7000.0),
    (1536.0, 9000.0),
    (1792.0, 10_500.0),
    (2047.0, 11_500.0),
];
const CURVE_8580: [(f32, f32); 2] = [(0.0, 30.0), (2047.0, 12_000.0)];

/// How hard the 6581 drives its saturators: the curve flattens out at 1.5 / drive, about
/// three oscillators at full level.
const DRIVE_6581: f32 = 3.75;
/// The 6581 saturators' asymmetry: where on the curve silence sits.
const BIAS_6581: f32 = 0.2;

impl Model {
    /// Cutoff in hertz for an 11-bit register value (fractions allowed).
    pub fn cutoff_hz(self, register: f32) -> f32 {
        let register = register.clamp(0.0, 2047.0);
        let curve: &[(f32, f32)] = match self {
            Self::Mos6581 => &CURVE_6581,
            Self::Mos8580 => &CURVE_8580,
        };
        let index = curve
            .windows(2)
            .position(|pair| register <= pair[1].0)
            .unwrap_or(curve.len() - 2);
        let [(x0, y0), (x1, y1)] = [curve[index], curve[index + 1]];
        y0 + (y1 - y0) * (register - x0) / (x1 - x0)
    }

    /// Q for a 4-bit resonance value.
    pub fn q(self, resonance: u8) -> f32 {
        let resonance = resonance.min(15) as f32;
        match self {
            Self::Mos6581 => 0.707 + resonance / 15.0 * 1.1,
            Self::Mos8580 => ((resonance - 4.0) / 8.0).exp2(),
        }
    }
}

/// Which outputs are summed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modes {
    pub low: bool,
    pub band: bool,
    pub high: bool,
}

impl Modes {
    /// The outputs' weights in the mix, 0 or 1 each, so mixing needs no branches.
    pub(crate) fn weights(self) -> [f32; 3] {
        [self.low, self.band, self.high].map(|on| if on { 1.0 } else { 0.0 })
    }
}

/// A host sample's filter output below this counts as silence...
const QUIET_LEVEL: f32 = 1e-7;
/// ...and after this many host samples of it, with no input, the filter has rung out.
const QUIET_SAMPLES: u32 = 64;

/// One voice's filter: its own copy of the decimator's upper stages bringing the oscillators
/// down to the filter rate, then the state-variable filter, its mix and, on the 6581, its
/// saturation.
#[derive(Clone)]
pub(crate) struct VoiceFilter {
    input: Cascade,
    svf: Svf,
    coefficients: SvfCoefficients,
    /// Host samples of silence in and out; at `QUIET_SAMPLES` the filter is reset and quiet.
    quiet_for: u32,
}

impl VoiceFilter {
    pub fn new(input: Cascade) -> Self {
        Self {
            input,
            svf: Svf::default(),
            coefficients: SvfCoefficients::new(1000.0, 0.707, 48_000.0),
            quiet_for: QUIET_SAMPLES,
        }
    }

    pub fn reset(&mut self) {
        self.svf.reset();
        self.input.reset();
        self.quiet_for = QUIET_SAMPLES;
    }

    /// Rung out: its state is all zeros.
    pub fn is_quiet(&self) -> bool {
        self.quiet_for >= QUIET_SAMPLES
    }

    pub fn set(&mut self, cutoff_hz: f32, q: f32, filter_rate: f32) {
        self.coefficients = SvfCoefficients::new(cutoff_hz, q, filter_rate);
    }

    /// Filters one host sample's `input` at the oscillators' rate, adding the result at the
    /// filter rate to `output`. `silent` says the input is all zeros, so the filter is only
    /// ringing out.
    #[inline]
    pub fn process<const DIRTY: bool>(
        &mut self,
        input: &[f32],
        output: &mut [f32],
        weights: [f32; 3],
        silent: bool,
    ) {
        let mut decimated = [0.0; MAX_OVERSAMPLING];
        let decimated = &mut decimated[..output.len()];
        self.input.process(input, decimated);
        let mut loudest = 0.0f32;
        for (x, out) in decimated.iter().zip(output.iter_mut()) {
            let x = if DIRTY { saturate(*x) } else { *x };
            let y = self.svf.process(x, &self.coefficients);
            let mixed = weights[0] * y.low + weights[1] * y.band + weights[2] * y.high;
            let y = if DIRTY { saturate(mixed) } else { mixed };
            loudest = loudest.max(y.abs());
            *out += y;
        }
        if !silent || loudest >= QUIET_LEVEL {
            self.quiet_for = 0;
        } else {
            self.quiet_for += 1;
            if self.quiet_for == QUIET_SAMPLES {
                self.reset();
            }
        }
    }
}

/// A soft, asymmetric clip with unity gain for small signals that passes zero through zero.
/// No divisions: it runs twice per voice at the filter rate.
#[inline]
fn saturate(x: f32) -> f32 {
    let u = (x * DRIVE_6581 + BIAS_6581).clamp(-1.5, 1.5);
    (soft_clip(u) - SATURATOR_OFFSET) * SATURATOR_GAIN
}

/// A cubic soft clip: unity slope at 0, flat at ±1 from ±1.5 on.
const fn soft_clip(u: f32) -> f32 {
    u - 4.0 / 27.0 * u * u * u
}

const SATURATOR_OFFSET: f32 = soft_clip(BIAS_6581);
/// Undoes the drive and the curve's slope at the bias, for unity gain around silence.
const SATURATOR_GAIN: f32 = 1.0 / (DRIVE_6581 * (1.0 - 4.0 / 9.0 * BIAS_6581 * BIAS_6581));

/// The linear response in dB at `hz` for a cutoff of `cutoff_hz`, from the analogue prototype:
/// low `1/D`, band `s/D`, high `s²/D` with `D = s² + s/Q + 1` and `s = j·hz/cutoff`.
pub fn response_db(modes: Modes, cutoff_hz: f32, q: f32, hz: f32) -> f32 {
    let w = hz as f64 / cutoff_hz as f64;
    let (dr, di) = (1.0 - w * w, w / q as f64);
    let mut re = 0.0;
    let mut im = 0.0;
    if modes.low {
        re += 1.0;
    }
    if modes.band {
        im += w;
    }
    if modes.high {
        re -= w * w;
    }
    let numerator = (re * re + im * im).sqrt();
    let denominator = (dr * dr + di * di).sqrt();
    (20.0 * (numerator / denominator).max(1e-9).log10()) as f32
}

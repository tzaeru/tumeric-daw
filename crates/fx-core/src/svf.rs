//! State-variable filters in topology-preserving (trapezoidal) form, after Simper and
//! Zavalishin: stable while the cutoff moves every sample.
//!
//! [`Svf`] is the raw 12 dB/oct core with low, band and high outputs, for building any response.
//! [`MultiFilter`] puts one or two of them in series for low-pass, high-pass, band-pass or notch
//! at 12 or 24 dB/oct with a resonance control.

use std::f32::consts::{FRAC_1_SQRT_2, PI};

/// Lowest and highest usable cutoff, as a fraction of the sample rate for the top.
pub const MIN_CUTOFF_HZ: f32 = 5.0;
pub const MAX_CUTOFF_RATIO: f32 = 0.48;

/// Q at full resonance: a tall, ringing peak just short of self-oscillation.
pub const MAX_Q: f32 = 24.0;

/// The coefficients for one cutoff and Q. Cheap enough to compute every sample.
#[derive(Clone, Copy, Debug)]
pub struct SvfCoefficients {
    /// Damping, 1 / Q.
    pub k: f32,
    a1: f32,
    a2: f32,
    a3: f32,
}

impl SvfCoefficients {
    pub fn new(cutoff_hz: f32, q: f32, sample_rate: f32) -> Self {
        let hz = cutoff_hz.clamp(MIN_CUTOFF_HZ, MAX_CUTOFF_RATIO * sample_rate);
        let g = (PI * hz / sample_rate).tan();
        let k = 1.0 / q.max(0.05);
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        Self {
            k,
            a1,
            a2,
            a3: g * a2,
        }
    }

    /// Q = 1/√2: flat low and high outputs, -3 dB at the cutoff.
    pub fn butterworth(cutoff_hz: f32, sample_rate: f32) -> Self {
        Self::new(cutoff_hz, FRAC_1_SQRT_2, sample_rate)
    }

    /// The prewarped cutoff, `tan(π · cutoff / sample rate)`.
    fn g(&self) -> f32 {
        self.a2 / self.a1
    }
}

/// The three outputs of one step. Notch is `low + high`; `k * band` is a band-pass with unity
/// gain at the centre.
#[derive(Clone, Copy, Debug)]
pub struct SvfOutput {
    pub low: f32,
    pub band: f32,
    pub high: f32,
}

/// One 12 dB/oct state-variable filter (two integrators).
#[derive(Clone, Copy, Debug, Default)]
pub struct Svf {
    ic1: f32,
    ic2: f32,
}

impl Svf {
    #[inline]
    pub fn process(&mut self, x: f32, c: &SvfCoefficients) -> SvfOutput {
        let v3 = x - self.ic2;
        let v1 = c.a1 * self.ic1 + c.a2 * v3;
        let v2 = self.ic2 + c.a2 * self.ic1 + c.a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        SvfOutput {
            low: v2,
            band: v1,
            high: x - c.k * v1 - v2,
        }
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// `N` [`Svf`]s with one corner, side by side so that they run at once.
#[derive(Clone, Copy, Debug)]
pub struct SvfBank<const N: usize> {
    ic1: [f32; N],
    ic2: [f32; N],
}

impl<const N: usize> Default for SvfBank<N> {
    fn default() -> Self {
        Self {
            ic1: [0.0; N],
            ic2: [0.0; N],
        }
    }
}

impl<const N: usize> SvfBank<N> {
    /// The low-pass outputs: [`SvfOutput::low`] of each filter.
    #[inline]
    pub fn lowpass(&mut self, x: &[f32; N], c: &SvfCoefficients) -> [f32; N] {
        let mut low = [0.0; N];
        for i in 0..N {
            let (ic1, ic2) = (self.ic1[i], self.ic2[i]);
            let v3 = x[i] - ic2;
            let v1 = c.a1 * ic1 + c.a2 * v3;
            let v2 = ic2 + c.a2 * ic1 + c.a3 * v3;
            self.ic1[i] = 2.0 * v1 - ic1;
            self.ic2[i] = 2.0 * v2 - ic2;
            low[i] = v2;
        }
        low
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterMode {
    LowPass,
    HighPass,
    BandPass,
    Notch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slope {
    Db12,
    Db24,
}

/// Q for `resonance` 0..1: from `base` (a flat response) up to [`MAX_Q`], evenly in octaves.
pub fn resonance_to_q(resonance: f32, base: f32) -> f32 {
    base * (MAX_Q / base).powf(resonance.clamp(0.0, 1.0))
}

/// Butterworth Qs of the two sections of a 4th-order (24 dB/oct) low- or high-pass.
const BUTTERWORTH_4: [f32; 2] = [0.541_196_1, 1.306_563];

/// Coefficients for both stages of a [`MultiFilter`]: compute once, use for every channel that
/// shares the cutoff.
#[derive(Clone, Copy, Debug)]
pub struct MultiCoefficients {
    mode: FilterMode,
    slope: Slope,
    stages: [SvfCoefficients; 2],
}

impl MultiCoefficients {
    /// At resonance 0 low- and high-pass are Butterworth (-3 dB at the cutoff, no peak); band-pass
    /// and notch are an octave and a half wide. Resonance sharpens all of them; at 24 dB/oct it
    /// acts on the second stage: as flat as the 12 dB slope at resonance 0, and a peak 5 dB lower
    /// at resonance 1.
    pub fn new(
        mode: FilterMode,
        slope: Slope,
        cutoff_hz: f32,
        resonance: f32,
        sample_rate: f32,
    ) -> Self {
        let qs = match (slope, mode) {
            (Slope::Db12, _) => [resonance_to_q(resonance, FRAC_1_SQRT_2); 2],
            (Slope::Db24, FilterMode::LowPass | FilterMode::HighPass) => [
                BUTTERWORTH_4[0],
                resonance_to_q(resonance, BUTTERWORTH_4[1]),
            ],
            (Slope::Db24, FilterMode::BandPass | FilterMode::Notch) => {
                [resonance_to_q(resonance, FRAC_1_SQRT_2); 2]
            }
        };
        Self {
            mode,
            slope,
            stages: qs.map(|q| SvfCoefficients::new(cutoff_hz, q, sample_rate)),
        }
    }

    /// The filter's gain in dB at `hz`, for drawing its curve. The trapezoidal SVF is the
    /// analog prototype through the bilinear transform with the cutoff prewarped, so its
    /// response is the prototype's at the prewarped frequency.
    pub fn response_db(&self, hz: f32, sample_rate: f32) -> f32 {
        let stages = match self.slope {
            Slope::Db12 => &self.stages[..1],
            Slope::Db24 => &self.stages[..],
        };
        let warped = (PI * hz.clamp(0.0, 0.499 * sample_rate) / sample_rate).tan();
        let gain: f32 = stages
            .iter()
            .map(|stage| {
                let x = warped / stage.g();
                let (real, imaginary) = (1.0 - x * x, stage.k * x);
                let numerator = match self.mode {
                    FilterMode::LowPass => 1.0,
                    FilterMode::HighPass => x * x,
                    FilterMode::BandPass => stage.k * x,
                    FilterMode::Notch => (1.0 - x * x).abs(),
                };
                numerator / real.hypot(imaginary)
            })
            .product();
        20.0 * gain.max(1e-9).log10()
    }
}

/// One channel of the multi-mode filter.
#[derive(Clone, Copy, Debug, Default)]
pub struct MultiFilter {
    stages: [Svf; 2],
}

impl MultiFilter {
    #[inline]
    pub fn process(&mut self, x: f32, c: &MultiCoefficients) -> f32 {
        let first = Self::stage(&mut self.stages[0], x, &c.stages[0], c.mode);
        match c.slope {
            Slope::Db12 => first,
            Slope::Db24 => Self::stage(&mut self.stages[1], first, &c.stages[1], c.mode),
        }
    }

    /// Silences the second stage, which keeps stale state while the slope is 12 dB/oct. Call it
    /// when switching to 24 dB/oct.
    pub fn reset_second_stage(&mut self) {
        self.stages[1].reset();
    }

    #[inline]
    fn stage(svf: &mut Svf, x: f32, c: &SvfCoefficients, mode: FilterMode) -> f32 {
        let out = svf.process(x, c);
        match mode {
            FilterMode::LowPass => out.low,
            FilterMode::HighPass => out.high,
            FilterMode::BandPass => c.k * out.band,
            FilterMode::Notch => out.low + out.high,
        }
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// [`MultiCoefficients`] kept from one sample to the next and recomputed only when a setting
/// changes, for a filter whose cutoff moves while it plays.
#[derive(Clone, Copy, Debug, Default)]
pub struct CoefficientCache(Option<(f32, f32, MultiCoefficients)>);

impl CoefficientCache {
    /// The coefficients for these settings. Switching to 24 dB/oct silences the second stage of
    /// `filters`, which kept stale state while the slope was 12 dB/oct.
    pub fn coefficients(
        &mut self,
        filters: &mut [MultiFilter],
        mode: FilterMode,
        slope: Slope,
        cutoff_hz: f32,
        resonance: f32,
        sample_rate: f32,
    ) -> MultiCoefficients {
        match self.0 {
            Some((cached_hz, cached_resonance, cached))
                if cached.mode == mode
                    && cached.slope == slope
                    && cached_hz == cutoff_hz
                    && cached_resonance == resonance =>
            {
                cached
            }
            previous => {
                if previous.is_some_and(|(_, _, cached)| cached.slope != slope)
                    && slope == Slope::Db24
                {
                    filters.iter_mut().for_each(MultiFilter::reset_second_stage);
                }
                let coefficients =
                    MultiCoefficients::new(mode, slope, cutoff_hz, resonance, sample_rate);
                self.0 = Some((cutoff_hz, resonance, coefficients));
                coefficients
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    pub fn clear(&mut self) {
        self.0 = None;
    }
}

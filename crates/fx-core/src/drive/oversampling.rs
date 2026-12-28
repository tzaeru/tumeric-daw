//! 2× up- and down-samplers built from polyphase IIR half-band filters: two parallel chains of
//! first-order allpasses whose outputs interleave (up) or average (down). The design is Laurent
//! de Soras' HIIR (an elliptic half-band): steep and cheap, with little delay. Its phase is not
//! linear, but dry and wet both pass through it, so they stay aligned. A [`Pad`] rounds the
//! delay up to [`DELAY`] whole samples, for the effect to report as its latency.

use crate::effect::flush_denormal;

/// Coefficients per filter: enough for the steep 1×↔2× stage.
const MAX_COEFFICIENTS: usize = 8;

/// Two 2× stages, as the Drive and the Tape run their curves.
pub(crate) const OVERSAMPLING: f32 = 4.0;
/// How late the low and mid band leave [`Oversampler::process`] around a curve, whose shaper
/// averages over one step: in samples at the outer rate (3.65 at 1 kHz, 4.1 at 8 kHz).
const FILTERS_DELAY: f32 = 3.64;
/// That delay padded to whole samples by a [`Pad`]: how late the Drive and the Tape's
/// saturation are.
pub(crate) const DELAY: f32 = 4.0;
/// What the pad adds, in samples at four times the rate.
const PAD: f32 = (DELAY - FILTERS_DELAY) * OVERSAMPLING;

/// A fractional delay for the last step at four times the rate, where it costs nothing in the
/// audio band: it pads the oversampling's delay to [`DELAY`] whole samples.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Pad {
    /// The latest samples, newest first.
    history: [f32; 4],
}

impl Pad {
    /// `input` [`PAD`] samples late, Hermite-interpolated as in `DelayLine::read`.
    #[inline]
    pub fn process(&mut self, input: f32) -> f32 {
        let [a, b, c, _] = self.history;
        self.history = [input, a, b, c];
        let whole = PAD as usize;
        let t = PAD - whole as f32;
        let [newer, y0, y1, older] = [0, 1, 2, 3].map(|i| self.history[whole - 1 + i]);
        let c1 = 0.5 * (y1 - newer);
        let c2 = newer - 2.5 * y0 + 2.0 * y1 - 0.5 * older;
        let c3 = 0.5 * (older - newer) + 1.5 * (y0 - y1);
        ((c3 * t + c2) * t + c1) * t + y0
    }
}
/// The 1×↔2× stage: flat to 20 kHz (at 48 kHz) and about 95 dB down from 28 kHz, the band
/// that would fold back below 20 kHz.
const OUTER_COEFFICIENTS: usize = 6;
const OUTER_TRANSITION: f64 = 8.0 / 96.0;
/// The 2×↔4× stage only has to clear what folds below 28 kHz, so its band is far wider.
const INNER_COEFFICIENTS: usize = 3;
const INNER_TRANSITION: f64 = 0.29;

/// The 1×↔2× stage's design.
fn outer() -> HalfBand {
    HalfBand::new(OUTER_COEFFICIENTS, OUTER_TRANSITION)
}

/// The 2×↔4× stage's design.
fn inner() -> HalfBand {
    HalfBand::new(INNER_COEFFICIENTS, INNER_TRANSITION)
}

/// Both 2× stages up, a process at [`OVERSAMPLING`] times the rate, and both down again.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Oversampler {
    up_outer: Upsampler,
    up_inner: Upsampler,
    down_inner: Downsampler,
    down_outer: Downsampler,
}

impl Oversampler {
    /// Designs the filters: too costly for the audio thread.
    pub fn new() -> Self {
        let (outer, inner) = (outer(), inner());
        Self {
            up_outer: Upsampler::new(outer),
            up_inner: Upsampler::new(inner),
            down_inner: Downsampler::new(inner),
            down_outer: Downsampler::new(outer),
        }
    }

    /// One sample through `oversampled`, which runs once per sample at the higher rate.
    #[inline]
    pub fn process(&mut self, input: f32, mut oversampled: impl FnMut(f32) -> f32) -> f32 {
        let mut halves = [0.0; 2];
        for (half, x) in halves.iter_mut().zip(self.up_outer.process(input)) {
            let mut quarters = [0.0; 2];
            for (quarter, y) in quarters.iter_mut().zip(self.up_inner.process(x)) {
                *quarter = oversampled(y);
            }
            *half = self.down_inner.process(quarters);
        }
        self.down_outer.process(halves)
    }
}

/// Both 2× stages down only, for a synth that makes its signal at four times the rate.
#[derive(Clone, Copy, Debug)]
pub struct Decimator {
    inner: Downsampler,
    outer: Downsampler,
}

impl Decimator {
    pub const FACTOR: usize = OVERSAMPLING as usize;

    /// Designs the filters: too costly for the audio thread.
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Self {
            inner: Downsampler::new(inner()),
            outer: Downsampler::new(outer()),
        }
    }

    /// One sample from the [`Self::FACTOR`] it is made of, oldest first.
    #[inline]
    pub fn process(&mut self, [a, b, c, d]: &[f32; Self::FACTOR]) -> f32 {
        let halves = [self.inner.process([*a, *b]), self.inner.process([*c, *d])];
        self.outer.process(halves)
    }
}

/// The allpass coefficients of one half-band design.
#[derive(Clone, Copy, Debug)]
struct HalfBand {
    coefficients: [f32; MAX_COEFFICIENTS],
    len: usize,
}

impl HalfBand {
    /// `count` coefficients (at most [`MAX_COEFFICIENTS`]); `transition` is the width of the
    /// transition band as a fraction of the higher rate, centred on a quarter of it.
    pub fn new(count: usize, transition: f64) -> Self {
        let count = count.clamp(1, MAX_COEFFICIENTS);
        let (k, q) = selectivity(transition);
        let order = (2 * count + 1) as f64;
        let mut coefficients = [0.0; MAX_COEFFICIENTS];
        for (index, coefficient) in coefficients.iter_mut().take(count).enumerate() {
            let c = (index + 1) as f64;
            let numerator = theta_numerator(q, order, c) * q.powf(0.25);
            let denominator = theta_denominator(q, order, c) + 0.5;
            let ww = (numerator / denominator).powi(2);
            let x = ((1.0 - ww * k) * (1.0 - ww / k)).sqrt() / (1.0 + ww);
            *coefficient = ((1.0 - x) / (1.0 + x)) as f32;
        }
        Self {
            coefficients,
            len: count,
        }
    }
}

/// The elliptic selectivity factor `k` and nome `q` of a half-band with this transition band.
fn selectivity(transition: f64) -> (f64, f64) {
    let k = ((1.0 - 2.0 * transition) * std::f64::consts::FRAC_PI_4)
        .tan()
        .powi(2);
    let root = (1.0 - k * k).powf(0.25);
    let e = 0.5 * (1.0 - root) / (1.0 + root);
    let e4 = e.powi(4);
    let q = e * (1.0 + e4 * (2.0 + e4 * (15.0 + 150.0 * e4)));
    (k, q)
}

/// Σ (−1)^i q^(i(i+1)) sin((2i+1) c π / order), i from 0: a Jacobi theta series.
fn theta_numerator(q: f64, order: f64, c: f64) -> f64 {
    alternating_sum(0, |i| {
        q.powf(i * (i + 1.0)) * ((2.0 * i + 1.0) * c * std::f64::consts::PI / order).sin()
    })
}

/// Σ (−1)^i q^(i²) cos(2 i c π / order), i from 1.
fn theta_denominator(q: f64, order: f64, c: f64) -> f64 {
    alternating_sum(1, |i| {
        q.powf(i * i) * (2.0 * i * c * std::f64::consts::PI / order).cos()
    })
}

/// Σ (−1)^i term(i) from `first` until the terms vanish.
fn alternating_sum(first: u32, term: impl Fn(f64) -> f64) -> f64 {
    let mut sum = 0.0;
    let mut sign = if first.is_multiple_of(2) { 1.0 } else { -1.0 };
    for i in first..first + 64 {
        let value = sign * term(i as f64);
        sum += value;
        sign = -sign;
        if value.abs() < 1e-100 {
            break;
        }
    }
    sum
}

/// The two allpass chains: even-numbered coefficients on one, odd-numbered on the other.
#[derive(Clone, Copy, Debug)]
struct Chains {
    filter: HalfBand,
    inputs: [f32; MAX_COEFFICIENTS],
    outputs: [f32; MAX_COEFFICIENTS],
}

impl Chains {
    fn new(filter: HalfBand) -> Self {
        Self {
            filter,
            inputs: [0.0; MAX_COEFFICIENTS],
            outputs: [0.0; MAX_COEFFICIENTS],
        }
    }

    /// One step of both chains: `even` runs through coefficients 0, 2, 4..., `odd` through
    /// 1, 3, 5...
    #[inline]
    fn process(&mut self, even: f32, odd: f32) -> [f32; 2] {
        let mut signals = [even, odd];
        for stage in 0..self.filter.len {
            let signal = &mut signals[stage % 2];
            let y = (*signal - self.outputs[stage]) * self.filter.coefficients[stage]
                + self.inputs[stage];
            self.inputs[stage] = *signal;
            self.outputs[stage] = flush_denormal(y);
            *signal = y;
        }
        signals
    }
}

/// Doubles the rate: each input sample gives two output samples.
#[derive(Clone, Copy, Debug)]
struct Upsampler(Chains);

impl Upsampler {
    pub fn new(filter: HalfBand) -> Self {
        Self(Chains::new(filter))
    }

    #[inline]
    pub fn process(&mut self, input: f32) -> [f32; 2] {
        self.0.process(input, input)
    }
}

/// Halves the rate: each pair of input samples gives one output sample.
#[derive(Clone, Copy, Debug)]
struct Downsampler(Chains);

impl Downsampler {
    pub fn new(filter: HalfBand) -> Self {
        Self(Chains::new(filter))
    }

    #[inline]
    pub fn process(&mut self, pair: [f32; 2]) -> f32 {
        let [a, b] = self.0.process(pair[1], pair[0]);
        0.5 * (a + b)
    }
}

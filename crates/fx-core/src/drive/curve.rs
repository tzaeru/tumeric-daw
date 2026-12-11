//! The drive curves and their antiderivatives.
//!
//! Each curve is applied with first-order antiderivative anti-aliasing (Parker, Zavalishin and
//! Le Bivic, "Reducing the aliasing of nonlinear waveshaping using continuous-time
//! convolution", DAFx 2016): instead of `f(x[n])` the output is the mean of `f` over the
//! straight line from `x[n-1]` to `x[n]`, `(F(x[n]) - F(x[n-1])) / (x[n] - x[n-1])`. That
//! smooths the corners the curve puts into the waveform, which is where aliasing comes from.
//! The sums run in f64: `F` grows like `|x|` and the difference would lose too much in f32.

/// The waveshaper. Every curve has slope 1 at zero and stays within ±1.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Curve {
    /// tanh: smooth, odd harmonics.
    #[default]
    Soft,
    /// Clip at ±1: hard corners, odd harmonics.
    Hard,
    /// tanh with the negative half saturating at half the level: adds even harmonics.
    Tube,
    /// Sine wavefolder: past ±π/2 the wave folds back on itself.
    Fold,
    /// Full-wave rectifier into tanh: the octave up, even harmonics only.
    Rectify,
}

/// Where the tube curve's negative half saturates.
const TUBE_NEGATIVE_LEVEL: f64 = 0.5;

/// Below this input step the antiderivative difference is too ill-conditioned to divide.
const MIN_STEP: f64 = 1e-7;

impl Curve {
    pub fn shape(self, x: f64) -> f64 {
        match self {
            Curve::Soft => x.tanh(),
            Curve::Hard => x.clamp(-1.0, 1.0),
            Curve::Tube => {
                if x >= 0.0 {
                    x.tanh()
                } else {
                    TUBE_NEGATIVE_LEVEL * (x / TUBE_NEGATIVE_LEVEL).tanh()
                }
            }
            Curve::Fold => x.sin(),
            Curve::Rectify => x.abs().tanh(),
        }
    }

    /// An antiderivative of [`Curve::shape`], zero at zero.
    pub fn antiderivative(self, x: f64) -> f64 {
        match self {
            Curve::Soft => ln_cosh(x),
            Curve::Hard => {
                if x.abs() <= 1.0 {
                    0.5 * x * x
                } else {
                    x.abs() - 0.5
                }
            }
            Curve::Tube => {
                if x >= 0.0 {
                    ln_cosh(x)
                } else {
                    TUBE_NEGATIVE_LEVEL * TUBE_NEGATIVE_LEVEL * ln_cosh(x / TUBE_NEGATIVE_LEVEL)
                }
            }
            Curve::Fold => 1.0 - x.cos(),
            Curve::Rectify => x.signum() * ln_cosh(x),
        }
    }
}

/// ln(cosh x) without overflow: |x| + ln(1 + e^(-2|x|)) - ln 2.
fn ln_cosh(x: f64) -> f64 {
    let a = x.abs();
    a + (-2.0 * a).exp().ln_1p() - std::f64::consts::LN_2
}

/// One channel's anti-aliased waveshaper: remembers the previous input and its antiderivative.
#[derive(Clone, Copy, Debug, Default)]
pub struct Shaper {
    curve: Curve,
    previous: f64,
    previous_antiderivative: f64,
}

impl Shaper {
    pub fn process(&mut self, curve: Curve, x: f32) -> f32 {
        let x = x as f64;
        if curve != self.curve {
            self.curve = curve;
            self.previous_antiderivative = curve.antiderivative(self.previous);
        }
        let antiderivative = curve.antiderivative(x);
        let step = x - self.previous;
        let y = if step.abs() > MIN_STEP {
            (antiderivative - self.previous_antiderivative) / step
        } else {
            curve.shape(0.5 * (x + self.previous))
        };
        self.previous = x;
        self.previous_antiderivative = antiderivative;
        y as f32
    }
}

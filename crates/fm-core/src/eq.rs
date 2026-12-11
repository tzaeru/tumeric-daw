//! Three-band EQ: low shelf, peaking mid, high shelf. RBJ cookbook biquads in transposed direct
//! form II, f64 for headroom at low frequencies and high sample rates.

use std::f64::consts::TAU;

use fx_core::smoothing::Smoother;

use crate::limits;
use crate::patch::EqPatch;
use crate::smoothing;

/// While the settings glide, coefficients are recomputed this often (in samples).
const UPDATE_INTERVAL: u32 = 16;
/// States below this are flushed so that silence decays to exact zeros, not denormals.
const FLUSH: f64 = 1e-25;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Coefficients {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

impl Coefficients {
    fn new(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Self {
        Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
        }
    }

    fn peaking(sample_rate: f64, hz: f64, q: f64, gain_db: f64) -> Self {
        let a = 10f64.powf(gain_db / 40.0);
        let (sin, cos) = (TAU * hz / sample_rate).sin_cos();
        let alpha = sin / (2.0 * q);
        Self::new(
            1.0 + alpha * a,
            -2.0 * cos,
            1.0 - alpha * a,
            1.0 + alpha / a,
            -2.0 * cos,
            1.0 - alpha / a,
        )
    }

    /// Shelf slope 1 (the steepest without a bump).
    fn low_shelf(sample_rate: f64, hz: f64, gain_db: f64) -> Self {
        let a = 10f64.powf(gain_db / 40.0);
        let (sin, cos) = (TAU * hz / sample_rate).sin_cos();
        let k = 2.0 * a.sqrt() * sin / std::f64::consts::SQRT_2;
        Self::new(
            a * ((a + 1.0) - (a - 1.0) * cos + k),
            2.0 * a * ((a - 1.0) - (a + 1.0) * cos),
            a * ((a + 1.0) - (a - 1.0) * cos - k),
            (a + 1.0) + (a - 1.0) * cos + k,
            -2.0 * ((a - 1.0) + (a + 1.0) * cos),
            (a + 1.0) + (a - 1.0) * cos - k,
        )
    }

    fn high_shelf(sample_rate: f64, hz: f64, gain_db: f64) -> Self {
        let a = 10f64.powf(gain_db / 40.0);
        let (sin, cos) = (TAU * hz / sample_rate).sin_cos();
        let k = 2.0 * a.sqrt() * sin / std::f64::consts::SQRT_2;
        Self::new(
            a * ((a + 1.0) + (a - 1.0) * cos + k),
            -2.0 * a * ((a - 1.0) + (a + 1.0) * cos),
            a * ((a + 1.0) + (a - 1.0) * cos - k),
            (a + 1.0) - (a - 1.0) * cos + k,
            2.0 * ((a - 1.0) - (a + 1.0) * cos),
            (a + 1.0) - (a - 1.0) * cos - k,
        )
    }
}

#[derive(Clone, Copy, Debug)]
struct Biquad {
    coefficients: Coefficients,
    s1: f64,
    s2: f64,
}

impl Biquad {
    fn new(coefficients: Coefficients) -> Self {
        Self {
            coefficients,
            s1: 0.0,
            s2: 0.0,
        }
    }

    #[inline]
    fn process(&mut self, x: f64) -> f64 {
        let c = &self.coefficients;
        let y = c.b0 * x + self.s1;
        self.s1 = c.b1 * x - c.a1 * y + self.s2;
        self.s2 = c.b2 * x - c.a2 * y;
        // Flushing one state alone could kick the other into a limit cycle.
        if self.s1.abs() < FLUSH && self.s2.abs() < FLUSH {
            self.clear();
        }
        y
    }

    fn clear(&mut self) {
        self.s1 = 0.0;
        self.s2 = 0.0;
    }
}

pub(crate) struct ThreeBandEq {
    sample_rate: f64,
    low: Biquad,
    mid: Biquad,
    high: Biquad,
    low_db: Smoother,
    mid_db: Smoother,
    mid_hz: Smoother,
    high_db: Smoother,
    countdown: u32,
}

impl ThreeBandEq {
    pub fn new(patch: &EqPatch, sample_rate: f32) -> Self {
        let ramp = |value| smoothing::ramp(value, sample_rate);
        let identity = Coefficients::new(1.0, 0.0, 0.0, 1.0, 0.0, 0.0);
        let mut eq = Self {
            sample_rate: sample_rate as f64,
            low: Biquad::new(identity),
            mid: Biquad::new(identity),
            high: Biquad::new(identity),
            low_db: ramp(patch.low_db),
            mid_db: ramp(patch.mid_db),
            mid_hz: ramp(patch.mid_hz),
            high_db: ramp(patch.high_db),
            countdown: 0,
        };
        eq.update_coefficients();
        eq
    }

    pub fn apply(&mut self, patch: &EqPatch, snap: bool) {
        self.low_db.set(patch.low_db, snap);
        self.mid_db.set(patch.mid_db, snap);
        self.mid_hz.set(patch.mid_hz, snap);
        self.high_db.set(patch.high_db, snap);
        if snap {
            self.update_coefficients();
        }
    }

    pub fn clear(&mut self) {
        self.low.clear();
        self.mid.clear();
        self.high.clear();
    }

    pub fn process(&mut self, x: f32) -> f32 {
        if self.is_moving() {
            self.low_db.next();
            self.mid_db.next();
            self.mid_hz.next();
            self.high_db.next();
            self.countdown = self.countdown.saturating_sub(1);
            if self.countdown == 0 || !self.is_moving() {
                self.update_coefficients();
                self.countdown = UPDATE_INTERVAL;
            }
        }
        let y = self
            .high
            .process(self.mid.process(self.low.process(x as f64)));
        y as f32
    }

    fn is_moving(&self) -> bool {
        self.low_db.is_moving()
            || self.mid_db.is_moving()
            || self.mid_hz.is_moving()
            || self.high_db.is_moving()
    }

    fn update_coefficients(&mut self) {
        let settings = EqPatch {
            low_db: self.low_db.value(),
            mid_db: self.mid_db.value(),
            mid_hz: self.mid_hz.value(),
            high_db: self.high_db.value(),
        };
        let [low, mid, high] = band_coefficients(&settings, self.sample_rate);
        self.low.coefficients = low;
        self.mid.coefficients = mid;
        self.high.coefficients = high;
    }
}

fn band_coefficients(eq: &EqPatch, sample_rate: f64) -> [Coefficients; 3] {
    let sr = sample_rate;
    let mid_hz = (eq.mid_hz as f64).min(0.45 * sr);
    let high_hz = (limits::EQ_HIGH_SHELF_HZ as f64).min(0.45 * sr);
    [
        Coefficients::low_shelf(sr, limits::EQ_LOW_SHELF_HZ as f64, eq.low_db as f64),
        Coefficients::peaking(sr, mid_hz, limits::EQ_MID_Q as f64, eq.mid_db as f64),
        Coefficients::high_shelf(sr, high_hz, eq.high_db as f64),
    ]
}

/// The EQ's gain in dB at `hz`, from the same coefficients the filters use.
pub(crate) fn response_db(eq: &EqPatch, hz: f32, sample_rate: f32) -> f32 {
    let w = TAU * hz as f64 / sample_rate as f64;
    let magnitude: f64 = band_coefficients(eq, sample_rate as f64)
        .iter()
        .map(|c| c.magnitude(w))
        .product();
    (20.0 * magnitude.max(1e-12).log10()) as f32
}

impl Coefficients {
    /// |H(e^jw)| at the angular frequency `w` (radians per sample).
    fn magnitude(&self, w: f64) -> f64 {
        let (cos1, sin1) = (w.cos(), w.sin());
        let (cos2, sin2) = ((2.0 * w).cos(), (2.0 * w).sin());
        let numerator =
            (self.b0 + self.b1 * cos1 + self.b2 * cos2).hypot(self.b1 * sin1 + self.b2 * sin2);
        let denominator =
            (1.0 + self.a1 * cos1 + self.a2 * cos2).hypot(self.a1 * sin1 + self.a2 * sin2);
        numerator / denominator
    }
}

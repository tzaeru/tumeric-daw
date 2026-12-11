//! Tumeric EQ: low-cut, low shelf, mid bell, high shelf and high-cut, then an output gain.
//!
//! Every band is an RBJ ("Audio EQ Cookbook") biquad. Knob moves glide: the controls follow
//! their targets with the shared smoothers, coefficients are recomputed every [`TICK`] frames
//! while something moves, and they ramp linearly sample by sample in between, so sweeps do not
//! zipper. The cut filters are off at the ends of their ranges (20 Hz and 20 kHz) and fade in
//! and out there instead of clicking.

use std::f64::consts::{FRAC_1_SQRT_2, PI, SQRT_2};
use std::ops::RangeInclusive;

use crate::cut::Cut;
use crate::effect::{StereoEffect, Transport, clamp, finite};
use crate::gain::db_to_gain;
use crate::smoothing::Smoother;

pub const LOWCUT_HZ: RangeInclusive<f32> = 20.0..=2_000.0;
pub const LOW_HZ: RangeInclusive<f32> = 20.0..=1_000.0;
pub const MID_HZ: RangeInclusive<f32> = 100.0..=10_000.0;
pub const MID_Q: RangeInclusive<f32> = 0.2..=10.0;
pub const HIGH_HZ: RangeInclusive<f32> = 1_000.0..=20_000.0;
pub const HIGHCUT_HZ: RangeInclusive<f32> = 1_000.0..=20_000.0;
/// Gain of each shelf and the bell.
pub const BAND_DB: RangeInclusive<f32> = -24.0..=24.0;
pub const OUT_DB: RangeInclusive<f32> = -24.0..=24.0;

/// Frames between coefficient updates.
pub const TICK: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EqSettings {
    /// 12 dB/octave high-pass; off at the bottom of [`LOWCUT_HZ`].
    pub lowcut_hz: f32,
    pub low_hz: f32,
    pub low_db: f32,
    pub mid_hz: f32,
    pub mid_db: f32,
    pub mid_q: f32,
    pub high_hz: f32,
    pub high_db: f32,
    /// 12 dB/octave low-pass; off at the top of [`HIGHCUT_HZ`].
    pub highcut_hz: f32,
    pub out_db: f32,
}

impl Default for EqSettings {
    fn default() -> Self {
        Self {
            lowcut_hz: 20.0,
            low_hz: 120.0,
            low_db: 0.0,
            mid_hz: 800.0,
            mid_db: 0.0,
            mid_q: 0.7,
            high_hz: 6_000.0,
            high_db: 0.0,
            highcut_hz: 20_000.0,
            out_db: 0.0,
        }
    }
}

/// The band controls, each gliding on its own. Frequencies and Q glide in octaves.
struct Controls {
    lowcut_octaves: Smoother,
    low_octaves: Smoother,
    low_db: Smoother,
    mid_octaves: Smoother,
    mid_db: Smoother,
    mid_q_octaves: Smoother,
    high_octaves: Smoother,
    high_db: Smoother,
    highcut_octaves: Smoother,
    out_db: Smoother,
}

impl Controls {
    fn new(sample_rate: f32) -> Self {
        let defaults = EqSettings::default();
        let smoother = |value| Smoother::new(value, sample_rate);
        Self {
            lowcut_octaves: smoother(defaults.lowcut_hz.log2()),
            low_octaves: smoother(defaults.low_hz.log2()),
            low_db: smoother(defaults.low_db),
            mid_octaves: smoother(defaults.mid_hz.log2()),
            mid_db: smoother(defaults.mid_db),
            mid_q_octaves: smoother(defaults.mid_q.log2()),
            high_octaves: smoother(defaults.high_hz.log2()),
            high_db: smoother(defaults.high_db),
            highcut_octaves: smoother(defaults.highcut_hz.log2()),
            out_db: smoother(defaults.out_db),
        }
    }

    fn all(&mut self) -> [&mut Smoother; 10] {
        [
            &mut self.lowcut_octaves,
            &mut self.low_octaves,
            &mut self.low_db,
            &mut self.mid_octaves,
            &mut self.mid_db,
            &mut self.mid_q_octaves,
            &mut self.high_octaves,
            &mut self.high_db,
            &mut self.highcut_octaves,
            &mut self.out_db,
        ]
    }

    fn set(&mut self, s: &EqSettings, snap: bool) {
        let octaves = |hz: f32, range| clamp(hz, range).log2();
        self.lowcut_octaves
            .set(octaves(s.lowcut_hz, &LOWCUT_HZ), snap);
        self.low_octaves.set(octaves(s.low_hz, &LOW_HZ), snap);
        self.low_db.set(clamp(s.low_db, &BAND_DB), snap);
        self.mid_octaves.set(octaves(s.mid_hz, &MID_HZ), snap);
        self.mid_db.set(clamp(s.mid_db, &BAND_DB), snap);
        self.mid_q_octaves.set(octaves(s.mid_q, &MID_Q), snap);
        self.high_octaves.set(octaves(s.high_hz, &HIGH_HZ), snap);
        self.high_db.set(clamp(s.high_db, &BAND_DB), snap);
        self.highcut_octaves
            .set(octaves(s.highcut_hz, &HIGHCUT_HZ), snap);
        self.out_db.set(clamp(s.out_db, &OUT_DB), snap);
    }

    fn coefficients(&self, sample_rate: f64) -> [Coefficients; 5] {
        let hz = |smoother: &Smoother| smoother.value().exp2();
        [
            Coefficients::high_pass(hz(&self.lowcut_octaves), sample_rate),
            Coefficients::low_shelf(hz(&self.low_octaves), self.low_db.value(), sample_rate),
            Coefficients::bell(
                hz(&self.mid_octaves),
                self.mid_db.value(),
                hz(&self.mid_q_octaves),
                sample_rate,
            ),
            Coefficients::high_shelf(hz(&self.high_octaves), self.high_db.value(), sample_rate),
            Coefficients::low_pass(hz(&self.highcut_octaves), sample_rate),
        ]
    }
}

/// Tumeric EQ for one stereo pair. Never allocates, locks or panics.
pub struct Eq {
    sample_rate: f32,
    controls: Controls,
    primed: bool,
    frames_to_tick: usize,
    /// Whether a control moved since the coefficients were last computed.
    moved: bool,
    /// Low-cut, low shelf, bell, high shelf, high-cut.
    bands: [Band; 5],
    /// The cut filters, off at the ends of their ranges.
    lowcut: Cut,
    highcut: Cut,
}

const LOWCUT: usize = 0;
const HIGHCUT: usize = 4;

impl Eq {
    fn retarget_bands(&mut self, snap: bool) {
        let targets = self.controls.coefficients(self.sample_rate as f64);
        for (band, target) in self.bands.iter_mut().zip(targets) {
            band.coefficients.retarget(target, snap);
        }
    }
}

impl StereoEffect for Eq {
    type Settings = EqSettings;

    fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            controls: Controls::new(sample_rate),
            primed: false,
            frames_to_tick: 0,
            moved: false,
            bands: Default::default(),
            lowcut: Cut::lowcut(LOWCUT_HZ, sample_rate),
            highcut: Cut::highcut(HIGHCUT_HZ, sample_rate),
        }
    }

    fn reset(&mut self) {
        for band in &mut self.bands {
            band.state = Default::default();
        }
        self.primed = false;
    }

    fn set(&mut self, settings: &EqSettings) {
        let snap = !self.primed;
        self.primed = true;
        self.controls.set(settings, snap);
        self.lowcut.set(settings.lowcut_hz, snap);
        self.highcut.set(settings.highcut_hz, snap);
        if snap {
            self.retarget_bands(true);
            self.frames_to_tick = TICK;
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _transport: &Transport) {
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            for smoother in self.controls.all() {
                self.moved |= smoother.is_moving();
                smoother.next();
            }
            if self.frames_to_tick == 0 {
                if self.moved {
                    self.retarget_bands(false);
                    self.moved = false;
                }
                self.frames_to_tick = TICK;
            }
            self.frames_to_tick -= 1;
            for band in &mut self.bands {
                band.coefficients.advance();
            }
            let lowcut = self.lowcut.next() as f64;
            let highcut = self.highcut.next() as f64;
            let gain = db_to_gain(self.controls.out_db.value()) as f64;

            for (channel, sample) in [l, r].into_iter().enumerate() {
                let mut x = finite(*sample) as f64;
                for (index, band) in self.bands.iter_mut().enumerate() {
                    let filtered = band.process(channel, x);
                    x = match index {
                        LOWCUT => x + (filtered - x) * lowcut,
                        HIGHCUT => x + (filtered - x) * highcut,
                        _ => filtered,
                    };
                }
                *sample = (x * gain) as f32;
            }
        }
    }
}

/// One biquad: its coefficient ramp and a direct-form-I state per channel.
#[derive(Default)]
struct Band {
    coefficients: CoefficientRamp,
    state: [BiquadState; 2],
}

impl Band {
    fn process(&mut self, channel: usize, input: f64) -> f64 {
        self.state[channel].process(input, &self.coefficients.current)
    }
}

/// Biquad coefficients normalised so that a0 is 1.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Coefficients {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

impl Default for Coefficients {
    /// A wire.
    fn default() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
        }
    }
}

/// The cookbook's shared terms: cos and sin of the centre frequency, kept safely below Nyquist.
fn angle(hz: f32, sample_rate: f64) -> (f64, f64) {
    let hz = (hz as f64).min(0.45 * sample_rate);
    let w0 = 2.0 * PI * hz / sample_rate;
    (w0.cos(), w0.sin())
}

impl Coefficients {
    fn normalised(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Self {
        Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
        }
    }

    /// Butterworth (Q = 1/√2) low-pass: −3 dB at `hz`.
    fn low_pass(hz: f32, sample_rate: f64) -> Self {
        let (cos, sin) = angle(hz, sample_rate);
        let alpha = sin / (2.0 * FRAC_1_SQRT_2);
        let b = (1.0 - cos) / 2.0;
        Self::normalised(b, 2.0 * b, b, 1.0 + alpha, -2.0 * cos, 1.0 - alpha)
    }

    /// Butterworth (Q = 1/√2) high-pass: −3 dB at `hz`.
    fn high_pass(hz: f32, sample_rate: f64) -> Self {
        let (cos, sin) = angle(hz, sample_rate);
        let alpha = sin / (2.0 * FRAC_1_SQRT_2);
        let b = (1.0 + cos) / 2.0;
        Self::normalised(b, -2.0 * b, b, 1.0 + alpha, -2.0 * cos, 1.0 - alpha)
    }

    /// Peaking bell: exactly `db` at `hz`.
    fn bell(hz: f32, db: f32, q: f32, sample_rate: f64) -> Self {
        let (cos, sin) = angle(hz, sample_rate);
        let a = 10f64.powf(db as f64 / 40.0);
        let alpha = sin / (2.0 * q as f64);
        Self::normalised(
            1.0 + alpha * a,
            -2.0 * cos,
            1.0 - alpha * a,
            1.0 + alpha / a,
            -2.0 * cos,
            1.0 - alpha / a,
        )
    }

    /// Shelf with slope 1 (the steepest without a bump): half of `db` at `hz`, all of it far
    /// below.
    fn low_shelf(hz: f32, db: f32, sample_rate: f64) -> Self {
        let (cos, sin) = angle(hz, sample_rate);
        let a = 10f64.powf(db as f64 / 40.0);
        let two_root_a_alpha = a.sqrt() * sin * SQRT_2;
        Self::normalised(
            a * ((a + 1.0) - (a - 1.0) * cos + two_root_a_alpha),
            2.0 * a * ((a - 1.0) - (a + 1.0) * cos),
            a * ((a + 1.0) - (a - 1.0) * cos - two_root_a_alpha),
            (a + 1.0) + (a - 1.0) * cos + two_root_a_alpha,
            -2.0 * ((a - 1.0) + (a + 1.0) * cos),
            (a + 1.0) + (a - 1.0) * cos - two_root_a_alpha,
        )
    }

    /// Shelf with slope 1: half of `db` at `hz`, all of it far above.
    fn high_shelf(hz: f32, db: f32, sample_rate: f64) -> Self {
        let (cos, sin) = angle(hz, sample_rate);
        let a = 10f64.powf(db as f64 / 40.0);
        let two_root_a_alpha = a.sqrt() * sin * SQRT_2;
        Self::normalised(
            a * ((a + 1.0) + (a - 1.0) * cos + two_root_a_alpha),
            -2.0 * a * ((a - 1.0) + (a + 1.0) * cos),
            a * ((a + 1.0) + (a - 1.0) * cos - two_root_a_alpha),
            (a + 1.0) - (a - 1.0) * cos + two_root_a_alpha,
            2.0 * ((a - 1.0) - (a + 1.0) * cos),
            (a + 1.0) - (a - 1.0) * cos - two_root_a_alpha,
        )
    }

    fn lerp_step(from: &Self, to: &Self, steps: f64) -> Self {
        Self {
            b0: (to.b0 - from.b0) / steps,
            b1: (to.b1 - from.b1) / steps,
            b2: (to.b2 - from.b2) / steps,
            a1: (to.a1 - from.a1) / steps,
            a2: (to.a2 - from.a2) / steps,
        }
    }

    fn add(&mut self, step: &Self) {
        self.b0 += step.b0;
        self.b1 += step.b1;
        self.b2 += step.b2;
        self.a1 += step.a1;
        self.a2 += step.a2;
    }
}

/// Coefficients that move linearly to a new target over one tick.
#[derive(Default)]
struct CoefficientRamp {
    current: Coefficients,
    target: Coefficients,
    step: Coefficients,
    remaining: usize,
}

impl CoefficientRamp {
    fn retarget(&mut self, target: Coefficients, snap: bool) {
        if snap {
            self.current = target;
            self.remaining = 0;
        } else if target != self.target {
            self.step = Coefficients::lerp_step(&self.current, &target, TICK as f64);
            self.remaining = TICK;
        }
        self.target = target;
    }

    fn advance(&mut self) {
        if self.remaining > 1 {
            self.current.add(&self.step);
            self.remaining -= 1;
        } else if self.remaining == 1 {
            self.current = self.target;
            self.remaining = 0;
        }
    }
}

#[derive(Clone, Copy, Default)]
struct BiquadState {
    x1: f64,
    x2: f64,
    y1: f64,
    y2: f64,
}

impl BiquadState {
    fn process(&mut self, x: f64, c: &Coefficients) -> f64 {
        let y = c.b0 * x + c.b1 * self.x1 + c.b2 * self.x2 - c.a1 * self.y1 - c.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        // Flushing keeps a decaying state from turning denormal.
        self.y1 = if y.abs() < 1e-30 { 0.0 } else { y };
        y
    }
}

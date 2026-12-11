//! The instrument body: a small bank of parallel resonators, one per strong body mode, beside
//! a direct path, for each channel.
//!
//! Mode frequencies and Qs are typical of each kind of instrument as published (a guitar's or
//! lute's air mode near 100–130 Hz and its top-plate modes at 200–600 Hz, a double bass's air
//! mode near 60 Hz, a dulcimer's or kantele's brighter box modes); no measured responses are
//! copied. The gains are set so that a plucked string comes out about as loud through the body
//! as without it.

use fx_core::svf::{Svf, SvfCoefficients};

use crate::patch::Body;

pub const MAX_MODES: usize = 7;

/// One resonance: frequency in Hz, Q, and peak gain.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mode {
    pub hz: f32,
    pub q: f32,
    pub gain: f32,
}

const fn mode(hz: f32, q: f32, gain: f32) -> Mode {
    Mode { hz, q, gain }
}

/// A round back and a thin top: a strong air mode and close top modes in the low mids.
const LUTE: [Mode; 7] = [
    mode(118.0, 9.0, 0.75),
    mode(232.0, 12.0, 0.75),
    mode(385.0, 14.0, 0.7),
    mode(560.0, 15.0, 0.6),
    mode(820.0, 12.0, 0.45),
    mode(1_250.0, 9.0, 0.35),
    mode(2_300.0, 6.0, 0.2),
];

/// An open soundboard: broad modes spread evenly through the lows and mids.
const HARP: [Mode; 7] = [
    mode(96.0, 6.0, 0.6),
    mode(185.0, 8.0, 0.8),
    mode(320.0, 9.0, 0.8),
    mode(510.0, 9.0, 0.7),
    mode(760.0, 8.0, 0.6),
    mode(1_150.0, 7.0, 0.5),
    mode(1_800.0, 5.0, 0.35),
];

/// A small, stiff box: the air mode higher, and bright modes up to a few kilohertz.
const BOX: [Mode; 7] = [
    mode(265.0, 12.0, 0.7),
    mode(430.0, 15.0, 0.8),
    mode(670.0, 15.0, 0.8),
    mode(990.0, 14.0, 0.75),
    mode(1_520.0, 12.0, 0.7),
    mode(2_400.0, 9.0, 0.6),
    mode(3_600.0, 7.0, 0.45),
];

/// A double bass: the air mode near 60 Hz and the plates' modes up to a few hundred.
const BASS: [Mode; 6] = [
    mode(58.0, 9.0, 0.95),
    mode(104.0, 12.0, 1.0),
    mode(168.0, 12.0, 0.85),
    mode(265.0, 10.0, 0.6),
    mode(420.0, 8.0, 0.4),
    mode(700.0, 6.0, 0.25),
];

/// The modes and the direct path's gain of each body.
pub fn modes(body: Body) -> (&'static [Mode], f32) {
    match body {
        Body::Lute => (&LUTE, 0.45),
        Body::Harp => (&HARP, 0.55),
        Body::Box => (&BOX, 0.5),
        Body::Bass => (&BASS, 0.4),
    }
}

/// A gain on the whole body, so that a plucked string through it is about as loud as without.
pub fn trim(body: Body) -> f32 {
    match body {
        Body::Lute => 1.4,
        Body::Harp => 1.16,
        Body::Box => 1.31,
        Body::Bass => 1.6,
    }
}

pub struct BodyFilter {
    sample_rate: f32,
    body: Option<Body>,
    coefficients: [SvfCoefficients; MAX_MODES],
    gains: [f32; MAX_MODES],
    count: usize,
    direct: f32,
    states: [[Svf; MAX_MODES]; 2],
}

impl BodyFilter {
    pub fn new(sample_rate: f32) -> Self {
        let mut filter = Self {
            sample_rate,
            body: None,
            coefficients: [SvfCoefficients::new(100.0, 1.0, sample_rate); MAX_MODES],
            gains: [0.0; MAX_MODES],
            count: 0,
            direct: 1.0,
            states: [[Svf::default(); MAX_MODES]; 2],
        };
        filter.set_body(Body::default());
        filter
    }

    pub fn set_body(&mut self, body: Body) {
        if self.body == Some(body) {
            return;
        }
        self.body = Some(body);
        let (modes, direct) = modes(body);
        let trim = trim(body);
        self.count = modes.len();
        self.direct = direct * trim;
        for (i, mode) in modes.iter().enumerate() {
            self.coefficients[i] = SvfCoefficients::new(mode.hz, mode.q, self.sample_rate);
            self.gains[i] = mode.gain * trim;
        }
    }

    /// The body's output for one stereo frame.
    #[inline]
    pub fn process(&mut self, frame: [f32; 2]) -> [f32; 2] {
        let mut out = [0.0; 2];
        for (channel, &x) in frame.iter().enumerate() {
            let modes = self.states[channel][..self.count]
                .iter_mut()
                .zip(&self.coefficients)
                .zip(&self.gains);
            let mut sum = self.direct * x;
            for ((state, c), gain) in modes {
                sum += gain * c.k * state.process(x, c).band;
            }
            out[channel] = sum;
        }
        out
    }

    pub fn reset(&mut self) {
        self.states = [[Svf::default(); MAX_MODES]; 2];
    }
}

/// The body's gain in dB at `hz`, from the resonators' analogue prototypes (which the
/// filters match closely below a few kilohertz): for charts and the editor.
pub fn response_db(body: Body, hz: f32) -> f32 {
    let (modes, direct) = modes(body);
    let trim = trim(body) as f64;
    let omega = std::f64::consts::TAU * hz as f64;
    let (mut re, mut im) = (direct as f64, 0.0f64);
    for mode in modes {
        // k·w0·s / (s² + k·w0·s + w0²) at s = jω: unity at the peak.
        let w0 = std::f64::consts::TAU * mode.hz as f64;
        let bandwidth = w0 / mode.q as f64 * omega;
        let detune = w0 * w0 - omega * omega;
        let norm = detune * detune + bandwidth * bandwidth;
        let gain = mode.gain as f64;
        re += gain * bandwidth * bandwidth / norm;
        im += gain * bandwidth * detune / norm;
    }
    (10.0 * (trim * trim * (re * re + im * im)).log10()) as f32
}

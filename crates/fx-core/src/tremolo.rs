//! Tumeric Tremolo: a volume tremolo or an equal-power auto-pan, moved by one LFO in Hz or synced
//! to the song.
//!
//! The LFO's shape morphs from a sine through a triangle to a rounded square. The square is the
//! triangle through a normalised tanh, `tanh(g·tri) / tanh(g)`; `g` sets how square it is and so
//! how steep its edges are. However fast the rate, `g` is held low enough that a full swing takes
//! at least [`MIN_EDGE_MS`], so the gain never jumps and the edges never click.
//!
//! Each cycle starts with its loud half (panning, its left half): a sine or triangle rises
//! through the middle at the start and peaks a quarter cycle in, and the square's loud half
//! begins at the start. Synced, a cycle starts on every multiple of the division in the song, so
//! notes on the grid start loud.
//!
//! A change of mode crossfades between the two gains instead of switching.

use std::f64::consts::TAU;
use std::ops::RangeInclusive;

use crate::effect::{StereoEffect, Transport, clamp, finite};
use crate::gain::db_to_gain;
use crate::lfo::{Lfo, LfoRate};
use crate::smoothing::{Engagement, Smoother};

pub const RATE_HZ: RangeInclusive<f32> = 0.05..=20.0;
pub const DEPTH: RangeInclusive<f32> = 0.0..=1.0;
/// 0 is a sine, 0.5 a triangle, 1 a rounded square.
pub const SHAPE: RangeInclusive<f32> = 0.0..=1.0;
pub const STEREO_DEGREES: RangeInclusive<f32> = 0.0..=180.0;
pub const OUT_DB: RangeInclusive<f32> = -24.0..=12.0;
/// The quickest a full swing of the square may be: from silent to full gain at depth 100%.
pub const MIN_EDGE_MS: f32 = 4.0;
/// `g` of the square at slow rates: each edge then takes about a tenth of a half cycle.
const SQUARENESS: f32 = 10.0;
/// `g` never goes below this, where the square is a triangle anyway (and the division safe).
const LEAST_SQUARENESS: f32 = 0.1;
const MODE_FADE_MS: f32 = 20.0;
const LFO_SEED: u32 = 0x7E3E_0010;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TremoloMode {
    /// The level swings; the channels may swing apart (`stereo_degrees`).
    #[default]
    Tremolo,
    /// The sound swings between left and right at constant power.
    AutoPan,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TremoloSettings {
    pub mode: TremoloMode,
    pub rate: LfoRate,
    /// 0..1: how far the level falls, or how far the sound pans.
    pub depth: f32,
    /// 0 sine, 0.5 triangle, 1 rounded square.
    pub shape: f32,
    /// Phase offset of the right channel's tremolo in degrees; auto-pan ignores it.
    pub stereo_degrees: f32,
    pub out_db: f32,
}

impl Default for TremoloSettings {
    fn default() -> Self {
        Self {
            mode: TremoloMode::Tremolo,
            rate: LfoRate::Hz(4.0),
            depth: 0.5,
            shape: 0.0,
            stereo_degrees: 0.0,
            out_db: 0.0,
        }
    }
}

/// The LFO's value, -1..1, at `phase` cycles: rising through 0 at the start of a cycle, 1 a
/// quarter cycle in, -1 three quarters in.
#[inline]
pub fn wave(phase: f64, shape: f32, squareness: f32) -> f32 {
    // The shapes below peak at phase 0; a quarter cycle later puts their loud half first.
    let phase = phase - 0.25;
    let phase = phase - phase.floor();
    let triangle = (1.0 - 4.0 * (phase - phase.round()).abs()) as f32;
    if shape <= 0.5 {
        let sine = (TAU * phase).cos() as f32;
        sine + (triangle - sine) * 2.0 * shape
    } else {
        let square = (squareness * triangle).tanh() / squareness.tanh();
        triangle + (square - triangle) * (2.0 * shape - 1.0)
    }
}

/// How square the square may be at `cycles_per_second`: the steepest slope of
/// `tanh(g·tri) / tanh(g)` is `4 · rate · g / tanh(g)` per second, which a full swing in
/// [`MIN_EDGE_MS`] allows up to `2 / edge`.
pub fn squareness(cycles_per_second: f64) -> f32 {
    let edge_s = MIN_EDGE_MS as f64 / 1000.0;
    let limit = 1.0 / (2.0 * cycles_per_second.max(1e-9) * edge_s);
    // g / tanh(g) is within 0.6% of g from 3 up, which covers every rate up to 40 Hz. Faster,
    // the edges come closer to the triangle's own slope, which is all that is left.
    (limit as f32).clamp(LEAST_SQUARENESS, SQUARENESS)
}

/// Left and right gains for a pan of -1 (left) ..1 (right) at constant power, both 1 in the
/// middle.
#[inline]
pub fn pan_gains(pan: f32) -> [f32; 2] {
    let angle = (pan.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
    let (sin, cos) = angle.sin_cos();
    [
        std::f32::consts::SQRT_2 * cos,
        std::f32::consts::SQRT_2 * sin,
    ]
}

pub struct Tremolo {
    sample_rate: f32,
    rate: LfoRate,
    lfo: Lfo,
    /// 0 while tremolo, 1 while auto-pan, fading between.
    panning: Engagement,
    depth: Smoother,
    shape: Smoother,
    /// Right-channel offset in LFO cycles.
    stereo: Smoother,
    /// Linear gain.
    out: Smoother,
    primed: bool,
}

impl StereoEffect for Tremolo {
    type Settings = TremoloSettings;

    fn new(sample_rate: f32) -> Self {
        let defaults = TremoloSettings::default();
        let smoother = |value| Smoother::new(value, sample_rate);
        Self {
            sample_rate,
            rate: defaults.rate,
            lfo: Lfo::new(LFO_SEED),
            panning: Engagement::new(MODE_FADE_MS, sample_rate),
            depth: smoother(defaults.depth),
            shape: smoother(defaults.shape),
            stereo: smoother(0.0),
            out: smoother(1.0),
            primed: false,
        }
    }

    fn reset(&mut self) {
        self.lfo.reset();
        self.primed = false;
    }

    fn set(&mut self, settings: &TremoloSettings) {
        let snap = !self.primed;
        self.primed = true;
        self.rate = match settings.rate {
            LfoRate::Hz(hz) => LfoRate::Hz(clamp(hz, &RATE_HZ)),
            synced => synced,
        };
        self.panning
            .set(settings.mode == TremoloMode::AutoPan, snap);
        self.depth.set(clamp(settings.depth, &DEPTH), snap);
        self.shape.set(clamp(settings.shape, &SHAPE), snap);
        let stereo = clamp(settings.stereo_degrees, &STEREO_DEGREES);
        self.stereo.set(stereo / 360.0, snap);
        self.out
            .set(db_to_gain(clamp(settings.out_db, &OUT_DB)), snap);
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], transport: &Transport) {
        if let (LfoRate::Synced(division), Some(beats)) = (self.rate, transport.beats) {
            self.lfo.set_position(beats / division.beats());
        }
        let cycles_per_second = self.rate.cycles_per_second(transport.bpm);
        let increment = cycles_per_second / self.sample_rate as f64;
        let squareness = squareness(cycles_per_second);
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let depth = self.depth.next();
            let shape = self.shape.next();
            let stereo = self.stereo.next() as f64;
            let out = self.out.next();
            let panning = self.panning.next();

            let phase = self.lfo.phase();
            let wave_l = wave(phase, shape, squareness);
            let tremolo = if panning < 1.0 {
                let wave_r = if stereo == 0.0 {
                    wave_l
                } else {
                    wave(phase + stereo, shape, squareness)
                };
                [wave_l, wave_r].map(|w| 1.0 - depth * 0.5 * (1.0 - w))
            } else {
                [1.0; 2]
            };
            let pan = if panning > 0.0 {
                pan_gains(-depth * wave_l)
            } else {
                [1.0; 2]
            };
            self.lfo.advance(increment);

            let gains = [0, 1].map(|ch| out * (tremolo[ch] + (pan[ch] - tremolo[ch]) * panning));
            *l = finite(*l) * gains[0];
            *r = finite(*r) * gains[1];
        }
    }
}

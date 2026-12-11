//! Tumeric Ducker: dips its own sound while a sidechain key plays, as a bass ducks under a kick.
//!
//! The key, optionally low-passed so that only a kick gets through from a full drum track, goes
//! to a stereo-linked peak detector that reads the loudest sample of the last 20 to 25 ms, which
//! spans a low note's zero crossings.
//! When the detected level rises above the threshold the sound dips by the depth; it stays down
//! while the key stays above the threshold (less [`HYSTERESIS_DB`]) and for the hold time after,
//! then comes back. Attack and release are time constants, as in the compressor: after a step
//! the dip covers 63 % of the way. The dip is smoothed in dB, so the release sounds even at any
//! depth.
//!
//! Without a key (or with one below the threshold) the sound passes bit for bit.

use std::ops::RangeInclusive;

use crate::cut::Cut;
use crate::effect::{StereoEffect, Transport, clamp, finite, key_sample};
use crate::gain::{db_to_gain, gain_to_db};
use crate::smoothing::{Engagement, SMOOTHING_MS, Smoother, time_constant};
use crate::svf::{FilterMode, MultiCoefficients, MultiFilter, Slope};
use crate::tempo::ms_to_samples;

pub const THRESHOLD_DB: RangeInclusive<f32> = -60.0..=0.0;
/// How much quieter the sound gets in a dip. The top of the range is silence (see
/// [`depth_is_silent`]).
pub const DEPTH_DB: RangeInclusive<f32> = 0.0..=48.0;
pub const ATTACK_MS: RangeInclusive<f32> = 0.1..=100.0;
pub const HOLD_MS: RangeInclusive<f32> = 0.0..=500.0;
pub const RELEASE_MS: RangeInclusive<f32> = 10.0..=2_000.0;
/// The key low-pass corner. The top of the range is off (see [`crate::cut::highcut_is_off`]).
pub const KEY_FILTER_HZ: RangeInclusive<f32> = 20.0..=1_000.0;

/// How far below the threshold the key must fall before a dip lets go, so a key hovering at
/// the threshold does not flutter the sound.
pub const HYSTERESIS_DB: f32 = 3.0;
/// The detector reads the key's peak over the last [`DETECTOR_SLICE_MS`] ×
/// [`DETECTOR_SLICES`] to one slice more: 20 to 25 ms, over half a cycle of 25 Hz, so a low
/// kick's zero crossings never read as silence, and short enough to let go soon after the key
/// stops.
pub const DETECTOR_SLICE_MS: f32 = 5.0;
pub const DETECTOR_SLICES: usize = 4;
/// How long the key filter takes to fade in or out at its Off end, and Listen to switch.
const SWITCH_MS: f32 = 10.0;

/// Whether `depth_db` is at the top of its range, where a dip falls to silence. The top covers
/// what a one-decimal display rounds to it, so whatever reads as the top is silent.
pub fn depth_is_silent(depth_db: f32) -> bool {
    depth_db >= DEPTH_DB.end() - 0.05
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DuckerSettings {
    /// The key level, in dB, above which the sound dips.
    pub threshold_db: f32,
    /// How much quieter the sound gets in a dip, in dB; the top of the range is silence.
    pub depth_db: f32,
    pub attack_ms: f32,
    /// How long the dip stays down after the key falls below the threshold.
    pub hold_ms: f32,
    pub release_ms: f32,
    /// The key low-pass corner in Hz; off at the top of its range.
    pub key_filter_hz: f32,
    /// Put out the filtered key instead of the ducked sound.
    pub listen: bool,
}

impl Default for DuckerSettings {
    fn default() -> Self {
        Self {
            threshold_db: -24.0,
            depth_db: 12.0,
            attack_ms: 3.0,
            hold_ms: 30.0,
            release_ms: 250.0,
            key_filter_hz: *KEY_FILTER_HZ.end(),
            listen: false,
        }
    }
}

/// What the ducker did since the last [`Ducker::take_meter`], for a live display.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DuckerMeter {
    /// The loudest detected key level in dB; silence reads as -200.
    pub key_db: f32,
    /// The deepest dip: 0 none, 1 the full depth.
    pub dip: f32,
}

/// The loudest key sample over a sliding window: the peaks of the last [`DETECTOR_SLICES`]
/// slices of [`DETECTOR_SLICE_MS`] and of the slice being filled.
#[derive(Clone, Copy, Debug)]
struct Detector {
    slices: [f32; DETECTOR_SLICES],
    next_slice: usize,
    /// The loudest of `slices`.
    finished: f32,
    /// The slice being filled: its peak and how many frames it holds so far.
    filling: f32,
    filled: u32,
    slice_frames: u32,
}

impl Detector {
    fn new(sample_rate: f32) -> Self {
        Self {
            slices: [0.0; DETECTOR_SLICES],
            next_slice: 0,
            finished: 0.0,
            filling: 0.0,
            filled: 0,
            slice_frames: ms_to_samples(DETECTOR_SLICE_MS, sample_rate)
                .round()
                .max(1.0) as u32,
        }
    }

    /// Takes the next key peak; returns the level over the window.
    #[inline]
    fn next(&mut self, peak: f32) -> f32 {
        self.filling = self.filling.max(peak);
        let level = self.filling.max(self.finished);
        self.filled += 1;
        if self.filled >= self.slice_frames {
            self.slices[self.next_slice] = self.filling;
            self.next_slice = (self.next_slice + 1) % DETECTOR_SLICES;
            self.finished = self.slices.iter().copied().fold(0.0, f32::max);
            self.filling = 0.0;
            self.filled = 0;
        }
        level
    }

    fn reset(&mut self) {
        *self = Self {
            slices: [0.0; DETECTOR_SLICES],
            next_slice: 0,
            finished: 0.0,
            filling: 0.0,
            filled: 0,
            ..*self
        };
    }
}

/// Attack and release coefficients, and the hold in frames.
#[derive(Clone, Copy, PartialEq)]
struct Timing {
    attack: f32,
    release: f32,
    hold: u32,
}

impl Timing {
    fn new(settings: &DuckerSettings, sample_rate: f32) -> Self {
        Self {
            attack: time_constant(clamp(settings.attack_ms, &ATTACK_MS), sample_rate),
            release: time_constant(clamp(settings.release_ms, &RELEASE_MS), sample_rate),
            hold: ms_to_samples(clamp(settings.hold_ms, &HOLD_MS), sample_rate).round() as u32,
        }
    }
}

/// Tumeric Ducker for one stereo pair. Never allocates, locks or panics.
pub struct Ducker {
    sample_rate: f32,
    timing: Timing,
    threshold_db: Smoother,
    depth_db: Smoother,
    /// How far the top of Depth's range, silence, is engaged.
    silence: Engagement,
    /// The key filter's corner in octaves (log2 Hz), so it glides evenly in pitch.
    key_octaves: Smoother,
    key_coefficients: MultiCoefficients,
    key_filters: [MultiFilter; 2],
    key_cut: Cut,
    listen: Engagement,
    primed: bool,
    detector: Detector,
    /// Whether the key is (or was, within the hold) above the threshold.
    ducking: bool,
    /// Frames of hold left after the key fell below the threshold.
    hold_left: u32,
    /// How far down the sound is: 0 not at all, 1 the full depth. In f64, so the follower
    /// reaches either end: in f32 a slow one stalls short of 1, where its steps round away.
    dip: f64,
    meter: DuckerMeter,
}

impl Ducker {
    /// The loudest key level and the deepest dip since the last call, then starts over.
    pub fn take_meter(&mut self) -> DuckerMeter {
        std::mem::replace(&mut self.meter, Self::QUIET_METER)
    }

    const QUIET_METER: DuckerMeter = DuckerMeter {
        key_db: -200.0,
        dip: 0.0,
    };

    fn key_filter(hz: f32, sample_rate: f32) -> MultiCoefficients {
        MultiCoefficients::new(FilterMode::LowPass, Slope::Db24, hz, 0.0, sample_rate)
    }

    /// Ducks `left` and `right` by the key; missing key samples are silence.
    fn duck(&mut self, left: &mut [f32], right: &mut [f32], key_left: &[f32], key_right: &[f32]) {
        let mut loudest = 0.0f32;
        for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
            (*l, *r) = (finite(*l), finite(*r));

            if self.key_octaves.is_moving() {
                let hz = self.key_octaves.next().exp2();
                self.key_coefficients = Self::key_filter(hz, self.sample_rate);
            }
            let filtered = self.key_cut.next();
            let mut key = [key_sample(key_left, i), key_sample(key_right, i)];
            for (sample, filter) in key.iter_mut().zip(&mut self.key_filters) {
                let low = filter.process(*sample, &self.key_coefficients);
                *sample += (low - *sample) * filtered;
            }
            let level = self.detector.next(key[0].abs().max(key[1].abs()));
            loudest = loudest.max(level);

            let threshold_db = self.threshold_db.next();
            let level_db = gain_to_db(level);
            let letting_go = if self.ducking { HYSTERESIS_DB } else { 0.0 };
            if level_db >= threshold_db - letting_go {
                self.ducking = true;
                self.hold_left = self.timing.hold;
            } else if self.hold_left > 0 {
                self.hold_left -= 1;
            } else {
                self.ducking = false;
            }
            let (target, coefficient) = if self.ducking {
                (1.0, self.timing.attack)
            } else {
                (0.0, self.timing.release)
            };
            self.dip = target + (self.dip - target) * coefficient as f64;
            if (self.dip - target).abs() < 1e-6 {
                self.dip = target;
            }
            let dip = self.dip as f32;
            self.meter.dip = self.meter.dip.max(dip);

            let depth_db = self.depth_db.next();
            let silence = self.silence.next();
            if dip > 0.0 {
                let gain = db_to_gain(-depth_db * dip) * (1.0 - silence * dip);
                *l *= gain;
                *r *= gain;
            }

            let listen = self.listen.next();
            if listen > 0.0 {
                *l += (key[0] - *l) * listen;
                *r += (key[1] - *r) * listen;
            }
        }
        self.meter.key_db = self.meter.key_db.max(gain_to_db(loudest));
    }
}

impl StereoEffect for Ducker {
    type Settings = DuckerSettings;

    fn new(sample_rate: f32) -> Self {
        let defaults = DuckerSettings::default();
        let smoother = |value| Smoother::new(value, sample_rate);
        let key_hz = defaults.key_filter_hz;
        Self {
            sample_rate,
            timing: Timing::new(&defaults, sample_rate),
            threshold_db: smoother(defaults.threshold_db),
            depth_db: smoother(defaults.depth_db),
            silence: Engagement::new(SMOOTHING_MS, sample_rate),
            key_octaves: smoother(key_hz.log2()),
            key_coefficients: Self::key_filter(key_hz, sample_rate),
            key_filters: [MultiFilter::default(); 2],
            key_cut: Cut::highcut(KEY_FILTER_HZ, sample_rate),
            listen: Engagement::new(SWITCH_MS, sample_rate),
            primed: false,
            detector: Detector::new(sample_rate),
            ducking: false,
            hold_left: 0,
            dip: 0.0,
            meter: Self::QUIET_METER,
        }
    }

    fn reset(&mut self) {
        self.key_filters = [MultiFilter::default(); 2];
        self.detector.reset();
        self.ducking = false;
        self.hold_left = 0;
        self.dip = 0.0;
        self.meter = Self::QUIET_METER;
        self.primed = false;
    }

    fn set(&mut self, settings: &DuckerSettings) {
        let snap = !self.primed;
        self.primed = true;
        let timing = Timing::new(settings, self.sample_rate);
        if timing != self.timing {
            self.timing = timing;
            self.hold_left = self.hold_left.min(timing.hold);
        }
        self.threshold_db
            .set(clamp(settings.threshold_db, &THRESHOLD_DB), snap);
        let depth_db = clamp(settings.depth_db, &DEPTH_DB);
        self.depth_db.set(depth_db, snap);
        self.silence.set(depth_is_silent(depth_db), snap);
        let key_hz = clamp(settings.key_filter_hz, &KEY_FILTER_HZ);
        self.key_octaves.set(key_hz.log2(), snap);
        if snap {
            self.key_coefficients = Self::key_filter(key_hz, self.sample_rate);
        }
        self.key_cut.set(settings.key_filter_hz, snap);
        self.listen.set(settings.listen, snap);
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _transport: &Transport) {
        self.duck(left, right, &[], &[]);
    }

    fn process_keyed(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        key_left: &[f32],
        key_right: &[f32],
        _transport: &Transport,
    ) {
        self.duck(left, right, key_left, key_right);
    }
}

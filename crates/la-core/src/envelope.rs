//! The multi-stage envelope every partial uses three times: TVA, TVF and pitch.
//!
//! Attack is a linear rise to 1. Then two decays (to the break level, then to sustain), a
//! sustain and a release to 0. Each decay and the release is an exponential curve aimed a
//! little past its target, so that it covers 60 dB of the remaining distance in its set time and
//! lands exactly on the target then. Every stage starts from where the level is, so a retrigger
//! never jumps.
//!
//! - The TVA uses all of it.
//! - The TVF is an ADSR: its decay runs to the break level, which is the sustain level, and its
//!   second decay takes no time.
//! - The pitch envelope rises, then decays to a break and sustain of 0, and is never released.
//!
//! The level and the rates are `f64`: a 30 s segment at 192 kHz, slowed further by time key
//! follow, moves the level by a millionth of itself per sample, which `f32` would round off.

/// Overshoot past the target, relative to the segment's height. 0.001 is 60 dB.
const OVERSHOOT: f64 = 0.001;

/// Stage times in seconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct EnvelopeTimes {
    pub attack: f32,
    pub decay1: f32,
    pub decay2: f32,
    pub release: f32,
}

/// Per-sample rates for one set of times.
#[derive(Clone, Copy, Debug)]
pub(crate) struct EnvelopeRates {
    attack_step: f64,
    decay1: f64,
    decay2: f64,
    release: f64,
}

impl EnvelopeRates {
    pub fn new(times: EnvelopeTimes, sample_rate: f32) -> Self {
        Self {
            attack_step: linear_step(times.attack, sample_rate),
            decay1: exponential_coefficient(times.decay1, sample_rate),
            decay2: exponential_coefficient(times.decay2, sample_rate),
            release: exponential_coefficient(times.release, sample_rate),
        }
    }

    /// The same envelope running `speed` times faster.
    pub fn scaled(&self, speed: f32) -> Self {
        let speed = speed as f64;
        Self {
            attack_step: (self.attack_step * speed).min(1.0),
            decay1: self.decay1.powf(speed),
            decay2: self.decay2.powf(speed),
            release: self.release.powf(speed),
        }
    }
}

/// Per-sample step of a linear rise from 0 to 1 in `seconds` (1 for instant).
fn linear_step(seconds: f32, sample_rate: f32) -> f64 {
    (1.0 / (seconds as f64 * sample_rate as f64)).min(1.0)
}

/// Per-sample factor of an exponential segment that covers 60 dB in `seconds` (0 for instant).
fn exponential_coefficient(seconds: f32, sample_rate: f32) -> f64 {
    let samples = seconds as f64 * sample_rate as f64;
    if samples < 1.0 {
        return 0.0;
    }
    let log_ratio = ((1.0 + OVERSHOOT) / OVERSHOOT).ln();
    (-log_ratio / samples).exp()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Idle,
    Attack,
    Decay1,
    Decay2,
    Sustain,
    Release,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Envelope {
    stage: Stage,
    level: f64,
    /// The level the current segment started from, which sets its direction and overshoot.
    from: f64,
}

impl Envelope {
    pub const IDLE: Self = Self {
        stage: Stage::Idle,
        level: 0.0,
        from: 0.0,
    };

    /// From silence.
    pub fn start(&mut self) {
        self.level = 0.0;
        self.stage = Stage::Attack;
    }

    /// Attacks again from the current level.
    pub fn retrigger(&mut self) {
        self.stage = Stage::Attack;
    }

    pub fn release(&mut self) {
        if self.stage != Stage::Idle {
            self.enter(Stage::Release);
        }
    }

    pub fn is_idle(&self) -> bool {
        self.stage == Stage::Idle
    }

    pub fn level(&self) -> f32 {
        self.level as f32
    }

    fn enter(&mut self, stage: Stage) {
        self.stage = stage;
        self.from = self.level;
    }

    /// The next level, with the break and sustain levels as they are this sample.
    pub fn next(&mut self, rates: &EnvelopeRates, break_level: f32, sustain: f32) -> f32 {
        match self.stage {
            Stage::Idle => {}
            Stage::Attack => {
                self.level += rates.attack_step;
                if self.level >= 1.0 {
                    self.level = 1.0;
                    self.enter(Stage::Decay1);
                }
            }
            Stage::Decay1 => {
                if self.approach(break_level as f64, rates.decay1) {
                    self.enter(Stage::Decay2);
                }
            }
            Stage::Decay2 => {
                if self.approach(sustain as f64, rates.decay2) {
                    self.enter(Stage::Sustain);
                }
            }
            Stage::Sustain => self.level = sustain as f64,
            Stage::Release => {
                if self.approach(0.0, rates.release) {
                    self.stage = Stage::Idle;
                }
            }
        }
        self.level as f32
    }

    /// One step of an exponential segment from `from` toward `target`. Returns true, with the
    /// level on the target, once the segment has arrived.
    fn approach(&mut self, target: f64, coefficient: f64) -> bool {
        let floor = target - OVERSHOOT * (self.from - target);
        let next = floor + (self.level - floor) * coefficient;
        let arrived = if self.from >= target {
            next <= target
        } else {
            next >= target
        };
        if arrived || next == self.level {
            self.level = target;
            true
        } else {
            self.level = next;
            false
        }
    }
}

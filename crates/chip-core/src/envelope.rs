//! The SID's ADSR envelope generator: an 8-bit counter stepped at the rates of the chip's
//! table, counted in chip clock cycles.
//!
//! - Attack counts up linearly, one step per rate period, from wherever the counter is.
//! - Decay counts down to the sustain level and release down to zero, each step taking a
//!   multiple of the rate period that grows as the counter passes 93, 54, 26, 14 and 6. That
//!   piecewise-exponential curve makes a full decay or release about three times as long as an
//!   attack at the same setting.
//! - Sustain is a 4-bit level: the counter stops at `sustain × 17`.
//!
//! The chip's rate counter is not reset on a gate change, which delays some notes by up to
//! 33 ms (the "ADSR bug" that players work around with a hard restart). This model restarts it,
//! so every attack starts on time.

use crate::limits::MAX_NIBBLE;

/// The PAL C64's system clock, which steps the envelopes.
pub const CLOCK_HZ: f64 = 985_248.0;

/// Clock cycles per counter step for each rate setting.
pub const RATE_PERIODS: [u16; 16] = [
    9, 32, 63, 95, 149, 220, 267, 313, 392, 977, 1954, 3126, 3907, 11720, 19532, 31251,
];

/// The datasheet's nominal times in seconds, for display.
pub const ATTACK_SECONDS: [f32; 16] = [
    0.002, 0.008, 0.016, 0.024, 0.038, 0.056, 0.068, 0.080, 0.100, 0.250, 0.500, 0.800, 1.0, 3.0,
    5.0, 8.0,
];
pub const DECAY_SECONDS: [f32; 16] = [
    0.006, 0.024, 0.048, 0.072, 0.114, 0.168, 0.204, 0.240, 0.300, 0.750, 1.5, 2.4, 3.0, 9.0, 15.0,
    24.0,
];

/// Rate periods per decay or release step once the counter has reached each threshold.
const EXPONENTIAL_STEPS: [(u8, u8); 7] = [
    (0xFF, 1),
    (0x5D, 2),
    (0x36, 4),
    (0x1A, 8),
    (0x0E, 16),
    (0x06, 30),
    (0x00, 1),
];

/// Settings as on the chip: attack, decay and release index `RATE_PERIODS`; sustain is a level
/// 0..=15.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EnvelopePatch {
    pub attack: u8,
    pub decay: u8,
    pub sustain: u8,
    pub release: u8,
}

impl EnvelopePatch {
    pub fn sanitized(self) -> Self {
        Self {
            attack: self.attack.min(MAX_NIBBLE),
            decay: self.decay.min(MAX_NIBBLE),
            sustain: self.sustain.min(MAX_NIBBLE),
            release: self.release.min(MAX_NIBBLE),
        }
    }

    /// The counter value decay stops at.
    pub fn sustain_counter(&self) -> u8 {
        self.sustain.min(MAX_NIBBLE) * 17
    }
}

/// Time of a full attack, 0 to 255, at `rate`.
pub fn attack_seconds(rate: u8) -> f64 {
    255.0 * period(rate) / CLOCK_HZ
}

/// Time for decay or release at `rate` to fall from `from` to `to` (counter values).
pub fn fall_seconds(rate: u8, from: u8, to: u8) -> f64 {
    let mut envelope = Envelope {
        counter: from,
        stage: Stage::Release,
        cycles: 0.0,
        exponential_count: 0,
        exponential_period: exponential_period_at(from),
    };
    let mut periods = 0u32;
    while envelope.counter > to {
        envelope.step(0);
        periods += 1;
    }
    periods as f64 * period(rate) / CLOCK_HZ
}

fn period(rate: u8) -> f64 {
    RATE_PERIODS[rate.min(MAX_NIBBLE) as usize] as f64
}

/// The step multiple in effect at `counter` while it falls.
fn exponential_period_at(counter: u8) -> u8 {
    EXPONENTIAL_STEPS
        .iter()
        .rev()
        .find(|(threshold, _)| counter <= *threshold && *threshold != 0)
        .map_or(1, |&(_, steps)| steps)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Attack,
    DecaySustain,
    Release,
}

#[derive(Clone, Copy, Debug)]
pub struct Envelope {
    counter: u8,
    stage: Stage,
    /// Clock cycles since the last rate step.
    cycles: f64,
    exponential_count: u8,
    exponential_period: u8,
}

impl Envelope {
    pub const SILENT: Self = Self {
        counter: 0,
        stage: Stage::Release,
        cycles: 0.0,
        exponential_count: 0,
        exponential_period: 1,
    };

    pub fn gate_on(&mut self) {
        self.stage = Stage::Attack;
        self.cycles = 0.0;
    }

    pub fn gate_off(&mut self) {
        if self.stage != Stage::Release {
            self.stage = Stage::Release;
            self.cycles = 0.0;
        }
    }

    /// 0..1.
    pub fn level(&self) -> f32 {
        self.counter as f32 * (1.0 / 255.0)
    }

    /// Released and at zero.
    pub fn is_silent(&self) -> bool {
        self.stage == Stage::Release && self.counter == 0
    }

    /// Runs for `cycles` chip clock cycles.
    #[inline]
    pub fn advance(&mut self, patch: &EnvelopePatch, cycles: f64) {
        self.cycles += cycles;
        loop {
            let rate = match self.stage {
                Stage::Attack => patch.attack,
                Stage::DecaySustain => patch.decay,
                Stage::Release => patch.release,
            };
            let period = period(rate);
            if self.cycles < period {
                break;
            }
            self.cycles -= period;
            self.step(patch.sustain_counter());
        }
    }

    fn step(&mut self, sustain: u8) {
        match self.stage {
            Stage::Attack => {
                self.exponential_count = 0;
                self.counter = self.counter.saturating_add(1);
                if self.counter == 0xFF {
                    self.stage = Stage::DecaySustain;
                }
            }
            Stage::DecaySustain | Stage::Release => {
                self.exponential_count += 1;
                if self.exponential_count < self.exponential_period {
                    return;
                }
                self.exponential_count = 0;
                // Decay stops at the sustain level; one set above the counter is never
                // reached, and the counter falls to zero, as on the chip.
                let holds = self.stage == Stage::DecaySustain && self.counter == sustain;
                if !holds {
                    self.counter = self.counter.saturating_sub(1);
                }
            }
        }
        if let Some(&(_, steps)) = EXPONENTIAL_STEPS
            .iter()
            .find(|(threshold, _)| *threshold == self.counter)
        {
            self.exponential_period = steps;
        }
    }
}

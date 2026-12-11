//! The tank, running at the internal rate. Everything it stores or passes on is truncated to the
//! fixed-point word; nothing in it moves, so the tail keeps the period's grain and slight ring.

use std::f32::consts::TAU;

use super::modes::{
    ALLPASSES, COMBS, CombShape, TAP_DAMPING_HZ, TAP_ENTRANCE_HZ, TAP_FEEDBACK, TAP_LEVEL, TAPS,
    VintageMode, comb_shape, tap_loop_ms,
};
use super::word::Word;
use crate::allpass::Allpass;
use crate::delay_line::DelayLine;
use crate::fading_tap::FadingTap;
use crate::gain::loop_gain;

/// Feedback of every allpass: little diffusion.
const ALLPASS_GAIN: f32 = 0.5;
/// How long Tap Delay crossfades from its old loop length to a new one, instead of sliding the
/// read positions and bending the pitch.
const LOOP_FADE_MS: f32 = 40.0;

/// The era's one-pole low-pass, `y += a · (x − y)`: the coefficient for a corner at `hz`.
fn lowpass_coefficient(hz: f32, rate: f32) -> f32 {
    1.0 - (-TAU * hz.min(0.45 * rate) / rate).exp()
}

/// The longest delays, in ms, that any mode reads: lines are sized for them.
pub(super) struct Reach {
    pub allpass_ms: f32,
    pub entrance_ms: f32,
    pub comb_ms: f32,
    pub loop_ms: f32,
}

pub(super) struct Tank {
    mode: VintageMode,
    /// The time and rate the tuning was made for.
    tuned_for: Option<(f32, f32)>,
    combs: CombNetwork,
    taps: TapLoop,
}

impl Tank {
    /// Lines for `max_rate` and the delays in `reach`. Allocates.
    pub fn new(max_rate: f32, reach: &Reach) -> Self {
        let frames = |ms: f32| (ms * max_rate / 1000.0).ceil() as usize + 4;
        Self {
            mode: VintageMode::Room,
            tuned_for: None,
            combs: CombNetwork {
                allpasses: std::array::from_fn(|_| Allpass::new(frames(reach.allpass_ms))),
                entrance: DelayLine::new(frames(reach.entrance_ms)),
                entrance_state: 0.0,
                combs: std::array::from_fn(|_| DelayLine::new(frames(reach.comb_ms))),
                comb_states: [0.0; COMBS],
                tuning: CombTuning::default(),
            },
            taps: TapLoop {
                line: DelayLine::new(frames(reach.loop_ms)),
                entrance_state: 0.0,
                loop_state: 0.0,
                end: FadingTap::new(0.0, 1.0),
                middle: FadingTap::new(0.0, 1.0),
                entrance_coefficient: 1.0,
                damping_coefficient: 1.0,
            },
        }
    }

    pub fn mode(&self) -> VintageMode {
        self.mode
    }

    /// Silences the tank and gives it `mode`. Costs only what was pushed since the last clear.
    pub fn restart(&mut self, mode: VintageMode) {
        self.clear();
        self.mode = mode;
        self.tuned_for = None;
    }

    pub fn clear(&mut self) {
        let combs = &mut self.combs;
        combs.allpasses.iter_mut().for_each(Allpass::clear);
        combs.entrance.clear();
        combs.combs.iter_mut().for_each(DelayLine::clear);
        combs.entrance_state = 0.0;
        combs.comb_states = [0.0; COMBS];
        let taps = &mut self.taps;
        taps.line.clear();
        taps.entrance_state = 0.0;
        taps.loop_state = 0.0;
        self.tuned_for = None;
    }

    /// Retunes for a decay of `time_s` at an internal `rate`, if either changed.
    #[inline]
    pub fn tune(&mut self, time_s: f32, rate: f32) {
        if self.tuned_for == Some((time_s, rate)) {
            return;
        }
        let fresh = self.tuned_for.is_none();
        self.tuned_for = Some((time_s, rate));
        match self.mode {
            VintageMode::TapDelay => self.taps.tune(time_s, rate, fresh),
            mode => self.combs.tuning = CombTuning::new(comb_shape(mode), time_s, rate),
        }
    }

    /// One internal sample: the mono input in, the left and right outputs on the word's grid.
    #[inline]
    pub fn step(&mut self, input: f32, word: &Word) -> [f32; 2] {
        match self.mode {
            VintageMode::TapDelay => self.taps.step(input, word),
            _ => self.combs.step(input, word),
        }
    }
}

/// Room, Hall and Plate: allpasses, entrance, combs and taps.
struct CombNetwork {
    allpasses: [Allpass; ALLPASSES],
    entrance: DelayLine,
    entrance_state: f32,
    combs: [DelayLine; COMBS],
    comb_states: [f32; COMBS],
    tuning: CombTuning,
}

/// One shape's lengths in samples, gains and coefficients at one time and rate.
#[derive(Clone, Copy, Debug, Default)]
struct CombTuning {
    allpasses: [f32; ALLPASSES],
    entrance: f32,
    entrance_coefficient: f32,
    combs: [f32; COMBS],
    gains: [f32; COMBS],
    damping_coefficient: f32,
    /// (comb, delay in samples, sign) per output tap.
    left: [(usize, f32, f32); TAPS],
    right: [(usize, f32, f32); TAPS],
    level: f32,
}

impl CombTuning {
    fn new(shape: &CombShape, time_s: f32, rate: f32) -> Self {
        let samples = |ms: f32| ms * rate / 1000.0;
        let taps = |taps: &[super::modes::Tap; TAPS]| {
            taps.map(|tap| (tap.comb, samples(tap.ms), tap.sign))
        };
        Self {
            allpasses: shape.allpass_ms.map(samples),
            entrance: samples(shape.entrance_ms),
            entrance_coefficient: lowpass_coefficient(shape.entrance_hz, rate),
            combs: shape.comb_ms.map(samples),
            gains: shape.comb_ms.map(|ms| loop_gain(ms, time_s, 1000.0)),
            damping_coefficient: lowpass_coefficient(shape.damping_hz, rate),
            left: taps(&shape.left),
            right: taps(&shape.right),
            level: shape.level,
        }
    }
}

impl CombNetwork {
    #[inline]
    fn step(&mut self, input: f32, word: &Word) -> [f32; 2] {
        let t = &self.tuning;
        let quantize = |x| word.apply(x);
        let mut x = input;
        for (allpass, &length) in self.allpasses.iter_mut().zip(&t.allpasses) {
            x = allpass.process_with(x, length, ALLPASS_GAIN, quantize);
        }

        let entered = self.entrance.read(t.entrance);
        self.entrance.push(x);
        let state = self.entrance_state;
        self.entrance_state = word.apply(state + t.entrance_coefficient * (entered - state));

        for ((line, state), (&length, &gain)) in self
            .combs
            .iter_mut()
            .zip(&mut self.comb_states)
            .zip(t.combs.iter().zip(&t.gains))
        {
            let out = line.read(length);
            *state = word.apply(*state + t.damping_coefficient * (out - *state));
            line.push(word.apply(self.entrance_state + gain * *state));
        }

        let combs = &self.combs;
        let tap = |taps: &[(usize, f32, f32); TAPS]| {
            let sum: f32 = taps
                .iter()
                .map(|&(comb, delay, sign)| sign * combs[comb].read(delay))
                .sum();
            word.apply(t.level * sum)
        };
        [tap(&t.left), tap(&t.right)]
    }
}

/// Tap Delay: one loop with a low-pass in it; the left hears it half way round, the right at
/// the end.
struct TapLoop {
    line: DelayLine,
    entrance_state: f32,
    loop_state: f32,
    /// The loop's end, fed back and heard on the right.
    end: FadingTap,
    /// Half way round, heard on the left.
    middle: FadingTap,
    entrance_coefficient: f32,
    damping_coefficient: f32,
}

impl TapLoop {
    fn tune(&mut self, time_s: f32, rate: f32, snap: bool) {
        let length = tap_loop_ms(time_s) * rate / 1000.0;
        if snap {
            // Moves under two samples, such as a gliding rate, slide; jumps crossfade. Halving
            // is exact, so both taps always decide alike.
            let fade = LOOP_FADE_MS * rate / 1000.0;
            self.end = FadingTap::new(length, fade).sliding_below(2.0);
            self.middle = FadingTap::new(0.5 * length, fade).sliding_below(1.0);
        } else {
            self.end.set(length, false);
            self.middle.set(0.5 * length, false);
        }
        self.entrance_coefficient = lowpass_coefficient(TAP_ENTRANCE_HZ, rate);
        self.damping_coefficient = lowpass_coefficient(TAP_DAMPING_HZ, rate);
    }

    #[inline]
    fn step(&mut self, input: f32, word: &Word) -> [f32; 2] {
        let end = self.end.read(&self.line);
        let half = self.middle.read(&self.line);
        let entrance = self.entrance_state;
        self.entrance_state = word.apply(entrance + self.entrance_coefficient * (input - entrance));
        let looped = self.loop_state;
        self.loop_state = word.apply(looped + self.damping_coefficient * (end - looped));
        self.line
            .push(word.apply(self.entrance_state + TAP_FEEDBACK * self.loop_state));
        [word.apply(TAP_LEVEL * half), word.apply(TAP_LEVEL * end)]
    }
}

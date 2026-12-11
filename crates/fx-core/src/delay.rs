//! Tumeric Delay: a stereo echo with times in ms or in steps of a note value (sixteenths,
//! sixteenth triplets, 32nds or 64ths), filters in the feedback loop, ping-pong, and tape-like
//! wobble.
//!
//! Every echo passes the low- and high-cut, so repeats grow thinner as they go. At the outer
//! ends of their ranges the cuts are off and the echoes are exact copies; they fade in and out
//! there instead of switching. A new delay time crossfades from the old read position to the
//! new one instead of sliding there, so turning the time knob or a tempo change neither clicks
//! nor bends the pitch.

use std::ops::RangeInclusive;

use crate::cut::Cut;
use crate::delay_line::{DelayLine, MIN_DELAY};
use crate::effect::{StereoEffect, Transport, clamp, finite};
use crate::fading_tap::FadingTap;
use crate::gain::{MIX, dry_wet, repeats_to_fade};
use crate::random_walk::RandomWalk;
use crate::smoothing::Smoother;
use crate::svf::{Svf, SvfCoefficients};
use crate::tempo::{MAX_DELAY_SECONDS, NoteDivision, delay_samples, ms_to_samples};

/// Delay times when not synced.
pub const TIME_MS: RangeInclusive<f32> = 1.0..=2_000.0;
pub const FEEDBACK: RangeInclusive<f32> = 0.0..=0.99;
/// The feedback filters' ranges; each is off at its outer end.
pub const LOWCUT_HZ: RangeInclusive<f32> = 20.0..=20_000.0;
pub const HIGHCUT_HZ: RangeInclusive<f32> = 20.0..=20_000.0;
pub const WOBBLE: RangeInclusive<f32> = 0.0..=1.0;
/// How long a change of delay time crossfades.
const CROSSFADE_MS: f32 = 40.0;
/// Delay time swing at full wobble, either way.
const WOBBLE_DEPTH_MS: f32 = 3.0;
/// The wobble's wander: a new level every 150-450 ms, smoothed twice at 1.5 Hz, so it bends
/// like a worn tape transport.
const WOBBLE_HOLD_S: f32 = 0.15;
const WOBBLE_HOLD_SPREAD_S: f32 = 0.3;
const WOBBLE_SMOOTHING_HZ: f32 = 1.5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DelaySettings {
    /// Times in steps of a note value instead of ms.
    pub sync: bool,
    /// Left and right times in steps, when synced.
    pub steps: [u32; 2],
    /// The note value of one step: a sixteenth unless set finer or to triplets.
    pub step: NoteDivision,
    /// Left and right times in ms, when not synced.
    pub ms: [f32; 2],
    /// 0..0.99
    pub feedback: f32,
    /// Feedback crosses between the channels; the input enters on the left.
    pub pingpong: bool,
    /// High-pass cutoff in the feedback loop; off at the bottom of [`LOWCUT_HZ`].
    pub lowcut_hz: f32,
    /// Low-pass cutoff in the feedback loop; off at the top of [`HIGHCUT_HZ`].
    pub highcut_hz: f32,
    /// 0..1, slow random modulation of the delay time.
    pub wobble: f32,
    pub mix: f32,
}

impl Default for DelaySettings {
    fn default() -> Self {
        Self {
            sync: true,
            steps: [3, 3],
            step: NoteDivision::Sixteenth,
            ms: [250.0, 250.0],
            feedback: 0.4,
            pingpong: false,
            lowcut_hz: 20.0,
            highcut_hz: 20_000.0,
            wobble: 0.0,
            mix: 0.3,
        }
    }
}

pub struct Delay {
    sample_rate: f32,
    settings: DelaySettings,
    lines: [DelayLine; 2],
    taps: [FadingTap; 2],
    wobblers: [RandomWalk; 2],
    lowcut_filters: [Svf; 2],
    highcut_filters: [Svf; 2],
    cut_coefficients: [SvfCoefficients; 2],
    lowcut: Cut,
    highcut: Cut,
    feedback: Smoother,
    /// log2 of the cutoffs, so sweeps glide evenly in pitch.
    lowcut_octaves: Smoother,
    highcut_octaves: Smoother,
    wobble: Smoother,
    mix: Smoother,
    primed: bool,
}

impl Delay {
    fn delay_samples(&self, channel: usize, bpm: f32) -> f32 {
        let settings = &self.settings;
        let steps = settings.sync.then_some(settings.steps[channel]);
        let ms = clamp(settings.ms[channel], &TIME_MS);
        delay_samples(steps, settings.step, ms, bpm, self.sample_rate).max(MIN_DELAY)
    }

    fn update_cut_coefficients(&mut self) {
        let lowcut = self.lowcut_octaves.value().exp2();
        let highcut = self.highcut_octaves.value().exp2();
        self.cut_coefficients = [
            SvfCoefficients::butterworth(lowcut, self.sample_rate),
            SvfCoefficients::butterworth(highcut, self.sample_rate),
        ];
    }
}

impl StereoEffect for Delay {
    type Settings = DelaySettings;

    fn new(sample_rate: f32) -> Self {
        let defaults = DelaySettings::default();
        let smoother = |value| Smoother::new(value, sample_rate);
        let max_delay = max_delay_samples(sample_rate);
        let mut delay = Self {
            sample_rate,
            settings: defaults,
            lines: [DelayLine::new(max_delay), DelayLine::new(max_delay)],
            taps: [unset_tap(sample_rate); 2],
            wobblers: [wobbler(0x7A9E, sample_rate), wobbler(0x0D1E, sample_rate)],
            lowcut_filters: Default::default(),
            highcut_filters: Default::default(),
            cut_coefficients: [SvfCoefficients::new(1000.0, 1.0, sample_rate); 2],
            lowcut: Cut::lowcut(LOWCUT_HZ, sample_rate),
            highcut: Cut::highcut(HIGHCUT_HZ, sample_rate),
            feedback: smoother(defaults.feedback),
            lowcut_octaves: smoother(defaults.lowcut_hz.log2()),
            highcut_octaves: smoother(defaults.highcut_hz.log2()),
            wobble: smoother(defaults.wobble),
            mix: smoother(defaults.mix),
            primed: false,
        };
        delay.update_cut_coefficients();
        delay
    }

    fn reset(&mut self) {
        for line in &mut self.lines {
            line.clear();
        }
        self.taps = [unset_tap(self.sample_rate); 2];
        for filter in self
            .lowcut_filters
            .iter_mut()
            .chain(&mut self.highcut_filters)
        {
            filter.reset();
        }
        for wobbler in &mut self.wobblers {
            wobbler.reset();
        }
        self.primed = false;
    }

    fn set(&mut self, settings: &DelaySettings) {
        let snap = !self.primed;
        self.primed = true;
        self.settings = *settings;
        self.feedback.set(clamp(settings.feedback, &FEEDBACK), snap);
        let lowcut = clamp(settings.lowcut_hz, &LOWCUT_HZ);
        let highcut = clamp(settings.highcut_hz, &HIGHCUT_HZ);
        self.lowcut_octaves.set(lowcut.log2(), snap);
        self.highcut_octaves.set(highcut.log2(), snap);
        self.lowcut.set(lowcut, snap);
        self.highcut.set(highcut, snap);
        self.wobble.set(clamp(settings.wobble, &WOBBLE), snap);
        self.mix.set(clamp(settings.mix, &MIX), snap);
        if snap {
            self.update_cut_coefficients();
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], transport: &Transport) {
        for channel in 0..2 {
            let target = self.delay_samples(channel, transport.bpm);
            let unset = self.taps[channel].delay() == 0.0;
            self.taps[channel].set(target, unset);
        }
        let wobble_depth = ms_to_samples(WOBBLE_DEPTH_MS, self.sample_rate);
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let feedback = self.feedback.next();
            let wobble = self.wobble.next() * wobble_depth;
            let mix = self.mix.next();
            let lowcut = self.lowcut.next();
            let highcut = self.highcut.next();
            // Checked before stepping, so the glide's last step updates the filters too.
            let gliding = self.lowcut_octaves.is_moving() || self.highcut_octaves.is_moving();
            self.lowcut_octaves.next();
            self.highcut_octaves.next();
            if gliding {
                self.update_cut_coefficients();
            }

            let mut wet = [0.0; 2];
            for (channel, wet) in wet.iter_mut().enumerate() {
                let offset = wobble * self.wobblers[channel].next();
                let echo = self.taps[channel].read_offset(&self.lines[channel], offset);
                let thin = self.lowcut_filters[channel]
                    .process(echo, &self.cut_coefficients[0])
                    .high;
                let thinned = dry_wet(echo, thin, lowcut);
                let dark = self.highcut_filters[channel]
                    .process(thinned, &self.cut_coefficients[1])
                    .low;
                *wet = dry_wet(thinned, dark, highcut);
            }

            let (dry_l, dry_r) = (finite(*l), finite(*r));
            let (into_l, into_r) = if self.settings.pingpong {
                (0.5 * (dry_l + dry_r) + feedback * wet[1], feedback * wet[0])
            } else {
                (dry_l + feedback * wet[0], dry_r + feedback * wet[1])
            };
            self.lines[0].push(into_l);
            self.lines[1].push(into_r);
            *l = dry_wet(dry_l, wet[0], mix);
            *r = dry_wet(dry_r, wet[1], mix);
        }
    }

    fn tail_samples(&self) -> u32 {
        let longest = self.taps.iter().map(FadingTap::longest).fold(0.0, f32::max);
        let echoes = repeats_to_fade(self.feedback.value().max(self.feedback.target()));
        let margin = ms_to_samples(WOBBLE_DEPTH_MS + CROSSFADE_MS, self.sample_rate);
        ((longest + margin) * echoes).min(u32::MAX as f32) as u32
    }
}

fn max_delay_samples(sample_rate: f32) -> usize {
    let wobble = ms_to_samples(WOBBLE_DEPTH_MS, sample_rate);
    (MAX_DELAY_SECONDS * sample_rate + wobble).ceil() as usize + 4
}

/// A tap with no time yet: the first block sets one without a crossfade.
fn unset_tap(sample_rate: f32) -> FadingTap {
    FadingTap::new(0.0, ms_to_samples(CROSSFADE_MS, sample_rate))
}

fn wobbler(seed: u32, sample_rate: f32) -> RandomWalk {
    RandomWalk::new(
        seed,
        WOBBLE_HOLD_S,
        WOBBLE_HOLD_SPREAD_S,
        WOBBLE_SMOOTHING_HZ,
        sample_rate,
    )
}

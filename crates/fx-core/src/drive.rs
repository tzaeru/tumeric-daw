//! Tumeric Drive: input gain into a waveshaping curve, then a tilt tone control and output gain
//! on the driven signal, then the dry/wet mix.
//!
//! The shaping runs at 4× the sample rate (two half-band 2× stages), and each curve is
//! anti-aliased with its antiderivative, so even a high note driven hard stays clean. A DC
//! blocker follows the curve, as the tube and rectifier curves are asymmetric. The dry signal
//! is mixed in at the oversampled rate, so it passes the same filters as the wet one and the
//! mix never combs. The driven level is not compensated: `out_db` sets it, and leaves the dry
//! signal alone, so `mix` 0 is the input at its own level. A change of curve crossfades: the
//! old curve keeps running on a copy of the shaper state and fades out while the new one fades
//! in, so switching never clicks.

mod curve;
pub(crate) mod oversampling;

use std::ops::RangeInclusive;

pub use curve::Curve;
pub use curve::Shaper;
pub use oversampling::Decimator;
use oversampling::{DELAY, OVERSAMPLING, Oversampler, Pad};

use crate::effect::{StereoEffect, Transport, clamp, finite};
use crate::gain::{MIX, dry_wet};
use crate::one_pole::OnePole;
use crate::smoothing::{GainSmoother, Smoother};
use crate::tempo::ms_to_samples;

pub const DRIVE_DB: RangeInclusive<f32> = 0.0..=48.0;
/// −1 is dark, 0 flat, 1 bright.
pub const TONE: RangeInclusive<f32> = -1.0..=1.0;
pub const OUT_DB: RangeInclusive<f32> = -48.0..=12.0;

/// The tilt's pivot: `tone` cuts or boosts below it and does the opposite above it.
const TILT_PIVOT_HZ: f32 = 800.0;
/// Tilt at `tone` ±1, at each end of the spectrum.
const TILT_DB: f32 = 6.0;
const DC_BLOCK_HZ: f32 = 5.0;
/// How long a change of curve crossfades.
const CURVE_FADE_MS: f32 = 15.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DriveSettings {
    pub curve: Curve,
    /// Gain into the curve.
    pub drive_db: f32,
    pub tone: f32,
    /// Gain on the driven signal, before the mix; the dry signal keeps its level.
    pub out_db: f32,
    pub mix: f32,
}

impl Default for DriveSettings {
    fn default() -> Self {
        Self {
            curve: Curve::Soft,
            drive_db: 12.0,
            tone: 0.0,
            out_db: 0.0,
            mix: 1.0,
        }
    }
}

/// The controls for one sample, turned into factors.
#[derive(Clone, Copy)]
struct Gains {
    curve: Curve,
    /// The previous curve while it fades out, and its share of the shaped signal.
    outgoing: Option<(Curve, f32)>,
    drive: f32,
    tilt_low: f32,
    tilt_high: f32,
    out: f32,
    mix: f32,
}

#[derive(Clone, Copy)]
struct Channel {
    oversampler: Oversampler,
    shaper: Shaper,
    /// The previous curve's shaper during a crossfade.
    outgoing: Shaper,
    previous_dry: f32,
    dc_block: OnePole,
    tilt: OnePole,
    /// Makes the channel [`DELAY`] whole samples late, which the effect reports.
    pad: Pad,
}

impl Channel {
    fn new(sample_rate: f32) -> Self {
        let oversampled_rate = OVERSAMPLING * sample_rate;
        Self {
            oversampler: Oversampler::new(),
            shaper: Shaper::default(),
            outgoing: Shaper::default(),
            previous_dry: 0.0,
            dc_block: OnePole::new(DC_BLOCK_HZ, oversampled_rate),
            tilt: OnePole::new(TILT_PIVOT_HZ, oversampled_rate),
            pad: Pad::default(),
        }
    }

    fn process(&mut self, input: f32, gains: &Gains) -> f32 {
        self.oversampler.process(input, |x| {
            let driven = x * gains.drive;
            let mut shaped = self.shaper.process(gains.curve, driven);
            if let Some((curve, weight)) = gains.outgoing {
                let old = self.outgoing.process(curve, driven);
                shaped += (old - shaped) * weight;
            }
            let blocked = self.dc_block.highpass(shaped);
            let low = self.tilt.lowpass(blocked);
            let wet = low * gains.tilt_low + (blocked - low) * gains.tilt_high;

            // The shaper averages over one step, which delays by half a sample; so does this.
            let dry = 0.5 * (x + self.previous_dry);
            self.previous_dry = x;

            self.pad.process(dry_wet(dry, wet * gains.out, gains.mix))
        })
    }
}

/// Tumeric Drive for one stereo pair. Never allocates, locks or panics.
pub struct Drive {
    /// What the shapers play.
    curve: Curve,
    /// What the settings ask for; it waits while a crossfade runs.
    target: Curve,
    /// The previous curve while it fades out, and its share, falling from 1 to 0.
    outgoing: Option<(Curve, f32)>,
    fade_step: f32,
    drive: GainSmoother,
    /// How much the tone lifts the highs, and cuts the lows.
    tilt: GainSmoother,
    out: GainSmoother,
    mix: Smoother,
    primed: bool,
    channels: [Channel; 2],
    /// A channel at rest, to reset to: its half-band designs are too costly to redo on the
    /// audio thread.
    silent: Channel,
}

impl Drive {
    /// Starts fading from the current curve to the target, each shaper keeping its state.
    fn start_crossfade(&mut self) {
        for channel in &mut self.channels {
            channel.outgoing = channel.shaper;
        }
        self.outgoing = Some((self.curve, 1.0));
        self.curve = self.target;
    }

    fn next_gains(&mut self) -> Gains {
        let tilt_high = self.tilt.next();
        Gains {
            curve: self.curve,
            outgoing: self.outgoing,
            drive: self.drive.next(),
            tilt_low: 1.0 / tilt_high,
            tilt_high,
            out: self.out.next(),
            mix: self.mix.next(),
        }
    }
}

impl StereoEffect for Drive {
    type Settings = DriveSettings;

    fn new(sample_rate: f32) -> Self {
        let defaults = DriveSettings::default();
        let level = |db| GainSmoother::new(db, sample_rate);
        let silent = Channel::new(sample_rate);
        Self {
            curve: defaults.curve,
            target: defaults.curve,
            outgoing: None,
            fade_step: 1.0 / ms_to_samples(CURVE_FADE_MS, sample_rate).max(1.0),
            drive: level(defaults.drive_db),
            tilt: level(TILT_DB * defaults.tone),
            out: level(defaults.out_db),
            mix: Smoother::new(defaults.mix, sample_rate),
            primed: false,
            channels: [silent; 2],
            silent,
        }
    }

    fn reset(&mut self) {
        self.channels = [self.silent; 2];
        self.curve = self.target;
        self.outgoing = None;
        self.primed = false;
    }

    fn set(&mut self, settings: &DriveSettings) {
        let snap = !self.primed;
        self.primed = true;
        self.target = settings.curve;
        if snap {
            self.curve = self.target;
            self.outgoing = None;
        }
        self.drive.set(clamp(settings.drive_db, &DRIVE_DB), snap);
        self.tilt.set(TILT_DB * clamp(settings.tone, &TONE), snap);
        self.out.set(clamp(settings.out_db, &OUT_DB), snap);
        self.mix.set(clamp(settings.mix, &MIX), snap);
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _transport: &Transport) {
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            if self.outgoing.is_none() && self.curve != self.target {
                self.start_crossfade();
            }
            let gains = self.next_gains();
            for (sample, channel) in [l, r].into_iter().zip(&mut self.channels) {
                let input = finite(*sample);
                *sample = channel.process(input, &gains);
            }
            if let Some((_, weight)) = &mut self.outgoing {
                *weight -= self.fade_step;
                if *weight <= 0.0 {
                    self.outgoing = None;
                }
            }
        }
    }

    fn latency_samples(&self) -> u32 {
        DELAY as u32
    }
}

//! Tumeric Reverb: an algorithmic room built around an 8-line feedback delay network.
//!
//! Signal flow per channel: low-cut → predelay → allpass diffusion → the shared tank
//! ([`network`]) → stereo width → dry/wet mix. The diffused input is also heard directly, as
//! the early part of the room. `size` scales the tank's line lengths and the
//! diffusers together; `decay` sets the tank's loop gains so the tail falls 60 dB in that
//! many seconds; `damp` low-passes every line, so highs die sooner than lows.
//!
//! The tank's lengths and gains are recomputed every [`TICK`] frames and ramp linearly in
//! between, so knob moves glide instead of clicking. The predelay crossfades to a new time
//! rather than sliding, which would chirp what passes into the tank; it can follow the tempo,
//! so it is worked out each block, when the host's tempo is known.

mod diffuser;
mod network;

use std::ops::RangeInclusive;

use diffuser::{Diffuser, STAGES};
use network::{LINES, Network, Targets};

use crate::delay_line::DelayLine;
use crate::effect::{StereoEffect, Transport, clamp, finite};
use crate::fading_tap::FadingTap;
use crate::gain::{MIX, dry_wet, loop_gain};
use crate::ramp::Ramp;
use crate::smoothing::Smoother;
use crate::svf::{Svf, SvfCoefficients};
use crate::tempo::{DEFAULT_BPM, MAX_SYNCED_PREDELAY_MS, synced_predelay_ms};

pub const DECAY_S: RangeInclusive<f32> = 0.2..=20.0;
pub const SIZE: RangeInclusive<f32> = 0.0..=1.0;
pub const PREDELAY_MS: RangeInclusive<f32> = 0.0..=250.0;
pub const DAMP_HZ: RangeInclusive<f32> = 500.0..=20_000.0;
pub const LOWCUT_HZ: RangeInclusive<f32> = 20.0..=2_000.0;
pub const WIDTH: RangeInclusive<f32> = 0.0..=1.0;

/// Frames between updates of the tank.
pub const TICK: usize = 32;
/// A `size` change bends the pitch of everything in the tank, so it glides slower than the
/// other controls.
const SIZE_GLIDE_MS: f32 = 100.0;
/// Level of the diffused input in the wet signal: the early, dense part of the room, heard
/// before the tank's first echoes come back.
const EARLY_GAIN: f32 = 0.5;
/// A predelay change crossfades to the new delay over this long.
const PREDELAY_FADE_MS: f32 = 50.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReverbSettings {
    /// Seconds for the tail to fall 60 dB.
    pub decay_s: f32,
    pub size: f32,
    pub predelay_ms: f32,
    /// When set, the predelay in beats at the host tempo instead of `predelay_ms`.
    pub predelay_beats: Option<f64>,
    /// Corner of the low-pass in the tank.
    pub damp_hz: f32,
    /// High-pass on the reverb's input.
    pub lowcut_hz: f32,
    /// 0 is a mono tail, 1 the full stereo spread.
    pub width: f32,
    pub mix: f32,
}

impl Default for ReverbSettings {
    fn default() -> Self {
        Self {
            decay_s: 2.0,
            size: 0.5,
            predelay_ms: 10.0,
            predelay_beats: None,
            damp_hz: 6_000.0,
            lowcut_hz: 100.0,
            width: 1.0,
            mix: 0.25,
        }
    }
}

/// How much `size` stretches the tank's lines: from a small room to a hall.
fn line_scale(size: f32) -> f32 {
    0.3 + 1.4 * size
}

/// How much `size` stretches the diffusers: bigger rooms smear the onset more.
fn diffusion_scale(size: f32) -> f32 {
    0.4 + 1.2 * size
}

/// The controls, each gliding on its own. Frequencies and the decay glide in octaves.
struct Controls {
    decay_octaves: Smoother,
    size: Smoother,
    damp_octaves: Smoother,
    lowcut_octaves: Smoother,
    width: Smoother,
    mix: Smoother,
}

impl Controls {
    fn new(settings: &ReverbSettings, sample_rate: f32) -> Self {
        let smoother = |value| Smoother::new(value, sample_rate);
        Self {
            decay_octaves: smoother(settings.decay_s.log2()),
            size: smoother(settings.size).with_time(SIZE_GLIDE_MS, sample_rate),
            damp_octaves: smoother(settings.damp_hz.log2()),
            lowcut_octaves: smoother(settings.lowcut_hz.log2()),
            width: smoother(settings.width),
            mix: smoother(settings.mix),
        }
    }

    fn set(&mut self, settings: &ReverbSettings, snap: bool) {
        self.decay_octaves
            .set(clamp(settings.decay_s, &DECAY_S).log2(), snap);
        self.size.set(clamp(settings.size, &SIZE), snap);
        self.damp_octaves
            .set(clamp(settings.damp_hz, &DAMP_HZ).log2(), snap);
        self.lowcut_octaves
            .set(clamp(settings.lowcut_hz, &LOWCUT_HZ).log2(), snap);
        self.width.set(clamp(settings.width, &WIDTH), snap);
        self.mix.set(clamp(settings.mix, &MIX), snap);
    }

    /// Advances the controls the tank reads only once per tick.
    fn advance_slow(&mut self) {
        for smoother in [
            &mut self.decay_octaves,
            &mut self.size,
            &mut self.damp_octaves,
            &mut self.lowcut_octaves,
        ] {
            smoother.next();
        }
    }
}

/// Tumeric Reverb for one stereo pair. Making one allocates its delay lines; processing never
/// allocates, locks or panics.
pub struct Reverb {
    sample_rate: f32,
    settings: ReverbSettings,
    controls: Controls,
    primed: bool,
    /// The next block jumps to its predelay instead of crossfading.
    snap_predelay: bool,
    /// The host's tempo as of the last block.
    bpm: f32,
    frames_to_tick: usize,
    lowcut: [Svf; 2],
    lowcut_coefficients: SvfCoefficients,
    predelay: [DelayLine; 2],
    predelay_taps: [FadingTap; 2],
    diffusers: [Diffuser; 2],
    diffuser_lengths: [[Ramp; STAGES]; 2],
    network: Network,
}

impl Reverb {
    /// Updates the tank and the input filter from the controls, ramping over the next tick.
    fn tick(&mut self, snap: bool) {
        let rate = self.sample_rate;
        let frames_per_ms = rate / 1000.0;
        let size = self.controls.size.value();
        let decay_s = self.controls.decay_octaves.value().exp2();

        let wobble = self.network.advance_wobble(TICK as f32 / rate);
        let scale = line_scale(size);
        let lengths: [f32; LINES] =
            std::array::from_fn(|i| network::LENGTHS_MS[i] * scale * frames_per_ms);
        let targets = Targets {
            delays: std::array::from_fn(|i| lengths[i] + wobble[i] * frames_per_ms),
            gains: std::array::from_fn(|i| loop_gain(lengths[i], decay_s, rate)),
            damp_hz: self.controls.damp_octaves.value().exp2(),
            sample_rate: rate,
        };
        self.network.retarget(&targets, TICK, snap);

        let scale = diffusion_scale(size);
        for (ramps, lengths_ms) in self.diffuser_lengths.iter_mut().zip(&diffuser::LENGTHS_MS) {
            for (ramp, ms) in ramps.iter_mut().zip(lengths_ms) {
                ramp.retarget(ms * scale * frames_per_ms, TICK, snap);
            }
        }

        let lowcut_hz = self.controls.lowcut_octaves.value().exp2();
        self.lowcut_coefficients = SvfCoefficients::butterworth(lowcut_hz, rate);
    }
}

impl StereoEffect for Reverb {
    type Settings = ReverbSettings;

    fn new(sample_rate: f32) -> Self {
        let frames = |ms: f32| (ms * sample_rate / 1000.0).ceil() as usize + 2;
        let longest_diffuser = diffuser::LENGTHS_MS
            .iter()
            .flatten()
            .fold(0.0f32, |max, &ms| max.max(ms));
        let longest_line = network::LENGTHS_MS
            .iter()
            .fold(0.0f32, |max, &ms| max.max(ms));
        let settings = ReverbSettings::default();
        Self {
            sample_rate,
            settings,
            controls: Controls::new(&settings, sample_rate),
            primed: false,
            snap_predelay: true,
            bpm: DEFAULT_BPM,
            frames_to_tick: 0,
            lowcut: [Svf::default(); 2],
            lowcut_coefficients: SvfCoefficients::butterworth(settings.lowcut_hz, sample_rate),
            predelay: std::array::from_fn(|_| {
                DelayLine::new(frames(PREDELAY_MS.end().max(MAX_SYNCED_PREDELAY_MS)))
            }),
            predelay_taps: [FadingTap::new(
                settings.predelay_ms * sample_rate / 1000.0,
                PREDELAY_FADE_MS * sample_rate / 1000.0,
            ); 2],
            diffusers: std::array::from_fn(|_| {
                Diffuser::new(frames(longest_diffuser * diffusion_scale(*SIZE.end())))
            }),
            diffuser_lengths: Default::default(),
            network: Network::new(frames(
                longest_line * line_scale(*SIZE.end()) + network::WOBBLE_MS,
            )),
        }
    }

    fn reset(&mut self) {
        self.primed = false;
        self.frames_to_tick = 0;
        self.lowcut = [Svf::default(); 2];
        for line in &mut self.predelay {
            line.clear();
        }
        for diffuser in &mut self.diffusers {
            diffuser.clear();
        }
        self.network.clear();
    }

    fn set(&mut self, settings: &ReverbSettings) {
        let snap = !self.primed;
        self.primed = true;
        self.settings = *settings;
        self.controls.set(settings, snap);
        self.snap_predelay |= snap;
        if snap {
            self.tick(true);
            self.frames_to_tick = TICK;
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], transport: &Transport) {
        self.bpm = transport.bpm;
        let frames_per_ms = self.sample_rate / 1000.0;
        let predelay = predelay_ms(&self.settings, self.bpm) * frames_per_ms;
        for tap in &mut self.predelay_taps {
            tap.set(predelay, self.snap_predelay);
        }
        self.snap_predelay = false;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            self.controls.advance_slow();
            if self.frames_to_tick == 0 {
                self.tick(false);
                self.frames_to_tick = TICK;
            }
            self.frames_to_tick -= 1;

            let dry = [finite(*l), finite(*r)];
            let mut tank_input = [0.0; 2];
            for (channel, input) in tank_input.iter_mut().enumerate() {
                let filtered = self.lowcut[channel]
                    .process(dry[channel], &self.lowcut_coefficients)
                    .high;
                let line = &mut self.predelay[channel];
                let delayed = self.predelay_taps[channel].read(line);
                line.push(filtered);
                let lengths = self.diffuser_lengths[channel].each_mut().map(Ramp::advance);
                *input = self.diffusers[channel].process(delayed, &lengths);
            }
            let [tank_l, tank_r] = self.network.process(tank_input);
            let wet_l = tank_l + EARLY_GAIN * tank_input[0];
            let wet_r = tank_r + EARLY_GAIN * tank_input[1];

            let width = self.controls.width.next();
            let mix = self.controls.mix.next();
            let mid = 0.5 * (wet_l + wet_r);
            let side = 0.5 * (wet_l - wet_r) * width;
            *l = dry_wet(dry[0], mid + side, mix);
            *r = dry_wet(dry[1], mid - side, mix);
        }
    }

    /// Until a tail started now has fallen about 90 dB.
    fn tail_samples(&self) -> u32 {
        let predelay_s = predelay_ms(&self.settings, self.bpm) / 1000.0;
        let decay_s = clamp(self.settings.decay_s, &DECAY_S);
        let seconds = predelay_s + 0.05 + 1.5 * decay_s;
        (seconds * self.sample_rate).ceil() as u32
    }
}

/// The predelay `settings` ask for at `bpm`, in ms.
fn predelay_ms(settings: &ReverbSettings, bpm: f32) -> f32 {
    match settings.predelay_beats {
        Some(beats) => synced_predelay_ms(beats, bpm),
        None => clamp(settings.predelay_ms, &PREDELAY_MS),
    }
}

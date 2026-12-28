//! Tumeric Ambience: a warm, wistful reverb that cuts the highs and smoothly reverbs the mids.
//!
//! Signal flow per channel: low cut and high cut (24 dB/octave), so the tail is made of the mids
//! → four allpass diffusers → the bloom line, read by four taps per tank line spread over the
//! bloom time ([`bloom`]) → a 16-line feedback delay network ([`network`]) whose lengths drift
//! slowly at random and whose loops darken the highs (`warmth`) → width → mix.
//!
//! There is no early, direct part: the wet sound is the tank alone, swelling in.
//!
//! The tank's lengths and gains are recomputed every [`TICK`] frames and ramp linearly in
//! between, so knob moves glide instead of clicking. The bloom taps crossfade to new positions
//! rather than sliding; they are placed each block, when the host's tempo is known, as the
//! predelay can follow it. There are two tanks. Size glides while it stays within [`SLIDE_OCTAVES`]
//! of where the tank started; beyond that the other tank starts afresh at the new size and takes
//! the input, while the old one rings out ([`RingOut`]) instead of the whole tail bending in
//! pitch.

mod bloom;
mod network;

use std::ops::RangeInclusive;

use bloom::TAPS;
use network::{LINES, Network, Targets};

use crate::allpass::Allpass;
use crate::delay_line::DelayLine;
use crate::effect::{StereoEffect, Transport, clamp, finite};
use crate::fading_tap::FadingTap;
use crate::gain::{MIX, dry_wet, loop_gain};
use crate::random_walk::RandomWalk;
use crate::ring_out::{RingOut, equal_power};
use crate::smoothing::Smoother;
use crate::svf::{FilterMode, MultiCoefficients, MultiFilter, Slope};
use crate::tempo::{DEFAULT_BPM, MAX_SYNCED_PREDELAY_MS, synced_predelay_ms};

pub const SIZE: RangeInclusive<f32> = 0.0..=1.0;
pub const DECAY_S: RangeInclusive<f32> = 1.0..=30.0;
pub const WARMTH: RangeInclusive<f32> = 0.0..=1.0;
pub const HIGHCUT_HZ: RangeInclusive<f32> = 1_500.0..=12_000.0;
pub const LOWCUT_HZ: RangeInclusive<f32> = 50.0..=800.0;
pub const BLOOM_MS: RangeInclusive<f32> = 0.0..=2_000.0;
pub const DRIFT: RangeInclusive<f32> = 0.0..=1.0;
pub const PREDELAY_MS: RangeInclusive<f32> = 0.0..=250.0;
pub const WIDTH: RangeInclusive<f32> = 0.0..=1.0;

/// Frames between updates of the tank.
pub const TICK: usize = 32;
/// How far Drift at 100% moves each line, in ms either way at most.
pub const DRIFT_MS: f32 = 2.0;
/// Each line's drift: a new random level every 0.6–1.8 s, smoothed twice at 0.35 Hz.
const DRIFT_HOLD_S: f32 = 0.6;
const DRIFT_HOLD_SPREAD_S: f32 = 1.2;
const DRIFT_SMOOTHING_HZ: f32 = 0.35;
/// Size glides while it stays within this many octaves of line length (a semitone, 6%) of where
/// the tank started, bending the tail's pitch by at most as much; beyond, the tanks switch.
pub const SLIDE_OCTAVES: f32 = 1.0 / 12.0;
/// A small size change glides over this long.
const SIZE_GLIDE_MS: f32 = 300.0;
/// The cuts glide this slowly: a 24 dB/octave corner swept past a note in 20 ms swings its
/// phase by half a cycle, a brief pitch blip the tank would ring with.
const CUT_GLIDE_MS: f32 = 100.0;
/// After a switch the input moves from the old tank to the new one over this long, at equal
/// power: starting or stopping a line's input mid-waveform would come round as a click.
const HANDOVER_MS: f32 = 10.0;
/// Bloom and Predelay changes crossfade each tap to its new position over this long.
const TAP_FADE_MS: f32 = 50.0;

/// Allpass lengths in ms per channel; the channels differ a little so the tank receives
/// decorrelated bursts. They do not follow Size: sliding a recirculating allpass bends the
/// pitch of everything passing, which then beats against what passed before.
const DIFFUSER_MS: [[f32; DIFFUSERS]; 2] = [[4.71, 6.83, 10.37, 15.29], [5.17, 7.39, 9.71, 14.63]];
const DIFFUSER_GAINS: [f32; DIFFUSERS] = [0.7, 0.7, 0.65, 0.6];
const DIFFUSERS: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AmbienceSettings {
    pub size: f32,
    /// Seconds for the mids of the tail to fall 60 dB.
    pub decay_s: f32,
    /// How much sooner the highs of the tail die than the mids: 0 is evenly, 1 six times sooner.
    pub warmth: f32,
    /// Low-pass on the reverb's input.
    pub highcut_hz: f32,
    /// High-pass on the reverb's input.
    pub lowcut_hz: f32,
    /// How long the wet sound takes to swell in.
    pub bloom_ms: f32,
    /// How far the tank's lengths wander, 0..1.
    pub drift: f32,
    pub predelay_ms: f32,
    /// When set, the predelay in beats at the host tempo instead of `predelay_ms`.
    pub predelay_beats: Option<f64>,
    /// 0 is a mono tail, 1 the full stereo spread.
    pub width: f32,
    pub mix: f32,
}

impl Default for AmbienceSettings {
    fn default() -> Self {
        Self {
            size: 0.6,
            decay_s: 4.5,
            warmth: 0.5,
            highcut_hz: 4_000.0,
            lowcut_hz: 180.0,
            bloom_ms: 400.0,
            drift: 0.5,
            predelay_ms: 20.0,
            predelay_beats: None,
            width: 1.0,
            mix: 0.3,
        }
    }
}

/// How much `size` stretches the tank's lines: from a large room to a cathedral.
pub fn line_scale(size: f32) -> f32 {
    0.6 + 1.0 * size
}

/// The high decay as a fraction of the low one, for `warmth`.
pub fn high_decay_ratio(warmth: f32) -> f32 {
    1.0 / (1.0 + 5.0 * warmth)
}

/// The controls, each gliding on its own. Frequencies and the decay glide in octaves.
struct Controls {
    decay_octaves: Smoother,
    warmth: Smoother,
    highcut_octaves: Smoother,
    lowcut_octaves: Smoother,
    drift: Smoother,
    width: Smoother,
    mix: Smoother,
}

impl Controls {
    fn new(settings: &AmbienceSettings, sample_rate: f32) -> Self {
        let smoother = |value| Smoother::new(value, sample_rate);
        Self {
            decay_octaves: smoother(settings.decay_s.log2()),
            warmth: smoother(settings.warmth),
            highcut_octaves: smoother(settings.highcut_hz.log2())
                .with_time(CUT_GLIDE_MS, sample_rate),
            lowcut_octaves: smoother(settings.lowcut_hz.log2())
                .with_time(CUT_GLIDE_MS, sample_rate),
            drift: smoother(settings.drift),
            width: smoother(settings.width),
            mix: smoother(settings.mix),
        }
    }

    fn set(&mut self, settings: &AmbienceSettings, snap: bool) {
        self.decay_octaves
            .set(clamp(settings.decay_s, &DECAY_S).log2(), snap);
        self.warmth.set(clamp(settings.warmth, &WARMTH), snap);
        self.highcut_octaves
            .set(clamp(settings.highcut_hz, &HIGHCUT_HZ).log2(), snap);
        self.lowcut_octaves
            .set(clamp(settings.lowcut_hz, &LOWCUT_HZ).log2(), snap);
        self.drift.set(clamp(settings.drift, &DRIFT), snap);
        self.width.set(clamp(settings.width, &WIDTH), snap);
        self.mix.set(clamp(settings.mix, &MIX), snap);
    }

    /// Advances the controls the tank reads only once per tick, and the cuts; tells whether
    /// the cuts moved, as their filters follow every sample.
    fn advance_slow(&mut self) -> bool {
        let cuts_moving = self.highcut_octaves.is_moving() || self.lowcut_octaves.is_moving();
        for smoother in [
            &mut self.decay_octaves,
            &mut self.warmth,
            &mut self.highcut_octaves,
            &mut self.lowcut_octaves,
            &mut self.drift,
        ] {
            smoother.next();
        }
        cuts_moving
    }
}

/// One tank and the line scale it runs at.
struct Tank {
    network: Network,
    scale_octaves: Smoother,
    /// The scale it started at, in octaves: it glides only within [`SLIDE_OCTAVES`] of this.
    start_octaves: f32,
    /// Started afresh: its next update jumps instead of ramping.
    fresh: bool,
}

/// The two tanks and the switch between them.
struct Tanks {
    tanks: [Tank; 2],
    active: usize,
    wanted_scale: f32,
    /// The old tank's fade while it rings out.
    ring_out: RingOut,
    /// The new tank's share of the input, rising to 1 after a switch; the old one gets the rest.
    handover: f32,
    handover_step: f32,
}

impl Tanks {
    /// Glides the active tank to a scale near the one it started at; for a distant scale starts
    /// the other tank there and rings the active one out, once any running ring-out is done.
    /// Waiting keeps slow Size automation from cutting a ringing tail short.
    fn follow(&mut self, decay_s: f32) {
        let target = self.wanted_scale.log2();
        let active = &mut self.tanks[self.active];
        if (target - active.start_octaves).abs() <= SLIDE_OCTAVES {
            active.scale_octaves.set_target(target);
            return;
        }
        if self.ring_out.is_running() {
            return;
        }
        self.active ^= 1;
        let fresh = &mut self.tanks[self.active];
        fresh.network.clear();
        fresh.scale_octaves.snap(target);
        fresh.start_octaves = target;
        fresh.fresh = true;
        self.ring_out.start(RingOut::seconds_for(decay_s));
        self.handover = 0.0;
    }
}

/// The input filters of one channel.
#[derive(Clone, Copy, Debug, Default)]
struct BandLimit {
    lowcut: MultiFilter,
    highcut: MultiFilter,
}

/// Tumeric Ambience for one stereo pair. Making one allocates its lines; processing never
/// allocates, locks or panics.
pub struct Ambience {
    sample_rate: f32,
    settings: AmbienceSettings,
    controls: Controls,
    primed: bool,
    /// The next block jumps its taps into place instead of crossfading.
    snap_taps: bool,
    /// The host's tempo as of the last block.
    bpm: f32,
    frames_to_tick: usize,
    band_limits: [BandLimit; 2],
    lowcut_coefficients: MultiCoefficients,
    highcut_coefficients: MultiCoefficients,
    diffusers: [[Allpass; DIFFUSERS]; 2],
    /// In samples.
    diffuser_lengths: [[f32; DIFFUSERS]; 2],
    /// Predelay and bloom: the diffused input of each channel.
    bloom_lines: [DelayLine; 2],
    taps: [FadingTap; TAPS],
    tap_gains: [f32; TAPS],
    drifts: [RandomWalk; LINES],
    tanks: Tanks,
}

impl Ambience {
    /// Updates the tanks, the diffusers and the input filters from the controls, ramping over the
    /// next tick.
    fn tick(&mut self, snap: bool) {
        let rate = self.sample_rate;
        let frames_per_ms = rate / 1000.0;
        let controls = &self.controls;
        let decay_s = controls.decay_octaves.value().exp2();
        let high_decay_s = decay_s * high_decay_ratio(controls.warmth.value());
        let drift_ms = controls.drift.value() * DRIFT_MS;
        let wander: [f32; LINES] = std::array::from_fn(|i| self.drifts[i].next());

        self.tanks.follow(decay_s);
        let tanks = &mut self.tanks;
        let ringing = tanks.ring_out.is_running();
        for (index, tank) in tanks.tanks.iter_mut().enumerate() {
            if index != tanks.active && !ringing {
                continue;
            }
            let scale = tank.scale_octaves.value().exp2();
            let lengths: [f32; LINES] =
                std::array::from_fn(|i| network::LENGTHS_MS[i] * scale * frames_per_ms);
            let targets = Targets {
                delays: std::array::from_fn(|i| lengths[i] + wander[i] * drift_ms * frames_per_ms),
                low_gains: lengths.map(|frames| loop_gain(frames, decay_s, rate)),
                high_gains: lengths.map(|frames| loop_gain(frames, high_decay_s, rate)),
            };
            tank.network.retarget(&targets, TICK, snap || tank.fresh);
            tank.fresh = false;
        }

        if snap {
            self.update_cuts();
        }
    }

    /// Spreads the bloom taps from the predelay on, for the host's tempo.
    fn place_taps(&mut self, bpm: f32) {
        self.bpm = bpm;
        let settings = &self.settings;
        let predelay_ms = predelay_ms(settings, bpm);
        let bloom_ms = clamp(settings.bloom_ms, &BLOOM_MS);
        let frames_per_ms = self.sample_rate / 1000.0;
        for (tap, position) in self.taps.iter_mut().zip(bloom::positions()) {
            tap.set(
                (predelay_ms + bloom_ms * position) * frames_per_ms,
                self.snap_taps,
            );
        }
        self.snap_taps = false;
    }

    /// The input filters for the cuts' current values.
    fn update_cuts(&mut self) {
        let filter = |mode, octaves: f32| {
            MultiCoefficients::new(mode, Slope::Db24, octaves.exp2(), 0.0, self.sample_rate)
        };
        self.lowcut_coefficients =
            filter(FilterMode::HighPass, self.controls.lowcut_octaves.value());
        self.highcut_coefficients =
            filter(FilterMode::LowPass, self.controls.highcut_octaves.value());
    }
}

impl StereoEffect for Ambience {
    type Settings = AmbienceSettings;

    fn new(sample_rate: f32) -> Self {
        let frames = |ms: f32| (ms * sample_rate / 1000.0).ceil() as usize + 4;
        let tick_rate = sample_rate / TICK as f32;
        let settings = AmbienceSettings::default();
        let longest_diffuser = DIFFUSER_MS
            .iter()
            .flatten()
            .fold(0.0f32, |m, &ms| m.max(ms));
        let longest_line = network::LENGTHS_MS.iter().fold(0.0f32, |m, &ms| m.max(ms));
        let filter = |mode, hz| MultiCoefficients::new(mode, Slope::Db24, hz, 0.0, sample_rate);
        let scale = line_scale(settings.size);
        let tank = || Tank {
            network: Network::new(
                frames(longest_line * line_scale(*SIZE.end()) + DRIFT_MS),
                sample_rate,
            ),
            scale_octaves: Smoother::new(scale.log2(), sample_rate)
                .with_time(SIZE_GLIDE_MS, sample_rate),
            start_octaves: scale.log2(),
            fresh: true,
        };
        let tap_fade = TAP_FADE_MS * sample_rate / 1000.0;
        Self {
            sample_rate,
            settings,
            controls: Controls::new(&settings, sample_rate),
            primed: false,
            snap_taps: true,
            bpm: DEFAULT_BPM,
            frames_to_tick: 0,
            band_limits: [BandLimit::default(); 2],
            lowcut_coefficients: filter(FilterMode::HighPass, settings.lowcut_hz),
            highcut_coefficients: filter(FilterMode::LowPass, settings.highcut_hz),
            diffusers: std::array::from_fn(|_| {
                std::array::from_fn(|_| Allpass::new(frames(longest_diffuser)))
            }),
            diffuser_lengths: DIFFUSER_MS
                .map(|lengths| lengths.map(|ms| ms * sample_rate / 1000.0)),
            bloom_lines: std::array::from_fn(|_| {
                DelayLine::new(frames(
                    PREDELAY_MS.end().max(MAX_SYNCED_PREDELAY_MS) + BLOOM_MS.end(),
                ))
            }),
            taps: [FadingTap::new(0.0, tap_fade); TAPS],
            tap_gains: bloom::gains(),
            drifts: std::array::from_fn(|i| {
                RandomWalk::new(
                    0x5EED + 7919 * i as u32,
                    DRIFT_HOLD_S,
                    DRIFT_HOLD_SPREAD_S,
                    DRIFT_SMOOTHING_HZ,
                    tick_rate,
                )
            }),
            tanks: Tanks {
                tanks: [tank(), tank()],
                active: 0,
                wanted_scale: scale,
                ring_out: RingOut::new(sample_rate),
                handover: 1.0,
                handover_step: 1.0 / (HANDOVER_MS * sample_rate / 1000.0),
            },
        }
    }

    fn reset(&mut self) {
        self.primed = false;
        self.frames_to_tick = 0;
        self.band_limits = [BandLimit::default(); 2];
        for allpass in self.diffusers.iter_mut().flatten() {
            allpass.clear();
        }
        for line in &mut self.bloom_lines {
            line.clear();
        }
        for drift in &mut self.drifts {
            drift.reset();
        }
        for tank in &mut self.tanks.tanks {
            tank.network.clear();
        }
        self.tanks.ring_out.stop();
        self.tanks.handover = 1.0;
    }

    fn set(&mut self, settings: &AmbienceSettings) {
        let snap = !self.primed;
        self.primed = true;
        self.settings = *settings;
        self.controls.set(settings, snap);
        self.snap_taps |= snap;

        let tanks = &mut self.tanks;
        tanks.wanted_scale = line_scale(clamp(settings.size, &SIZE));
        if snap {
            let active = &mut tanks.tanks[tanks.active];
            let start = tanks.wanted_scale.log2();
            active.scale_octaves.snap(start);
            active.start_octaves = start;
            active.fresh = true;
            tanks.ring_out.stop();
            tanks.handover = 1.0;
            self.tick(true);
            self.frames_to_tick = TICK;
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], transport: &Transport) {
        self.place_taps(transport.bpm);
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            if self.controls.advance_slow() {
                // A 24 dB/octave filter stepping its corner every tick would rattle as it sweeps.
                self.update_cuts();
            }
            for tank in &mut self.tanks.tanks {
                tank.scale_octaves.next();
            }
            if self.frames_to_tick == 0 {
                self.tick(false);
                self.frames_to_tick = TICK;
            }
            self.frames_to_tick -= 1;

            let lines = &self.bloom_lines;
            let mut input = [0.0; LINES];
            for (tap, (fading, gain)) in self.taps.iter_mut().zip(&self.tap_gains).enumerate() {
                let line = bloom::line_of(tap);
                input[line] += gain * fading.read_whole(&lines[line % 2]);
            }
            let tanks = &mut self.tanks;
            let (new, old) = match tanks.handover < 1.0 {
                true => equal_power(tanks.handover),
                false => (1.0, 0.0),
            };
            tanks.handover = (tanks.handover + tanks.handover_step).min(1.0);
            let fed = input.map(|x| x * new);
            let [mut wet_l, mut wet_r] = tanks.tanks[tanks.active].network.process(&fed);
            if tanks.ring_out.is_running() {
                // The old tank's tail plus the new tank's build-up is the sound of one tank:
                // the new one starts at full level and the old one only fades at the end.
                let gain = tanks.ring_out.next();
                let rest = input.map(|x| x * old);
                let [l, r] = tanks.tanks[tanks.active ^ 1].network.process(&rest);
                wet_l += gain * l;
                wet_r += gain * r;
            }

            let dry = [finite(*l), finite(*r)];
            let channels = self
                .band_limits
                .iter_mut()
                .zip(&mut self.diffusers)
                .zip(&self.diffuser_lengths)
                .zip(&mut self.bloom_lines)
                .zip(dry);
            for ((((band, diffusers), lengths), line), input) in channels {
                let thinned = band.lowcut.process(input, &self.lowcut_coefficients);
                let mut x = band.highcut.process(thinned, &self.highcut_coefficients);
                for ((allpass, &length), gain) in
                    diffusers.iter_mut().zip(lengths).zip(DIFFUSER_GAINS)
                {
                    x = allpass.process(x, length, gain);
                }
                line.push(x);
            }

            let width = self.controls.width.next();
            let mix = self.controls.mix.next();
            let mid = 0.5 * (wet_l + wet_r);
            let side = 0.5 * (wet_l - wet_r) * width;
            *l = dry_wet(dry[0], mid + side, mix);
            *r = dry_wet(dry[1], mid - side, mix);
        }
    }

    /// Until a tail started now has fallen about 90 dB in the mids.
    fn tail_samples(&self) -> u32 {
        let s = &self.settings;
        let predelay_s = predelay_ms(s, self.bpm) / 1000.0;
        let bloom_s = clamp(s.bloom_ms, &BLOOM_MS) / 1000.0;
        let decay_s = clamp(s.decay_s, &DECAY_S);
        let seconds = predelay_s + bloom_s + 0.2 + 1.5 * decay_s;
        (seconds * self.sample_rate).ceil() as u32
    }
}

/// The predelay `settings` ask for at `bpm`, in ms.
fn predelay_ms(settings: &AmbienceSettings, bpm: f32) -> f32 {
    match settings.predelay_beats {
        Some(beats) => synced_predelay_ms(beats, bpm),
        None => clamp(settings.predelay_ms, &PREDELAY_MS),
    }
}

//! Tumeric Chorus: up to three modulated delay voices per channel.
//!
//! Each voice reads the channel's delay line at the base delay plus a sine sweep. Voices sit a
//! third of a cycle apart, so three of them give a thick ensemble; `spread` offsets the right
//! channel's sweep for width. With `mix` at 1 only the moving copies remain: vibrato. The sweep
//! runs in Hz or synced to the song, as the Filter's LFO.
//!
//! Each of n voices sounds at n^(-3/4). Bass reaches every voice in phase and adds up in
//! amplitude (voices at 1/n would hold its level); broadband content adds up in power (1/sqrt(n)
//! would hold it). The gain sits halfway between the two in dB, so going from one voice to three
//! moves either kind by under 2.5 dB, bass up and broadband down. The feedback takes the voices'
//! plain average, so it can never exceed unity.

use std::ops::RangeInclusive;

use crate::delay_line::DelayLine;
use crate::effect::{StereoEffect, Transport, clamp, finite};
use crate::gain::{MIX, dry_wet, repeats_to_fade};
use crate::lfo::{Lfo, LfoRate, LfoWave};
use crate::smoothing::Smoother;
use crate::tempo::ms_to_samples;

pub const MAX_VOICES: usize = 3;
/// How far the delay sweeps at full depth, above the base delay.
pub const SWING_MS: f32 = 5.0;
pub const MAX_BASE_DELAY_MS: f32 = 40.0;
pub const RATE_HZ: RangeInclusive<f32> = 0.01..=10.0;
pub const DEPTH: RangeInclusive<f32> = 0.0..=1.0;
pub const DELAY_MS: RangeInclusive<f32> = 1.0..=MAX_BASE_DELAY_MS;
pub const FEEDBACK: RangeInclusive<f32> = -0.95..=0.95;
pub const SPREAD: RangeInclusive<f32> = 0.0..=1.0;
/// How the voices' level follows their count: each sounds at n^-VOICE_LAW.
const VOICE_LAW: f32 = 0.75;
/// Base delay changes glide this long; quicker would bend the pitch too far.
const DELAY_SMOOTHING_MS: f32 = 60.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChorusSettings {
    /// 1..=3 voices per channel.
    pub voices: u32,
    pub rate: LfoRate,
    /// 0..1, the sweep as a fraction of [`SWING_MS`].
    pub depth: f32,
    pub delay_ms: f32,
    /// -0.95..0.95, from the voices back into the delay line.
    pub feedback: f32,
    /// 0..1: right-channel sweep offset, 1 is half a cycle.
    pub spread: f32,
    pub mix: f32,
}

impl Default for ChorusSettings {
    fn default() -> Self {
        Self {
            voices: 1,
            rate: LfoRate::Hz(0.8),
            depth: 0.5,
            delay_ms: 8.0,
            feedback: 0.0,
            spread: 1.0,
            mix: 0.5,
        }
    }
}

pub struct Chorus {
    sample_rate: f32,
    rate: LfoRate,
    lines: [DelayLine; 2],
    lfo: Lfo,
    /// Each voice's share of the average; voices fade in and out instead of switching.
    voice_gains: [Smoother; MAX_VOICES],
    /// The average times n^(1 - VOICE_LAW): each voice at n^-VOICE_LAW.
    wet_level: Smoother,
    depth: Smoother,
    delay_ms: Smoother,
    feedback: Smoother,
    spread: Smoother,
    mix: Smoother,
    primed: bool,
}

impl StereoEffect for Chorus {
    type Settings = ChorusSettings;

    fn new(sample_rate: f32) -> Self {
        let defaults = ChorusSettings::default();
        let smoother = |value| Smoother::new(value, sample_rate);
        let longest = ms_to_samples(MAX_BASE_DELAY_MS + SWING_MS, sample_rate).ceil() as usize + 4;
        Self {
            sample_rate,
            rate: defaults.rate,
            lines: [DelayLine::new(longest), DelayLine::new(longest)],
            lfo: Lfo::new(1),
            voice_gains: [smoother(1.0), smoother(0.0), smoother(0.0)],
            wet_level: smoother(1.0),
            depth: smoother(defaults.depth),
            delay_ms: smoother(defaults.delay_ms).with_time(DELAY_SMOOTHING_MS, sample_rate),
            feedback: smoother(defaults.feedback),
            spread: smoother(defaults.spread),
            mix: smoother(defaults.mix),
            primed: false,
        }
    }

    fn reset(&mut self) {
        for line in &mut self.lines {
            line.clear();
        }
        self.lfo.reset();
        self.primed = false;
    }

    fn set(&mut self, settings: &ChorusSettings) {
        let snap = !self.primed;
        self.primed = true;
        self.rate = match settings.rate {
            LfoRate::Hz(hz) => LfoRate::Hz(clamp(hz, &RATE_HZ)),
            synced => synced,
        };
        let voices = settings.voices.clamp(1, MAX_VOICES as u32) as usize;
        for (index, gain) in self.voice_gains.iter_mut().enumerate() {
            let level = if index < voices {
                1.0 / voices as f32
            } else {
                0.0
            };
            gain.set(level, snap);
        }
        self.wet_level
            .set((voices as f32).powf(1.0 - VOICE_LAW), snap);
        self.depth.set(clamp(settings.depth, &DEPTH), snap);
        self.delay_ms.set(clamp(settings.delay_ms, &DELAY_MS), snap);
        self.feedback.set(clamp(settings.feedback, &FEEDBACK), snap);
        self.spread.set(clamp(settings.spread, &SPREAD), snap);
        self.mix.set(clamp(settings.mix, &MIX), snap);
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], transport: &Transport) {
        // A synced sweep faster than the free range runs free at the top of it instead: too
        // fast, the sweep would play the line backwards.
        let fastest = *RATE_HZ.end() as f64;
        let cycles_per_second = self.rate.cycles_per_second(transport.bpm);
        if let (LfoRate::Synced(division), Some(beats)) = (self.rate, transport.beats)
            && cycles_per_second <= fastest
        {
            self.lfo.set_position(beats / division.beats());
        }
        let increment = cycles_per_second.min(fastest) / self.sample_rate as f64;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let gains = self.voice_gains.each_mut().map(|gain| gain.next());
            let wet_level = self.wet_level.next();
            let base = ms_to_samples(self.delay_ms.next(), self.sample_rate);
            let swing = ms_to_samples(self.depth.next() * SWING_MS, self.sample_rate);
            let feedback = self.feedback.next();
            let right_offset = 0.5 * self.spread.next() as f64;
            let mix = self.mix.next();

            for (channel, sample) in [l, r].into_iter().enumerate() {
                let channel_offset = channel as f64 * right_offset;
                let mut average = 0.0;
                for (voice, &gain) in gains.iter().enumerate() {
                    if gain == 0.0 {
                        continue;
                    }
                    let offset = voice as f64 / MAX_VOICES as f64 + channel_offset;
                    let sweep = 0.5 * (1.0 + self.lfo.value(LfoWave::Sine, offset));
                    average += gain * self.lines[channel].read(base + swing * sweep);
                }
                let dry = finite(*sample);
                self.lines[channel].push(dry + feedback * average);
                *sample = dry_wet(dry, wet_level * average, mix);
            }
            self.lfo.advance(increment);
        }
    }

    fn tail_samples(&self) -> u32 {
        let longest = ms_to_samples(self.delay_ms.target() + SWING_MS, self.sample_rate);
        let echoes = repeats_to_fade(self.feedback.target());
        (longest * echoes) as u32
    }
}

//! Tumeric Vintage Reverb: the grainy, slightly metallic digital reverb of late-80s units such
//! as the one in the Roland MT-32.
//!
//! The era's character comes from inside the loop, not from a crusher afterwards. The tank
//! ([`tank`]) runs on its own slower clock (`rate`, [`clock`]) behind cheap conversion filters,
//! and every value it stores or passes on is truncated to `bits` ([`word`]). Its few lines,
//! little diffusion and lack of modulation leave the period's grain and slight ring.
//!
//! Signal flow: mono sum → DC blocker → predelay → anti-alias low-pass → the tank at the
//! internal rate → back to the host rate → reconstruction low-pass → tone → width → mix.
//!
//! There are two voices, each a tank with its own conversion and clock ([`voice`]). A mode
//! change, or a rate more than [`SLIDE_OCTAVES`] from the one the voice started at, starts the
//! other voice afresh while the old one rings out at its own rate with its input cut
//! ([`RingOut`]), so a switch neither clicks, dips nor bends the pitch of what is ringing.
//! Smaller rate changes slide.
//!
//! The predelay, and Tap Delay's echoes, can follow the tempo. A synced Tap Delay sets the loop
//! from the echo spacing and the time from the loop, as the knob does the other way round.

mod clock;
mod modes;
mod tank;
mod voice;
mod word;

use std::ops::RangeInclusive;

pub use modes::VintageMode;
use modes::tap_time_s;
use tank::Reach;
use voice::Voice;
use word::Word;

use crate::delay_line::DelayLine;
use crate::effect::{StereoEffect, Transport, clamp, finite};
use crate::fading_tap::FadingTap;
use crate::gain::{MIX, dry_wet};
use crate::ring_out::{RingOut, equal_power};
use crate::smoothing::Smoother;
use crate::svf::{Svf, SvfCoefficients};
use crate::tempo::{DEFAULT_BPM, MAX_SYNCED_PREDELAY_MS, beats_to_seconds, synced_predelay_ms};

pub const TIME_S: RangeInclusive<f32> = 0.2..=10.0;
pub const PREDELAY_MS: RangeInclusive<f32> = 0.0..=250.0;
pub const TONE_HZ: RangeInclusive<f32> = 1_000.0..=16_000.0;
pub const BITS: RangeInclusive<u32> = 8..=16;
pub const RATE_HZ: RangeInclusive<f32> = 10_000.0..=40_000.0;
pub const WIDTH: RangeInclusive<f32> = 0.0..=1.0;

/// After a switch the input moves from the old voice to the new one over this long, at equal
/// power: starting or stopping a tank's input mid-waveform would come round as a click, and the
/// old voice carries the sound while the new one, whose first taps come later, builds up.
const HANDOVER_MS: f32 = 50.0;
/// The rate slides while it stays within this many octaves (a semitone, 6%) of the rate the
/// voice started at, bending the tail's pitch by at most as much; beyond, the voices switch.
pub const SLIDE_OCTAVES: f32 = 1.0 / 12.0;
/// A predelay change crossfades to the new delay over this long.
pub const PREDELAY_FADE_MS: f32 = 50.0;
/// The input is AC-coupled, as the era's were: DC would charge the combs, which pass it up to
/// fifty times louder at long times, into saturation. Second order, so even a step's transient
/// carries no net DC for the combs to ring with.
const DC_BLOCK_HZ: f32 = 20.0;
/// Below this, a filter ringing out on silence is set to exact silence, so it never turns
/// denormal.
pub(super) const SILENT: f32 = 1e-20;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VintageReverbSettings {
    pub mode: VintageMode,
    /// Seconds for the tail to fall 60 dB. In Tap Delay it also spaces the echoes.
    pub time_s: f32,
    pub predelay_ms: f32,
    /// When set, the predelay in beats at the host tempo instead of `predelay_ms`.
    pub predelay_beats: Option<f64>,
    /// When set, Tap Delay's echoes (left and right in turn) this many beats apart at the host
    /// tempo, and the time follows from the spacing; other modes ignore it.
    pub tap_beats: Option<f64>,
    /// Corner of the high cut on the wet signal.
    pub tone_hz: f32,
    /// Word length of the tank.
    pub bits: u32,
    /// Internal sample rate of the tank, at most the host's.
    pub rate_hz: f32,
    /// 0 is a mono tail, 1 the full stereo spread.
    pub width: f32,
    pub mix: f32,
}

impl Default for VintageReverbSettings {
    fn default() -> Self {
        Self {
            mode: VintageMode::Room,
            time_s: 1.5,
            predelay_ms: 0.0,
            predelay_beats: None,
            tap_beats: None,
            tone_hz: 8_000.0,
            bits: 12,
            rate_hz: 32_000.0,
            width: 1.0,
            mix: 0.25,
        }
    }
}

/// The longest delays any mode reads, for sizing the lines.
const REACH: Reach = Reach {
    allpass_ms: 45.0,
    entrance_ms: 35.0,
    comb_ms: 150.0,
    loop_ms: 2_400.0,
};

/// The controls that glide here; the rate glides in each voice, the predelay crossfades.
struct Controls {
    time_octaves: Smoother,
    tone_octaves: Smoother,
    width: Smoother,
    mix: Smoother,
}

impl Controls {
    fn new(settings: &VintageReverbSettings, sample_rate: f32) -> Self {
        let smoother = |value| Smoother::new(value, sample_rate);
        Self {
            time_octaves: smoother(settings.time_s.log2()),
            tone_octaves: smoother(settings.tone_hz.log2()),
            width: smoother(settings.width),
            mix: smoother(settings.mix),
        }
    }

    /// Everything but a synced Tap Delay's time, which waits for the host's tempo.
    fn set(&mut self, settings: &VintageReverbSettings, snap: bool) {
        if !tap_synced(settings) {
            self.time_octaves
                .set(clamp(settings.time_s, &TIME_S).log2(), snap);
        }
        self.tone_octaves
            .set(clamp(settings.tone_hz, &TONE_HZ).log2(), snap);
        self.width.set(clamp(settings.width, &WIDTH), snap);
        self.mix.set(clamp(settings.mix, &MIX), snap);
    }
}

/// The two voices and the switch between them.
struct Voices {
    voices: [Voice; 2],
    active: usize,
    wanted_mode: VintageMode,
    wanted_rate: f32,
    /// The old voice's fade while it rings out.
    ring_out: RingOut,
    /// The active voice's share of the input, rising to 1 after a switch; the old one gets the
    /// rest.
    handover: f32,
    handover_step: f32,
    word: Word,
}

impl Voices {
    /// Starts the active voice on `mode` at `rate` at once, and silences the other.
    fn snap_to(&mut self, mode: VintageMode, rate: f32) {
        self.wanted_mode = mode;
        self.wanted_rate = rate;
        self.voices[self.active].restart(mode, rate);
        self.voices[self.active ^ 1].clear();
        self.ring_out.stop();
        self.handover = 1.0;
    }

    /// Slides the active voice to a rate near the one it started at; for a new mode or a
    /// distant rate starts the other voice and rings the active one out, once any running
    /// ring-out is done. A new mode hurries it; a rate jump waits, so slow Rate automation does
    /// not cut a ringing tail short.
    fn follow(&mut self, time_s: f32) {
        let active = &self.voices[self.active];
        if self.wanted_mode == active.mode() && active.slides_to(self.wanted_rate) {
            self.voices[self.active].slide_to(self.wanted_rate);
            return;
        }
        if self.ring_out.is_running() {
            if self.wanted_mode != active.mode() {
                self.ring_out.hurry();
            }
            return;
        }
        self.active ^= 1;
        self.voices[self.active].restart(self.wanted_mode, self.wanted_rate);
        self.ring_out.start(RingOut::seconds_for(time_s));
        self.handover = 0.0;
    }

    /// One host sample.
    #[inline]
    fn advance(&mut self, input: f32, time_s: f32) -> [f32; 2] {
        self.follow(time_s);
        let (new, old) = equal_power(self.handover);
        self.handover = (self.handover + self.handover_step).min(1.0);
        let word = self.word;
        let [mut left, mut right] = self.voices[self.active].advance(input * new, time_s, &word);
        if self.ring_out.is_running() {
            let gain = self.ring_out.next();
            let rest = input * old;
            let [l, r] = self.voices[self.active ^ 1].advance(rest, time_s, &word);
            left += gain * l;
            right += gain * r;
        }
        [left, right]
    }

    fn clear(&mut self) {
        for voice in &mut self.voices {
            voice.clear();
        }
        self.ring_out.stop();
        self.handover = 1.0;
    }
}

fn tap_synced(settings: &VintageReverbSettings) -> bool {
    settings.mode == VintageMode::TapDelay && settings.tap_beats.is_some()
}

/// The predelay `settings` ask for at `bpm`, in ms.
fn predelay_ms(settings: &VintageReverbSettings, bpm: f32) -> f32 {
    match settings.predelay_beats {
        Some(beats) => synced_predelay_ms(beats, bpm),
        None => clamp(settings.predelay_ms, &PREDELAY_MS),
    }
}

/// A synced Tap Delay's time at `bpm`: its loop is two echoes long, within the line's reach.
fn synced_tap_time_s(settings: &VintageReverbSettings, bpm: f32) -> Option<f32> {
    let beats = settings.tap_beats.filter(|_| tap_synced(settings))?;
    let spacing_ms = 1000.0 * beats_to_seconds(beats.max(0.0), bpm) as f32;
    let loop_ms = (2.0 * spacing_ms).min(REACH.loop_ms);
    Some(tap_time_s(loop_ms).max(*TIME_S.start()))
}

/// Tumeric Vintage Reverb for one stereo pair. Making one allocates its lines; processing never
/// allocates, locks or panics.
pub struct VintageReverb {
    sample_rate: f32,
    settings: VintageReverbSettings,
    controls: Controls,
    primed: bool,
    /// The next block jumps to its predelay and time instead of crossfading or gliding.
    snap_synced: bool,
    /// The host's tempo as of the last block.
    bpm: f32,
    dc_block: Svf,
    dc_block_coefficients: SvfCoefficients,
    predelay: DelayLine,
    predelay_tap: FadingTap,
    voices: Voices,
    tone: [Svf; 2],
    tone_coefficients: SvfCoefficients,
}

impl VintageReverb {
    /// The internal rate for a rate setting: never above the host's.
    fn internal_rate(&self, rate_hz: f32) -> f32 {
        clamp(rate_hz, &RATE_HZ).min(self.sample_rate)
    }
}

impl StereoEffect for VintageReverb {
    type Settings = VintageReverbSettings;

    fn new(sample_rate: f32) -> Self {
        let settings = VintageReverbSettings::default();
        let max_rate = sample_rate.min(*RATE_HZ.end());
        let voice = || Voice::new(max_rate, &REACH, sample_rate);
        Self {
            sample_rate,
            settings,
            controls: Controls::new(&settings, sample_rate),
            primed: false,
            snap_synced: true,
            bpm: DEFAULT_BPM,
            dc_block: Svf::default(),
            dc_block_coefficients: SvfCoefficients::butterworth(DC_BLOCK_HZ, sample_rate),
            predelay: DelayLine::new(
                (PREDELAY_MS.end().max(MAX_SYNCED_PREDELAY_MS) * sample_rate / 1000.0).ceil()
                    as usize
                    + 2,
            ),
            predelay_tap: FadingTap::new(0.0, PREDELAY_FADE_MS * sample_rate / 1000.0),
            voices: Voices {
                voices: [voice(), voice()],
                active: 0,
                wanted_mode: settings.mode,
                wanted_rate: settings.rate_hz.min(sample_rate),
                ring_out: RingOut::new(sample_rate),
                handover: 1.0,
                handover_step: 1.0 / (HANDOVER_MS * sample_rate / 1000.0).max(1.0),
                word: Word::new(settings.bits),
            },
            tone: [Svf::default(); 2],
            tone_coefficients: SvfCoefficients::butterworth(settings.tone_hz, sample_rate),
        }
    }

    fn reset(&mut self) {
        self.primed = false;
        self.dc_block.reset();
        self.predelay.clear();
        self.voices.clear();
        self.tone = [Svf::default(); 2];
    }

    fn set(&mut self, settings: &VintageReverbSettings) {
        let snap = !self.primed;
        self.primed = true;
        self.settings = *settings;
        self.controls.set(settings, snap);
        self.snap_synced |= snap;
        let rate = self.internal_rate(settings.rate_hz);
        let voices = &mut self.voices;
        voices.word = Word::new(settings.bits.clamp(*BITS.start(), *BITS.end()));
        voices.wanted_mode = settings.mode;
        voices.wanted_rate = rate;
        if snap {
            voices.snap_to(settings.mode, rate);
            let tone_hz = self.controls.tone_octaves.value().exp2();
            self.tone_coefficients = SvfCoefficients::butterworth(tone_hz, self.sample_rate);
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], transport: &Transport) {
        self.follow_tempo(transport.bpm);
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let controls = &mut self.controls;
            let time_s = controls.time_octaves.next().exp2();
            let width = controls.width.next();
            let mix = controls.mix.next();
            let tone_moving = controls.tone_octaves.is_moving();
            let tone_hz = controls.tone_octaves.next().exp2();
            if tone_moving {
                self.tone_coefficients = SvfCoefficients::butterworth(tone_hz, self.sample_rate);
            }

            let dry = [finite(*l), finite(*r)];
            let mono = 0.5 * (dry[0] + dry[1]);
            let mut coupled = self
                .dc_block
                .process(mono, &self.dc_block_coefficients)
                .high;
            if mono == 0.0 && coupled.abs() < SILENT {
                self.dc_block.reset();
                coupled = 0.0;
            }
            let delayed = self.predelay_tap.read(&self.predelay);
            self.predelay.push(coupled);

            let tank = self.voices.advance(delayed, time_s);

            let mut wet = [0.0; 2];
            for (channel, wet) in wet.iter_mut().enumerate() {
                *wet = self.tone[channel]
                    .process(tank[channel], &self.tone_coefficients)
                    .low;
            }
            self.settle_if_silent(tank, &mut wet);

            let mid = 0.5 * (wet[0] + wet[1]);
            let side = 0.5 * (wet[0] - wet[1]) * width;
            *l = dry_wet(dry[0], mid + side, mix);
            *r = dry_wet(dry[1], mid - side, mix);
        }
    }

    /// Until a tail started now has fallen about 90 dB; the word cuts it off sooner.
    fn tail_samples(&self) -> u32 {
        let settings = &self.settings;
        let predelay_s = predelay_ms(settings, self.bpm) / 1000.0;
        let time_s = synced_tap_time_s(settings, self.bpm)
            .unwrap_or_else(|| clamp(settings.time_s, &TIME_S));
        let seconds = predelay_s + 0.1 + 1.5 * time_s;
        (seconds * self.sample_rate).ceil() as u32
    }
}

impl VintageReverb {
    /// Sets the predelay, and a synced Tap Delay's time, for the host's tempo.
    fn follow_tempo(&mut self, bpm: f32) {
        self.bpm = bpm;
        let snap = self.snap_synced;
        self.snap_synced = false;
        let predelay_ms = predelay_ms(&self.settings, bpm);
        self.predelay_tap
            .set(predelay_ms * self.sample_rate / 1000.0, snap);
        if let Some(time_s) = synced_tap_time_s(&self.settings, bpm) {
            self.controls.time_octaves.set(time_s.log2(), snap);
        }
    }

    /// Once the tank has fallen silent, sets the filters still ringing after it to exact silence.
    fn settle_if_silent(&mut self, tank: [f32; 2], wet: &mut [f32; 2]) {
        let voices = &mut self.voices;
        let quiet = |values: [f32; 2]| values.iter().all(|v| v.abs() < SILENT);
        if !voices.ring_out.is_running()
            && voices.voices[voices.active].silent_below(tank, SILENT)
            && quiet(*wet)
        {
            voices.voices[voices.active].settle();
            self.tone = [Svf::default(); 2];
            *wet = [0.0; 2];
        }
    }
}

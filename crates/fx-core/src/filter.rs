//! Tumeric Filter: a resonant multi-mode filter with soft drive in front and an LFO that swings
//! the cutoff, optionally offset between the channels.
//!
//! A change of type or slope crossfades: the old response keeps running on a copy of the filter
//! state and fades out while the new one fades in, so switching never clicks.

use std::ops::RangeInclusive;

use crate::effect::{StereoEffect, Transport, clamp, finite};
use crate::gain::{MIX, db_to_gain, dry_wet};
use crate::lfo::{Lfo, LfoRate, LfoWave};
use crate::smoothing::Smoother;
use crate::svf::{FilterMode, MultiCoefficients, MultiFilter, Slope};
use crate::tempo::ms_to_samples;

pub const CUTOFF_HZ: RangeInclusive<f32> = 20.0..=20_000.0;
/// 1 is close to self-oscillation.
pub const RESONANCE: RangeInclusive<f32> = 0.0..=1.0;
pub const DRIVE_DB: RangeInclusive<f32> = 0.0..=24.0;
/// Cutoff swing, up and down, in octaves.
pub const LFO_AMOUNT: RangeInclusive<f32> = 0.0..=4.0;
pub const LFO_STEREO_DEGREES: RangeInclusive<f32> = 0.0..=180.0;

/// Drive glides from clean to fully saturated over its first few dB, so 0 dB is exactly clean.
const DRIVE_BLEND_DB: f32 = 6.0;
const LFO_SEED: u32 = 0x0F17_E5ED;
/// How long a change of type or slope crossfades.
const RESPONSE_FADE_MS: f32 = 15.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FilterSettings {
    pub mode: FilterMode,
    pub slope: Slope,
    pub cutoff_hz: f32,
    /// 0..1; 1 is close to self-oscillation.
    pub resonance: f32,
    /// Gain into the soft saturation before the filter.
    pub drive_db: f32,
    /// Cutoff swing in octaves, up and down.
    pub lfo_amount: f32,
    pub lfo_wave: LfoWave,
    pub lfo_rate: LfoRate,
    /// Phase offset of the right channel's LFO in degrees.
    pub lfo_stereo_degrees: f32,
    pub mix: f32,
}

impl Default for FilterSettings {
    fn default() -> Self {
        Self {
            mode: FilterMode::LowPass,
            slope: Slope::Db12,
            cutoff_hz: 1000.0,
            resonance: 0.1,
            drive_db: 0.0,
            lfo_amount: 0.0,
            lfo_wave: LfoWave::Sine,
            lfo_rate: LfoRate::Hz(1.0),
            lfo_stereo_degrees: 0.0,
            mix: 1.0,
        }
    }
}

/// Type and slope together: what a crossfade goes between.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Response {
    mode: FilterMode,
    slope: Slope,
}

impl Response {
    /// Coefficients for each channel; the channels share them while their LFOs agree.
    fn coefficients(
        self,
        octaves: f32,
        swings: [f32; 2],
        resonance: f32,
        sample_rate: f32,
    ) -> [MultiCoefficients; 2] {
        let at = |swing: f32| {
            let cutoff = (octaves + swing).exp2();
            MultiCoefficients::new(self.mode, self.slope, cutoff, resonance, sample_rate)
        };
        let left = at(swings[0]);
        let right = if swings[1] == swings[0] {
            left
        } else {
            at(swings[1])
        };
        [left, right]
    }
}

/// The previous response while it fades out, on its own copy of the filter state.
#[derive(Clone, Copy)]
struct Outgoing {
    response: Response,
    channels: [MultiFilter; 2],
    /// Its share of the output, falling from 1 to 0.
    weight: f32,
}

pub struct Filter {
    sample_rate: f32,
    /// What `channels` plays.
    response: Response,
    /// What the settings ask for; it waits while a crossfade runs.
    target: Response,
    outgoing: Option<Outgoing>,
    fade_step: f32,
    wave: LfoWave,
    rate: LfoRate,
    channels: [MultiFilter; 2],
    lfo: Lfo,
    /// log2 of the cutoff in Hz, so sweeps glide evenly in pitch.
    cutoff_octaves: Smoother,
    resonance: Smoother,
    drive_db: Smoother,
    lfo_amount: Smoother,
    /// Right-channel offset in LFO cycles.
    lfo_stereo: Smoother,
    mix: Smoother,
    primed: bool,
}

impl Filter {
    /// Starts fading from the current response to the target.
    fn start_crossfade(&mut self) {
        self.outgoing = Some(Outgoing {
            response: self.response,
            channels: self.channels,
            weight: 1.0,
        });
        if self.target.slope == Slope::Db24 && self.response.slope != Slope::Db24 {
            for channel in &mut self.channels {
                channel.reset_second_stage();
            }
        }
        self.response = self.target;
    }
}

impl StereoEffect for Filter {
    type Settings = FilterSettings;

    fn new(sample_rate: f32) -> Self {
        let defaults = FilterSettings::default();
        let smoother = |value| Smoother::new(value, sample_rate);
        let response = Response {
            mode: defaults.mode,
            slope: defaults.slope,
        };
        Self {
            sample_rate,
            response,
            target: response,
            outgoing: None,
            fade_step: 1.0 / ms_to_samples(RESPONSE_FADE_MS, sample_rate).max(1.0),
            wave: defaults.lfo_wave,
            rate: defaults.lfo_rate,
            channels: Default::default(),
            lfo: Lfo::new(LFO_SEED),
            cutoff_octaves: smoother(defaults.cutoff_hz.log2()),
            resonance: smoother(defaults.resonance),
            drive_db: smoother(defaults.drive_db),
            lfo_amount: smoother(defaults.lfo_amount),
            lfo_stereo: smoother(0.0),
            mix: smoother(defaults.mix),
            primed: false,
        }
    }

    fn reset(&mut self) {
        self.channels = Default::default();
        self.response = self.target;
        self.outgoing = None;
        self.lfo.reset();
        self.primed = false;
    }

    fn set(&mut self, settings: &FilterSettings) {
        let snap = !self.primed;
        self.primed = true;
        self.target = Response {
            mode: settings.mode,
            slope: settings.slope,
        };
        if snap {
            self.response = self.target;
            self.outgoing = None;
        }
        self.wave = settings.lfo_wave;
        self.rate = settings.lfo_rate;
        self.cutoff_octaves
            .set(clamp(settings.cutoff_hz, &CUTOFF_HZ).log2(), snap);
        self.resonance
            .set(clamp(settings.resonance, &RESONANCE), snap);
        self.drive_db.set(clamp(settings.drive_db, &DRIVE_DB), snap);
        self.lfo_amount
            .set(clamp(settings.lfo_amount, &LFO_AMOUNT), snap);
        let stereo = clamp(settings.lfo_stereo_degrees, &LFO_STEREO_DEGREES);
        self.lfo_stereo.set(stereo / 360.0, snap);
        self.mix.set(clamp(settings.mix, &MIX), snap);
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], transport: &Transport) {
        if let (LfoRate::Synced(division), Some(beats)) = (self.rate, transport.beats) {
            self.lfo.set_position(beats / division.beats());
        }
        let increment = self.rate.increment(transport.bpm, self.sample_rate);
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            if self.outgoing.is_none() && self.response != self.target {
                self.start_crossfade();
            }
            let octaves = self.cutoff_octaves.next();
            let resonance = self.resonance.next();
            let drive = self.drive_db.next();
            let amount = self.lfo_amount.next();
            let stereo = self.lfo_stereo.next() as f64;
            let mix = self.mix.next();

            let swings = [
                amount * self.lfo.value(self.wave, 0.0),
                amount * self.lfo.value(self.wave, stereo),
            ];
            self.lfo.advance(increment);

            let dry = [finite(*l), finite(*r)];
            let driven = dry.map(|x| saturate(x, drive));
            let coefficients =
                self.response
                    .coefficients(octaves, swings, resonance, self.sample_rate);
            let mut wet = [0, 1].map(|ch| self.channels[ch].process(driven[ch], &coefficients[ch]));
            if let Some(outgoing) = &mut self.outgoing {
                let coefficients =
                    outgoing
                        .response
                        .coefficients(octaves, swings, resonance, self.sample_rate);
                for (ch, wet) in wet.iter_mut().enumerate() {
                    let old = outgoing.channels[ch].process(driven[ch], &coefficients[ch]);
                    *wet += (old - *wet) * outgoing.weight;
                }
                outgoing.weight -= self.fade_step;
                if outgoing.weight <= 0.0 {
                    self.outgoing = None;
                }
            }
            *l = dry_wet(dry[0], wet[0], mix);
            *r = dry_wet(dry[1], wet[1], mix);
        }
    }
}

/// Soft saturation: `drive_db` of gain into tanh, blended in over the first `DRIVE_BLEND_DB`,
/// so no drive is exactly clean.
#[inline]
fn saturate(x: f32, drive_db: f32) -> f32 {
    if drive_db <= 0.0 {
        return x;
    }
    let driven = (db_to_gain(drive_db) * x).tanh();
    let blend = (drive_db / DRIVE_BLEND_DB).min(1.0);
    x + (driven - x) * blend
}

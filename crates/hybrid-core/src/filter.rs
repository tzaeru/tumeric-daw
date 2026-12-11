//! The three filters: drive into a resonant state-variable filter, per voice and in stereo.
//!
//! The cutoff is worked out in octaves every sample: the base (a ratio of the note frequency,
//! or a frequency at C4 moved by key tracking), plus the filter's own envelope (scaled by
//! velocity), the LFO, and the filter's input box (`cutoff_depth · m`, so a Mod at audio rate
//! is filter FM). The filter is fx-core's topology-preserving SVF, stable while the cutoff
//! moves every sample; its coefficients are recomputed only when the cutoff or resonance
//! moved.
//!
//! The drive is a tanh curve with antiderivative anti-aliasing, normalised so a full-scale
//! input still peaks at full scale, and blended in with the drive amount so that a little drive
//! is a little saturation. The anti-aliasing averages over one step, which delays the curve by
//! half a sample, so the clean signal it is blended with is delayed by half a sample too, or
//! the two would partly cancel near Nyquist.
//!
//! A filter keeps running after its last chain stops playing through it until it has rung out,
//! and starts from silence when it next comes into use or is switched back on.

use fm_core::parts::{self, Envelope, EnvelopeRates};
use fx_core::drive::{Curve, Shaper};
use fx_core::smoothing::Smoother;
use fx_core::svf::{CoefficientCache, MultiCoefficients, MultiFilter};

use crate::limits::{self, CHAINS};
use crate::patch::{CutoffMode, EnvelopePatch, FilterPatch, FilterSlope, FilterType};

/// The filter's settings as the voices see them, shared by all voices.
pub(crate) struct FilterControls {
    /// 0 bypasses the filter and its drive, 1 is fully filtered; it glides when switched.
    mix: Smoother,
    kind: FilterType,
    slope: FilterSlope,
    cutoff_mode: CutoffMode,
    /// log2 of the ratio.
    ratio_octaves: Smoother,
    /// log2 of the fixed-mode cutoff at C4.
    cutoff_octaves: Smoother,
    key_tracking: Smoother,
    resonance: Smoother,
    drive: Smoother,
    envelope_octaves: Smoother,
    velocity: Smoother,
    sustain: Smoother,
    envelope: EnvelopeRates,
    envelope_patch: EnvelopePatch,
    pub sources: [bool; CHAINS],
    cutoff_depth: Smoother,
    resonance_depth: Smoother,
    sample_rate: f32,
    min_octaves: f32,
    max_octaves: f32,
}

impl FilterControls {
    pub fn new(patch: &FilterPatch, sample_rate: f32) -> Self {
        let ramp = |value| parts::ramp(value, sample_rate);
        let max_hz = limits::FILTER_MAX_NYQUIST * sample_rate / 2.0;
        Self {
            mix: ramp(on_off(patch.enabled)),
            kind: patch.kind,
            slope: patch.slope,
            cutoff_mode: patch.cutoff_mode,
            ratio_octaves: ramp(patch.ratio.log2()),
            cutoff_octaves: ramp(patch.cutoff_hz.log2()),
            key_tracking: ramp(patch.key_tracking),
            resonance: ramp(patch.resonance),
            drive: ramp(patch.drive),
            envelope_octaves: ramp(patch.envelope_octaves),
            velocity: ramp(patch.velocity),
            sustain: ramp(patch.envelope.sustain),
            envelope: EnvelopeRates::new(&patch.envelope, sample_rate),
            envelope_patch: patch.envelope,
            sources: patch.sources,
            cutoff_depth: ramp(patch.cutoff_depth),
            resonance_depth: ramp(patch.resonance_depth),
            sample_rate,
            min_octaves: limits::FILTER_MIN_HZ.log2(),
            max_octaves: max_hz.max(limits::FILTER_MIN_HZ).log2(),
        }
    }

    pub fn apply(&mut self, patch: &FilterPatch, snap: bool) {
        self.mix.set(on_off(patch.enabled), snap);
        self.kind = patch.kind;
        self.slope = patch.slope;
        self.cutoff_mode = patch.cutoff_mode;
        self.ratio_octaves.set(patch.ratio.log2(), snap);
        self.cutoff_octaves.set(patch.cutoff_hz.log2(), snap);
        self.key_tracking.set(patch.key_tracking, snap);
        self.resonance.set(patch.resonance, snap);
        self.drive.set(patch.drive, snap);
        self.envelope_octaves.set(patch.envelope_octaves, snap);
        self.velocity.set(patch.velocity, snap);
        self.sustain.set(patch.envelope.sustain, snap);
        if patch.envelope != self.envelope_patch {
            self.envelope = EnvelopeRates::new(&patch.envelope, self.sample_rate);
            self.envelope_patch = patch.envelope;
        }
        self.sources = patch.sources;
        self.cutoff_depth.set(patch.cutoff_depth, snap);
        self.resonance_depth.set(patch.resonance_depth, snap);
    }

    pub fn advance(&mut self) {
        for ramp in [
            &mut self.mix,
            &mut self.ratio_octaves,
            &mut self.cutoff_octaves,
            &mut self.key_tracking,
            &mut self.resonance,
            &mut self.drive,
            &mut self.envelope_octaves,
            &mut self.velocity,
            &mut self.sustain,
            &mut self.cutoff_depth,
            &mut self.resonance_depth,
        ] {
            ramp.next();
        }
    }

    /// The cutoff in octaves (log2 Hz) before the modulation that differs per sample source.
    fn base_octaves(&self, key: f32, note_hz: f32) -> f32 {
        match self.cutoff_mode {
            CutoffMode::Ratio => note_hz.log2() + self.ratio_octaves.value(),
            CutoffMode::Fixed => {
                let octaves_from_centre = (key - limits::FILTER_KEY_CENTRE) / 12.0;
                self.cutoff_octaves.value() + self.key_tracking.value() * octaves_from_centre
            }
        }
    }
}

fn on_off(enabled: bool) -> f32 {
    if enabled { 1.0 } else { 0.0 }
}

/// What moves one voice's filter this sample, besides its own envelope.
pub(crate) struct FilterInput {
    /// The note's key (gliding) and frequency (gliding and bent), for key tracking and ratio.
    pub key: f32,
    pub note_hz: f32,
    pub velocity: f32,
    /// The LFO's cutoff swing in octaves.
    pub lfo_octaves: f32,
    /// The filter's input box: the sum of its Mods' outputs.
    pub modulation: f32,
}

/// A filter rings on until its output has stayed below `QUIET_LEVEL` for this many samples.
const QUIET_SAMPLES: u32 = 512;
const QUIET_LEVEL: f32 = 1e-5;

/// One voice's filter: its envelope, a saturator and a filter per channel, and the cached
/// coefficients.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FilterVoice {
    envelope: Envelope,
    channels: [MultiFilter; 2],
    shapers: [Shaper; 2],
    /// The previous input per channel, for the half-sample delay of the clean signal.
    previous: [f32; 2],
    cache: CoefficientCache,
    /// Samples in a row its output has been quiet; `QUIET_SAMPLES` or more is at rest.
    quiet_samples: u32,
}

impl FilterVoice {
    pub fn new() -> Self {
        Self {
            envelope: Envelope::IDLE,
            channels: [MultiFilter::default(); 2],
            shapers: [Shaper::default(); 2],
            previous: [0.0; 2],
            cache: CoefficientCache::default(),
            quiet_samples: QUIET_SAMPLES,
        }
    }

    /// Back to silence, keeping the envelope.
    fn clear(&mut self) {
        self.channels = [MultiFilter::default(); 2];
        self.shapers = [Shaper::default(); 2];
        self.previous = [0.0; 2];
        self.quiet_samples = QUIET_SAMPLES;
    }

    /// Whether the filter still sounds: it has to run on after its chains stop playing
    /// through it.
    pub fn is_ringing(&self) -> bool {
        self.quiet_samples < QUIET_SAMPLES
    }

    pub fn start(&mut self) {
        *self = Self::new();
        self.envelope.start();
    }

    pub fn retrigger(&mut self) {
        self.envelope.retrigger();
    }

    pub fn release(&mut self) {
        self.envelope.release();
    }

    /// Moves the envelope on without filtering, so a filter that comes into use mid-note picks
    /// up where its envelope would be, from silence.
    pub fn idle(&mut self, controls: &FilterControls) {
        self.envelope
            .next(&controls.envelope, controls.sustain.value());
        if !self.cache.is_empty() {
            self.clear();
            self.cache.clear();
        }
    }

    pub fn process(
        &mut self,
        controls: &FilterControls,
        signal: [f32; 2],
        input: &FilterInput,
    ) -> [f32; 2] {
        let envelope = self
            .envelope
            .next(&controls.envelope, controls.sustain.value());
        let mix = controls.mix.value();
        if mix == 0.0 {
            if !self.cache.is_empty() {
                self.clear();
                self.cache.clear();
            }
            return signal;
        }
        let velocity_scale = 1.0 - controls.velocity.value() * (1.0 - input.velocity);
        let octaves = controls.base_octaves(input.key, input.note_hz)
            + controls.envelope_octaves.value() * envelope * velocity_scale
            + input.lfo_octaves
            + controls.cutoff_depth.value() * input.modulation;
        let cutoff_hz = octaves
            .clamp(controls.min_octaves, controls.max_octaves)
            .exp2();
        let resonance = (controls.resonance.value()
            + controls.resonance_depth.value() * input.modulation)
            .clamp(0.0, 1.0);
        let coefficients = self.cache.coefficients(
            &mut self.channels,
            controls.kind,
            controls.slope,
            cutoff_hz,
            resonance,
            controls.sample_rate,
        );

        let drive = controls.drive.value();
        let mut output = [0.0; 2];
        for (channel, (filter, shaper)) in
            self.channels.iter_mut().zip(&mut self.shapers).enumerate()
        {
            let dry = signal[channel];
            let driven = if drive > 0.0 {
                let gain = 1.0 + (limits::MAX_DRIVE_GAIN - 1.0) * drive;
                let saturated = shaper.process(Curve::Soft, gain * dry) / gain.tanh();
                let aligned = 0.5 * (dry + self.previous[channel]);
                aligned + drive * (saturated - aligned)
            } else {
                dry
            };
            self.previous[channel] = dry;
            let filtered = filter.process(driven, &coefficients);
            output[channel] = dry + mix * (filtered - dry);
        }
        if output[0].abs() + output[1].abs() < QUIET_LEVEL {
            self.quiet_samples = self.quiet_samples.saturating_add(1);
        } else {
            self.quiet_samples = 0;
        }
        output
    }
}

/// The filter's gain in dB at `hz` for a note at `key` with the envelope and modulation at
/// zero, for drawing its curve.
pub fn response_db(patch: &FilterPatch, key: f32, hz: f32, sample_rate: f32) -> f32 {
    let controls = FilterControls::new(patch, sample_rate);
    let note_hz = parts::key_hz(key);
    let cutoff = controls
        .base_octaves(key, note_hz)
        .clamp(controls.min_octaves, controls.max_octaves)
        .exp2();
    MultiCoefficients::new(
        patch.kind,
        patch.slope,
        cutoff,
        patch.resonance,
        sample_rate,
    )
    .response_db(hz, sample_rate)
}

//! The voice filter: each voice filters both chains' carrier outputs with one cutoff, set at C4
//! and moved by key tracking and by the filter's own envelope (scaled by velocity).

use fx_core::smoothing::Smoother;

use crate::envelope::{Envelope, EnvelopeRates};
use crate::filter::{self, Filter, FilterCoefficients, FilterSlope, FilterType};
use crate::limits;
use crate::patch::{EnvelopePatch, FilterPatch};
use crate::smoothing;

/// The filter settings as the voices see them, shared by all voices.
pub(crate) struct FilterControls {
    /// 0 bypasses the filter and 1 is fully filtered; it glides when the filter is switched.
    mix: Smoother,
    kind: FilterType,
    slope: FilterSlope,
    /// log2 of the cutoff at C4, so cutoff changes glide evenly in pitch.
    cutoff_octaves: Smoother,
    damping: Smoother,
    key_tracking: Smoother,
    envelope_octaves: Smoother,
    velocity: Smoother,
    sustain: Smoother,
    envelope: EnvelopeRates,
    envelope_patch: EnvelopePatch,
    sample_rate: f32,
    min_octaves: f32,
    max_octaves: f32,
}

impl FilterControls {
    pub fn new(patch: &FilterPatch, sample_rate: f32) -> Self {
        let ramp = |value| smoothing::ramp(value, sample_rate);
        let max_hz = limits::FILTER_MAX_NYQUIST * sample_rate / 2.0;
        Self {
            mix: ramp(on_off(patch.enabled)),
            kind: patch.kind,
            slope: patch.slope,
            cutoff_octaves: ramp(patch.cutoff_hz.log2()),
            damping: ramp(filter::damping(patch.resonance)),
            key_tracking: ramp(patch.key_tracking),
            envelope_octaves: ramp(patch.envelope_octaves),
            velocity: ramp(patch.velocity),
            sustain: ramp(patch.envelope.sustain),
            envelope: EnvelopeRates::new(&patch.envelope, sample_rate),
            envelope_patch: patch.envelope,
            sample_rate,
            min_octaves: limits::FILTER_MIN_HZ.log2(),
            max_octaves: max_hz.max(limits::FILTER_MIN_HZ).log2(),
        }
    }

    pub fn apply(&mut self, patch: &FilterPatch, snap: bool) {
        self.mix.set(on_off(patch.enabled), snap);
        self.kind = patch.kind;
        self.slope = patch.slope;
        self.cutoff_octaves.set(patch.cutoff_hz.log2(), snap);
        self.damping.set(filter::damping(patch.resonance), snap);
        self.key_tracking.set(patch.key_tracking, snap);
        self.envelope_octaves.set(patch.envelope_octaves, snap);
        self.velocity.set(patch.velocity, snap);
        self.sustain.set(patch.envelope.sustain, snap);
        if patch.envelope != self.envelope_patch {
            self.envelope_patch = patch.envelope;
            self.envelope = EnvelopeRates::new(&patch.envelope, self.sample_rate);
        }
    }

    pub fn advance(&mut self) {
        self.mix.next();
        self.cutoff_octaves.next();
        self.damping.next();
        self.key_tracking.next();
        self.envelope_octaves.next();
        self.velocity.next();
        self.sustain.next();
    }

    /// Whether the filter is on or fading in or out. When it is not, voices skip it entirely.
    pub fn is_active(&self) -> bool {
        self.mix.value() > 0.0 || self.mix.target() > 0.0
    }

    /// The cutoff in octaves (log2 Hz) for a voice at `key` (fractional while gliding) and
    /// `velocity`, with its envelope at `envelope`, kept between the cutoff limits.
    fn cutoff_octaves(&self, key: f32, velocity: f32, envelope: f32) -> f32 {
        let from_c4 = (key - limits::KEY_SCALING_CENTRE) / 12.0;
        let velocity_amount = self.velocity.value();
        let depth = self.envelope_octaves.value() * (1.0 - velocity_amount * (1.0 - velocity));
        let octaves =
            self.cutoff_octaves.value() + self.key_tracking.value() * from_c4 + depth * envelope;
        octaves.clamp(self.min_octaves, self.max_octaves)
    }
}

fn on_off(enabled: bool) -> f32 {
    if enabled { 1.0 } else { 0.0 }
}

/// One voice's filter: its envelope and a filter per chain.
#[derive(Clone, Copy, Debug)]
pub(crate) struct VoiceFilter {
    envelope: Envelope,
    filters: [Filter; 2],
    coefficients: FilterCoefficients,
    /// What `coefficients` were computed for, so a steady cutoff skips the recomputation.
    computed_for: (f32, f32),
}

impl VoiceFilter {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            envelope: Envelope::IDLE,
            filters: [Filter::default(); 2],
            coefficients: FilterCoefficients::new(1_000.0, 1.0, sample_rate),
            computed_for: (f32::NAN, f32::NAN),
        }
    }

    /// A new note from silence: the envelope starts from zero and the filters from rest.
    pub fn start(&mut self) {
        self.envelope.start();
        self.filters.iter_mut().for_each(Filter::reset);
    }

    /// The envelope restarts from where it is; the filters keep ringing.
    pub fn retrigger(&mut self) {
        self.envelope.retrigger();
    }

    pub fn release(&mut self) {
        self.envelope.release();
    }

    /// While the filter is off: the envelope keeps time with the note, so switching the filter
    /// on mid-note finds the cutoff where the envelope has got to, and the filters rest, so
    /// they fade in from silence rather than from whatever they held when switched off.
    pub fn bypass(&mut self, controls: &FilterControls) {
        self.envelope
            .next(&controls.envelope, controls.sustain.value());
        self.filters.iter_mut().for_each(Filter::reset);
    }

    /// Filters this sample's carrier outputs. Chains not in `heard` are left alone.
    pub fn process(
        &mut self,
        controls: &FilterControls,
        key: f32,
        velocity: f32,
        outputs: [f32; 2],
        heard: [bool; 2],
    ) -> [f32; 2] {
        let envelope = self
            .envelope
            .next(&controls.envelope, controls.sustain.value());
        let octaves = controls.cutoff_octaves(key, velocity, envelope);
        let damping = controls.damping.value();
        if self.computed_for != (octaves, damping) {
            self.computed_for = (octaves, damping);
            self.coefficients =
                FilterCoefficients::new(octaves.exp2(), damping, controls.sample_rate);
        }
        let mix = controls.mix.value();
        let mut filtered = outputs;
        for (index, filter) in self.filters.iter_mut().enumerate() {
            if !heard[index] {
                // A chain switched on later starts its filter from rest.
                filter.reset();
                continue;
            }
            let dry = outputs[index];
            let wet = filter.process(dry, &self.coefficients, controls.kind, controls.slope);
            filtered[index] = if mix >= 1.0 {
                wet
            } else {
                dry + (wet - dry) * mix
            };
        }
        filtered
    }
}

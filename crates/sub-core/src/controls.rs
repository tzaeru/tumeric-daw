//! The patch as the voices see it: a ramp per continuous value, and what can be worked out once
//! per sample for every voice (the high-pass coefficients, the free-running LFOs).

use fm_core::parts::{EnvelopeRates, ramp};
use fx_core::smoothing::Smoother;
use fx_core::svf::{FilterMode, MultiCoefficients, Slope};

use crate::lfo::{EDGE_SECONDS, LfoState};
use crate::limits::{self, LFOS, ROUTES};
use crate::patch::{
    AmpPatch, DriveCurve, EnvelopePatch, LfoPatch, LfoTarget, LfoWave, LowPassPatch, Patch,
    SourcePatch, SubOctave,
};
use crate::source::{SourceSettings, pulse_shape};

pub(crate) struct Controls {
    pub source: SourceControls,
    pub drive_amount: Smoother,
    pub drive_curve: DriveCurve,
    pub high_pass: HighPassControls,
    pub low_pass: LowPassControls,
    pub amp: AmpControls,
    pub lfos: [LfoControls; LFOS],
    pub phantom_amount: Smoother,
    pub speaker_hz: Smoother,
    pub voice: VoiceControls,
    /// Pitch bend in semitones; it glides like the other values.
    pub bend: Smoother,
    pub level: Smoother,
    pub sample_rate: f32,
    pub inverse_sample_rate: f64,
    bend_amount: f32,
}

impl Controls {
    pub fn new(patch: &Patch, sample_rate: f32) -> Self {
        Self {
            source: SourceControls::new(&patch.source, sample_rate),
            drive_amount: ramp(patch.drive.amount, sample_rate),
            drive_curve: patch.drive.curve,
            high_pass: HighPassControls::new(patch, sample_rate),
            low_pass: LowPassControls::new(&patch.low_pass, sample_rate),
            amp: AmpControls::new(&patch.amp, sample_rate),
            lfos: std::array::from_fn(|i| LfoControls::new(&patch.lfos[i], i, sample_rate)),
            phantom_amount: ramp(patch.phantom.amount, sample_rate),
            speaker_hz: ramp(patch.phantom.speaker_hz, sample_rate),
            voice: VoiceControls::new(patch),
            bend: ramp(0.0, sample_rate),
            level: ramp(patch.level, sample_rate),
            sample_rate,
            inverse_sample_rate: 1.0 / sample_rate as f64,
            bend_amount: 0.0,
        }
    }

    pub fn apply(&mut self, patch: &Patch, snap: bool) {
        self.source.apply(&patch.source, snap);
        self.drive_amount.set(patch.drive.amount, snap);
        self.drive_curve = patch.drive.curve;
        self.high_pass.apply(patch, snap);
        self.low_pass.apply(&patch.low_pass, snap);
        self.amp.apply(&patch.amp, snap);
        for (lfo, patch) in self.lfos.iter_mut().zip(&patch.lfos) {
            lfo.apply(patch, snap);
        }
        self.phantom_amount.set(patch.phantom.amount, snap);
        self.speaker_hz.set(patch.phantom.speaker_hz, snap);
        let range_changed = patch.voice.bend_semitones != self.voice.bend_range;
        self.voice = VoiceControls::new(patch);
        if range_changed {
            self.set_pitch_bend(self.bend_amount);
        }
        self.level.set(patch.level, snap);
    }

    pub fn set_tempo(&mut self, bpm: f32) {
        for lfo in &mut self.lfos {
            lfo.set_tempo(bpm);
        }
    }

    /// `amount` is -1..1 of the bend range.
    pub fn set_pitch_bend(&mut self, amount: f32) {
        self.bend_amount = amount.clamp(-1.0, 1.0);
        self.bend
            .set_target(self.bend_amount * self.voice.bend_range);
    }

    pub fn advance(&mut self) {
        self.source.advance();
        self.drive_amount.next();
        self.high_pass.advance();
        self.low_pass.advance();
        self.amp.advance();
        for lfo in &mut self.lfos {
            lfo.advance();
        }
        self.phantom_amount.next();
        self.speaker_hz.next();
        self.bend.next();
        self.level.next();
    }
}

pub(crate) struct SourceControls {
    sine: Smoother,
    triangle: Smoother,
    saw: Smoother,
    square: Smoother,
    noise: Smoother,
    sub: Smoother,
    harmonics: Smoother,
    pulse_width: Smoother,
    detune_cents: Smoother,
    sub_octave: SubOctave,
}

impl SourceControls {
    fn new(patch: &SourcePatch, sample_rate: f32) -> Self {
        let ramp = |value| ramp(value, sample_rate);
        Self {
            sine: ramp(patch.sine),
            triangle: ramp(patch.triangle),
            saw: ramp(patch.saw),
            square: ramp(patch.square),
            noise: ramp(patch.noise),
            sub: ramp(patch.sub),
            harmonics: ramp(patch.harmonics),
            pulse_width: ramp(patch.pulse_width),
            detune_cents: ramp(patch.detune_cents),
            sub_octave: patch.sub_octave,
        }
    }

    fn apply(&mut self, patch: &SourcePatch, snap: bool) {
        self.sine.set(patch.sine, snap);
        self.triangle.set(patch.triangle, snap);
        self.saw.set(patch.saw, snap);
        self.square.set(patch.square, snap);
        self.noise.set(patch.noise, snap);
        self.sub.set(patch.sub, snap);
        self.harmonics.set(patch.harmonics, snap);
        self.pulse_width.set(patch.pulse_width, snap);
        self.detune_cents.set(patch.detune_cents, snap);
        self.sub_octave = patch.sub_octave;
    }

    fn advance(&mut self) {
        for ramp in [
            &mut self.sine,
            &mut self.triangle,
            &mut self.saw,
            &mut self.square,
            &mut self.noise,
            &mut self.sub,
            &mut self.harmonics,
            &mut self.pulse_width,
            &mut self.detune_cents,
        ] {
            ramp.next();
        }
    }

    /// This sample's settings, moved by the LFOs' pulse width, harmonics and noise offsets.
    pub fn settings(&self, pulse_width: f32, harmonics: f32, noise: f32) -> SourceSettings {
        let harmonics = (self.harmonics.value() + harmonics).clamp(0.0, 1.0);
        SourceSettings {
            sine: self.sine.value(),
            triangle: self.triangle.value(),
            saw: self.saw.value(),
            square: self.square.value(),
            noise: (self.noise.value() + noise).clamp(0.0, 1.0),
            sub: self.sub.value(),
            harmonic_ratio: crate::harmonic_sine::ratio(harmonics),
            pulse_shape: pulse_shape(self.pulse_width.value() + pulse_width),
            sub_factor: self.sub_octave.factor(),
            detune_cents: self.detune_cents.value(),
        }
    }
}

/// The high-pass has no key tracking or modulation, so every voice shares its coefficients.
pub(crate) struct HighPassControls {
    cutoff_octaves: Smoother,
    resonance: Smoother,
    pub coefficients: MultiCoefficients,
    sample_rate: f32,
}

impl HighPassControls {
    fn new(patch: &Patch, sample_rate: f32) -> Self {
        let high_pass = &patch.high_pass;
        Self {
            cutoff_octaves: ramp(high_pass.cutoff_hz.log2(), sample_rate),
            resonance: ramp(high_pass.resonance, sample_rate),
            coefficients: high_pass_coefficients(
                high_pass.cutoff_hz,
                high_pass.resonance,
                sample_rate,
            ),
            sample_rate,
        }
    }

    fn apply(&mut self, patch: &Patch, snap: bool) {
        let high_pass = &patch.high_pass;
        self.cutoff_octaves.set(high_pass.cutoff_hz.log2(), snap);
        self.resonance.set(high_pass.resonance, snap);
        if snap {
            self.coefficients =
                high_pass_coefficients(high_pass.cutoff_hz, high_pass.resonance, self.sample_rate);
        }
    }

    fn advance(&mut self) {
        if self.cutoff_octaves.is_moving() || self.resonance.is_moving() {
            self.cutoff_octaves.next();
            self.resonance.next();
            self.coefficients = high_pass_coefficients(
                self.cutoff_octaves.value().exp2(),
                self.resonance.value(),
                self.sample_rate,
            );
        }
    }
}

pub(crate) fn high_pass_coefficients(
    cutoff_hz: f32,
    resonance: f32,
    sample_rate: f32,
) -> MultiCoefficients {
    MultiCoefficients::new(
        FilterMode::HighPass,
        Slope::Db12,
        cutoff_hz,
        resonance,
        sample_rate,
    )
}

pub(crate) struct LowPassControls {
    pub slope: Slope,
    pub cutoff_octaves: Smoother,
    pub resonance: Smoother,
    pub envelope_octaves: Smoother,
    pub key_tracking: Smoother,
    pub velocity: Smoother,
    pub sustain: Smoother,
    pub envelope: EnvelopeRates,
    envelope_patch: EnvelopePatch,
    sample_rate: f32,
    pub min_octaves: f32,
    pub max_octaves: f32,
}

impl LowPassControls {
    fn new(patch: &LowPassPatch, sample_rate: f32) -> Self {
        let ramp = |value| ramp(value, sample_rate);
        let max_hz = limits::FILTER_MAX_NYQUIST * sample_rate / 2.0;
        Self {
            slope: patch.slope,
            cutoff_octaves: ramp(patch.cutoff_hz.log2()),
            resonance: ramp(patch.resonance),
            envelope_octaves: ramp(patch.envelope_octaves),
            key_tracking: ramp(patch.key_tracking),
            velocity: ramp(patch.velocity),
            sustain: ramp(patch.envelope.sustain),
            envelope: EnvelopeRates::new(&patch.envelope, sample_rate),
            envelope_patch: patch.envelope,
            sample_rate,
            min_octaves: limits::FILTER_MIN_HZ.log2(),
            max_octaves: max_hz.max(limits::FILTER_MIN_HZ).log2(),
        }
    }

    fn apply(&mut self, patch: &LowPassPatch, snap: bool) {
        self.slope = patch.slope;
        self.cutoff_octaves.set(patch.cutoff_hz.log2(), snap);
        self.resonance.set(patch.resonance, snap);
        self.envelope_octaves.set(patch.envelope_octaves, snap);
        self.key_tracking.set(patch.key_tracking, snap);
        self.velocity.set(patch.velocity, snap);
        self.sustain.set(patch.envelope.sustain, snap);
        if patch.envelope != self.envelope_patch {
            self.envelope = EnvelopeRates::new(&patch.envelope, self.sample_rate);
            self.envelope_patch = patch.envelope;
        }
    }

    fn advance(&mut self) {
        for ramp in [
            &mut self.cutoff_octaves,
            &mut self.resonance,
            &mut self.envelope_octaves,
            &mut self.key_tracking,
            &mut self.velocity,
            &mut self.sustain,
        ] {
            ramp.next();
        }
    }

    /// The cutoff in octaves (log2 Hz) for a note at `key`, before the envelope and the LFOs.
    pub fn base_octaves(&self, key: f32) -> f32 {
        let octaves_from_centre = (key - limits::KEY_CENTRE) / 12.0;
        self.cutoff_octaves.value() + self.key_tracking.value() * octaves_from_centre
    }
}

pub(crate) struct AmpControls {
    pub envelope: EnvelopeRates,
    pub sustain: Smoother,
    pub velocity: Smoother,
    envelope_patch: EnvelopePatch,
    sample_rate: f32,
}

impl AmpControls {
    fn new(patch: &AmpPatch, sample_rate: f32) -> Self {
        Self {
            envelope: EnvelopeRates::new(&patch.envelope, sample_rate),
            sustain: ramp(patch.envelope.sustain, sample_rate),
            velocity: ramp(patch.velocity, sample_rate),
            envelope_patch: patch.envelope,
            sample_rate,
        }
    }

    fn apply(&mut self, patch: &AmpPatch, snap: bool) {
        self.sustain.set(patch.envelope.sustain, snap);
        self.velocity.set(patch.velocity, snap);
        if patch.envelope != self.envelope_patch {
            self.envelope = EnvelopeRates::new(&patch.envelope, self.sample_rate);
            self.envelope_patch = patch.envelope;
        }
    }

    fn advance(&mut self) {
        self.sustain.next();
        self.velocity.next();
    }
}

pub(crate) struct RouteControls {
    pub target: LfoTarget,
    pub depth: Smoother,
}

pub(crate) struct LfoControls {
    pub wave: LfoWave,
    pub key_sync: bool,
    /// Cycles per sample.
    pub increment: f64,
    /// Cycles a jump in the wave takes.
    pub edge: f32,
    pub fade_seconds: f32,
    pub routes: [RouteControls; ROUTES],
    /// The LFO every voice shares when `key_sync` is off.
    pub free: LfoState,
    rate_hz: f32,
    sync_beats: Option<f32>,
    tempo_bpm: f32,
    sample_rate: f32,
}

impl LfoControls {
    fn new(patch: &LfoPatch, index: usize, sample_rate: f32) -> Self {
        let mut controls = Self {
            wave: patch.wave,
            key_sync: patch.key_sync,
            increment: 0.0,
            edge: 0.0,
            fade_seconds: patch.fade,
            routes: patch.routes.map(|route| RouteControls {
                target: route.target,
                depth: ramp(route.depth, sample_rate),
            }),
            free: LfoState::new(0x5eed_0f00 ^ index as u32),
            rate_hz: patch.rate_hz,
            sync_beats: patch.sync.then_some(patch.sync_beats),
            tempo_bpm: 120.0,
            sample_rate,
        };
        controls.update_increment();
        controls
    }

    fn apply(&mut self, patch: &LfoPatch, snap: bool) {
        self.wave = patch.wave;
        self.key_sync = patch.key_sync;
        self.fade_seconds = patch.fade;
        for (controls, route) in self.routes.iter_mut().zip(&patch.routes) {
            controls.target = route.target;
            controls.depth.set(route.depth, snap);
        }
        self.rate_hz = patch.rate_hz;
        self.sync_beats = patch.sync.then_some(patch.sync_beats);
        self.update_increment();
    }

    fn set_tempo(&mut self, bpm: f32) {
        self.tempo_bpm = limits::TEMPO_BPM.clamp(bpm);
        self.update_increment();
    }

    fn update_increment(&mut self) {
        let hz = match self.sync_beats {
            Some(beats) => self.tempo_bpm / 60.0 / beats,
            None => self.rate_hz,
        };
        self.increment = hz as f64 / self.sample_rate as f64;
        self.edge = hz * EDGE_SECONDS;
    }

    /// Whether any route moves anything, or is still gliding to or from doing so.
    pub fn is_active(&self) -> bool {
        self.routes.iter().any(|route| {
            route.target != LfoTarget::Off
                && (route.depth.value() != 0.0 || route.depth.target() != 0.0)
        })
    }

    fn advance(&mut self) {
        for route in &mut self.routes {
            route.depth.next();
        }
        self.free.advance(self.increment);
    }
}

/// The voice's transposition and bend range.
pub(crate) struct VoiceControls {
    /// The octave transposition in semitones.
    pub transpose: f32,
    pub bend_range: f32,
}

impl VoiceControls {
    fn new(patch: &Patch) -> Self {
        let voice = &patch.voice;
        Self {
            transpose: 12.0 * voice.octave as f32,
            bend_range: voice.bend_semitones,
        }
    }
}

//! The voice-wide modulators: a pitch envelope, and an LFO with a delay and a fade-in. Their
//! settings ([`VoiceControls`]) are shared by all voices; each voice runs its own
//! ([`VoiceModulators`]), or follows the shared free-running LFO when retrigger is off. Which
//! chains they act on is up to the synth.

use fx_core::smoothing::Smoother;

use crate::lfo::Lfo;
use crate::limits;
use crate::patch::{LfoPatch, LfoWaveform, VoicePatch};
use crate::pitch_envelope::{PitchEnvelope, PitchEnvelopeRates};
use crate::smoothing::{self, ramp};

/// The pitch envelope and LFO settings, shared by all voices.
pub struct VoiceControls {
    pitch_envelope: PitchEnvelopeRates,
    /// Semitones.
    pitch_amount: Smoother,
    lfo: LfoControls,
    /// The attack and decay `pitch_envelope` was worked out for.
    pitch_times: (f32, f32),
    sample_rate: f32,
}

impl VoiceControls {
    pub fn new(patch: &VoicePatch, sample_rate: f32) -> Self {
        let envelope = patch.pitch_envelope;
        Self {
            pitch_envelope: PitchEnvelopeRates::new(&envelope, sample_rate),
            pitch_amount: ramp(envelope.amount, sample_rate),
            lfo: LfoControls::new(&patch.lfo, sample_rate),
            pitch_times: (envelope.attack, envelope.decay),
            sample_rate,
        }
    }

    pub fn apply(&mut self, patch: &VoicePatch, snap: bool) {
        let envelope = patch.pitch_envelope;
        let times = (envelope.attack, envelope.decay);
        if times != self.pitch_times {
            self.pitch_envelope = PitchEnvelopeRates::new(&envelope, self.sample_rate);
            self.pitch_times = times;
        }
        self.pitch_amount.set(envelope.amount, snap);
        self.lfo.apply(&patch.lfo, snap);
    }

    pub fn set_tempo(&mut self, bpm: f32) {
        self.lfo.set_tempo(bpm);
    }

    pub fn advance(&mut self) {
        self.pitch_amount.next();
        self.lfo.advance();
    }
}

struct LfoControls {
    waveform: LfoWaveform,
    retrigger: bool,
    /// Cycles per sample.
    increment: f64,
    delay_samples: f32,
    fade_samples: f32,
    /// Cents.
    pitch: Smoother,
    amplitude: Smoother,
    index: Smoother,
    /// The LFO all voices share when `retrigger` is off.
    free: Lfo,
    rate_hz: f32,
    sync_beats: Option<f32>,
    tempo_bpm: f32,
    sample_rate: f32,
}

impl LfoControls {
    fn new(patch: &LfoPatch, sample_rate: f32) -> Self {
        let ramp = |value| smoothing::ramp(value, sample_rate);
        let mut controls = Self {
            waveform: patch.waveform,
            retrigger: patch.retrigger,
            increment: 0.0,
            delay_samples: patch.delay * sample_rate,
            fade_samples: patch.fade * sample_rate,
            pitch: ramp(patch.pitch_cents),
            amplitude: ramp(patch.amplitude),
            index: ramp(patch.index),
            free: Lfo::new(0x05ee_d1f0),
            rate_hz: patch.rate_hz,
            sync_beats: patch.sync.then_some(patch.sync_beats),
            tempo_bpm: 120.0,
            sample_rate,
        };
        controls.update_increment();
        controls
    }

    fn apply(&mut self, patch: &LfoPatch, snap: bool) {
        self.waveform = patch.waveform;
        self.retrigger = patch.retrigger;
        self.delay_samples = patch.delay * self.sample_rate;
        self.fade_samples = patch.fade * self.sample_rate;
        self.pitch.set(patch.pitch_cents, snap);
        self.amplitude.set(patch.amplitude, snap);
        self.index.set(patch.index, snap);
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
    }

    /// Whether any depth is (or is gliding away from) non-zero.
    fn is_active(&self) -> bool {
        [&self.pitch, &self.amplitude, &self.index]
            .into_iter()
            .any(is_moving_or_on)
    }

    /// 0..1 depth multiplier `samples` after a note started: 0 during the delay, then a
    /// linear fade-in.
    fn fade_in(&self, samples: f32) -> f32 {
        let past_delay = samples - self.delay_samples;
        if past_delay < 0.0 {
            0.0
        } else if past_delay >= self.fade_samples {
            1.0
        } else {
            past_delay / self.fade_samples
        }
    }

    fn advance(&mut self) {
        self.pitch.next();
        self.amplitude.next();
        self.index.next();
        self.free.advance(self.increment);
    }
}

/// Whether a depth is non-zero, or gliding to or from zero.
pub fn is_moving_or_on(depth: &Smoother) -> bool {
    depth.value() != 0.0 || depth.target() != 0.0
}

/// What the LFO does to the chains it acts on this sample.
#[derive(Clone, Copy, Debug)]
pub struct LfoOutput {
    /// The LFO's value, -1..1, times its fade-in.
    pub swing: f32,
    /// Pitch offset in semitones.
    pub vibrato: f32,
    /// Gain from tremolo.
    pub tremolo: f32,
    /// Factor on the modulation depths.
    pub index: f32,
}

/// One voice's pitch envelope and LFO.
#[derive(Clone, Copy, Debug)]
pub struct VoiceModulators {
    pitch_envelope: PitchEnvelope,
    lfo: Lfo,
    /// Samples since the note started, for the LFO's delay and fade-in.
    lfo_age: u32,
}

impl Default for VoiceModulators {
    fn default() -> Self {
        Self {
            pitch_envelope: PitchEnvelope::DONE,
            lfo: Lfo::new(0),
            lfo_age: 0,
        }
    }
}

impl VoiceModulators {
    /// A new note from silence, with an LFO seeded by `seed`.
    pub fn start(&mut self, seed: u32) {
        self.lfo = Lfo::new(seed);
        self.restart();
    }

    /// A retriggered note: the pitch envelope and the LFO start over.
    pub fn restart(&mut self) {
        self.pitch_envelope.start();
        self.lfo.restart();
        self.lfo_age = 0;
    }

    /// Advances the pitch envelope and the LFO, and returns the pitch envelope's offset in
    /// semitones and what the LFO does, if it acts at all. `own_depth` tells whether a depth
    /// the synth adds itself is (or glides from or to) non-zero.
    pub fn next(&mut self, controls: &VoiceControls, own_depth: bool) -> (f32, Option<LfoOutput>) {
        let envelope = self.pitch_envelope.next(&controls.pitch_envelope);
        let pitch = controls.pitch_amount.value() * envelope;

        let lfo = &controls.lfo;
        let age = self.lfo_age as f32;
        let source = if lfo.retrigger { self.lfo } else { lfo.free };
        self.lfo.advance(lfo.increment);
        self.lfo_age = self.lfo_age.saturating_add(1);
        let fade = lfo.fade_in(age);
        if !(lfo.is_active() || own_depth) || fade == 0.0 {
            return (pitch, None);
        }
        let value = source.value(lfo.waveform);
        let swing = value * fade;
        let output = LfoOutput {
            swing,
            vibrato: lfo.pitch.value() * swing / 100.0,
            tremolo: 1.0 + lfo.amplitude.value() * fade * (value - 1.0) / 2.0,
            index: 1.0 + lfo.index.value() * swing,
        };
        (pitch, Some(output))
    }
}

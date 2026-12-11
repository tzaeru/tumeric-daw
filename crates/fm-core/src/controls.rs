//! The patch as the voices see it: continuous values ramped per sample, derived values computed
//! once per patch change instead of per voice.

use fx_core::smoothing::Smoother;

use crate::envelope::EnvelopeRates;
use crate::input::InputControls;
use crate::limits;
use crate::patch::{
    ChainPatch, ChainSelect, EnvelopePatch, ModulatorPatch, OperatorPatch, Patch, PitchMode,
};
use crate::routing::{Reach, Routing};
use crate::smoothing;
use crate::voice_filter::FilterControls;
use crate::voice_modulation::VoiceControls;
use crate::waveform::Waveform;

pub(crate) struct Controls {
    pub chains: [ChainControls; 2],
    pub filter: FilterControls,
    pub voice: VoiceControls,
    /// The chains the pitch envelope and the LFO act on.
    pub pitch_chains: ChainSelect,
    pub lfo_chains: ChainSelect,
    /// Which operators run this sample. A carrier counts as heard while its chain fades out.
    pub reach: Reach,
    pub inverse_sample_rate: f64,
    bend_semitones: f32,
}

impl Controls {
    pub fn new(patch: &Patch, sample_rate: f32) -> Self {
        let mut controls = Self {
            chains: patch
                .chains
                .map(|chain| ChainControls::new(&chain, sample_rate)),
            filter: FilterControls::new(&patch.filter, sample_rate),
            voice: VoiceControls::new(&patch.voice, sample_rate),
            pitch_chains: patch.voice.pitch_envelope.chains,
            lfo_chains: patch.voice.lfo.chains,
            reach: Reach::default(),
            inverse_sample_rate: 1.0 / sample_rate as f64,
            bend_semitones: 0.0,
        };
        controls.update_reach();
        controls
    }

    pub fn apply(&mut self, patch: &Patch, snap: bool) {
        for (controls, chain) in self.chains.iter_mut().zip(&patch.chains) {
            controls.apply(chain, self.bend_semitones, snap);
        }
        self.filter.apply(&patch.filter, snap);
        self.voice.apply(&patch.voice, snap);
        self.pitch_chains = patch.voice.pitch_envelope.chains;
        self.lfo_chains = patch.voice.lfo.chains;
    }

    pub fn set_tempo(&mut self, bpm: f32) {
        self.voice.set_tempo(bpm);
    }

    /// `amount` is -1..1 of the bend range.
    pub fn set_pitch_bend(&mut self, amount: f32) {
        self.bend_semitones = amount.clamp(-1.0, 1.0) * limits::PITCH_BEND_SEMITONES;
        for chain in &mut self.chains {
            chain.update_pitch(self.bend_semitones, false);
        }
    }

    pub fn advance(&mut self) {
        for chain in &mut self.chains {
            chain.advance();
        }
        self.filter.advance();
        self.voice.advance();
        self.update_reach();
    }

    fn update_reach(&mut self) {
        let [one, two] = &self.chains;
        self.reach = Routing {
            carriers: [one.is_audible(), two.is_audible()],
            a_enabled: [one.mod_a.enabled, two.mod_a.enabled],
            b_enabled: [one.mod_b.enabled, two.mod_b.enabled],
            carrier_sources: [one.carrier_input.sources, two.carrier_input.sources],
            a_sources: [one.mod_a_input.sources, two.mod_a_input.sources],
        }
        .reach();
    }
}

pub(crate) struct ChainControls {
    /// Fades the chain in and out when it is switched on or off.
    pub gain: Smoother,
    /// Multiplier of the key frequency: transpose, fine tune and pitch bend.
    pub pitch: Smoother,
    pub carrier: OperatorControls,
    pub carrier_input: InputControls,
    pub mod_a: ModulatorControls,
    pub mod_a_input: InputControls,
    pub mod_b: ModulatorControls,
    transpose_semitones: f32,
}

impl ChainControls {
    fn new(patch: &ChainPatch, sample_rate: f32) -> Self {
        let ramp = |value| smoothing::ramp(value, sample_rate);
        let mut controls = Self {
            gain: ramp(0.0),
            pitch: ramp(1.0),
            carrier: OperatorControls::new(&patch.carrier, sample_rate),
            carrier_input: InputControls::new(&patch.carrier_input, sample_rate),
            mod_a: ModulatorControls::new(&patch.mod_a, sample_rate),
            mod_a_input: InputControls::new(&patch.mod_a_input, sample_rate),
            mod_b: ModulatorControls::new(&patch.mod_b, sample_rate),
            transpose_semitones: 0.0,
        };
        controls.apply(patch, 0.0, true);
        controls
    }

    fn apply(&mut self, patch: &ChainPatch, bend_semitones: f32, snap: bool) {
        self.gain.set(if patch.enabled { 1.0 } else { 0.0 }, snap);
        self.transpose_semitones = patch.transpose_semitones as f32 + patch.fine_tune_cents / 100.0;
        self.update_pitch(bend_semitones, snap);
        self.carrier.apply(&patch.carrier, snap);
        self.carrier_input.apply(&patch.carrier_input, snap);
        self.mod_a.apply(&patch.mod_a, snap);
        self.mod_a_input.apply(&patch.mod_a_input, snap);
        self.mod_b.apply(&patch.mod_b, snap);
    }

    fn update_pitch(&mut self, bend_semitones: f32, snap: bool) {
        let semitones = self.transpose_semitones + bend_semitones;
        self.pitch.set((semitones / 12.0).exp2(), snap);
    }

    /// Whether the chain makes sound, or is still fading out.
    pub fn is_audible(&self) -> bool {
        self.gain.value() > 0.0 || self.gain.target() > 0.0
    }

    fn advance(&mut self) {
        self.gain.next();
        self.pitch.next();
        self.carrier.advance();
        self.carrier_input.advance();
        self.mod_a.operator.advance();
        self.mod_a_input.advance();
        self.mod_b.operator.advance();
    }
}

pub(crate) struct ModulatorControls {
    pub enabled: bool,
    pub operator: OperatorControls,
}

impl ModulatorControls {
    fn new(patch: &ModulatorPatch, sample_rate: f32) -> Self {
        Self {
            enabled: patch.enabled,
            operator: OperatorControls::new(&patch.operator, sample_rate),
        }
    }

    fn apply(&mut self, patch: &ModulatorPatch, snap: bool) {
        self.enabled = patch.enabled;
        self.operator.apply(&patch.operator, snap);
    }
}

pub struct OperatorControls {
    pub waveform: Waveform,
    pub pitch_mode: PitchMode,
    /// Ratio to the note frequency (ratio mode) or Hz (fixed mode), detune included.
    pub pitch: Smoother,
    pub shape: Smoother,
    pub level: Smoother,
    pub feedback: Smoother,
    pub sustain: Smoother,
    pub velocity_sensitivity: Smoother,
    pub key_level: Smoother,
    pub key_rate: f32,
    pub envelope: EnvelopeRates,
    /// Changes whenever `envelope` does, so voices know to rescale their copies.
    pub envelope_revision: u32,
    envelope_patch: EnvelopePatch,
    sample_rate: f32,
}

impl OperatorControls {
    pub fn new(patch: &OperatorPatch, sample_rate: f32) -> Self {
        let ramp = |value| smoothing::ramp(value, sample_rate);
        Self {
            waveform: patch.waveform,
            pitch_mode: patch.pitch_mode,
            pitch: ramp(pitch_target(patch)),
            shape: ramp(patch.shape),
            level: ramp(patch.level),
            feedback: ramp(patch.feedback),
            sustain: ramp(patch.envelope.sustain),
            velocity_sensitivity: ramp(patch.velocity_sensitivity),
            key_level: ramp(patch.key_level),
            key_rate: patch.key_rate,
            envelope: EnvelopeRates::new(&patch.envelope, sample_rate),
            envelope_revision: 0,
            envelope_patch: patch.envelope,
            sample_rate,
        }
    }

    pub fn apply(&mut self, patch: &OperatorPatch, snap: bool) {
        let mode_changed = patch.pitch_mode != self.pitch_mode;
        self.waveform = patch.waveform;
        self.pitch_mode = patch.pitch_mode;
        // Gliding between a ratio and a frequency in Hz would be meaningless.
        self.pitch.set(pitch_target(patch), snap || mode_changed);
        self.shape.set(patch.shape, snap);
        self.level.set(patch.level, snap);
        self.feedback.set(patch.feedback, snap);
        self.sustain.set(patch.envelope.sustain, snap);
        self.velocity_sensitivity
            .set(patch.velocity_sensitivity, snap);
        self.key_level.set(patch.key_level, snap);
        self.key_rate = patch.key_rate;
        if patch.envelope != self.envelope_patch {
            self.envelope_patch = patch.envelope;
            self.envelope = EnvelopeRates::new(&patch.envelope, self.sample_rate);
            self.envelope_revision = self.envelope_revision.wrapping_add(1);
        }
    }

    /// The frequency for a note at `note_hz`: a ratio of it, or fixed.
    pub fn hz(&self, note_hz: f32) -> f32 {
        match self.pitch_mode {
            PitchMode::Ratio => note_hz * self.pitch.value(),
            PitchMode::Fixed => self.pitch.value(),
        }
    }

    /// The gain before the envelope: level, velocity and amplitude modulation.
    pub fn gain(&self, velocity: f32, amplitude: f32) -> f32 {
        let velocity_gain = 1.0 - self.velocity_sensitivity.value() * (1.0 - velocity);
        self.level.value() * velocity_gain * (1.0 + amplitude)
    }

    pub fn advance(&mut self) {
        self.pitch.next();
        self.shape.next();
        self.level.next();
        self.feedback.next();
        self.sustain.next();
        self.velocity_sensitivity.next();
        self.key_level.next();
    }
}

fn pitch_target(patch: &OperatorPatch) -> f32 {
    let detune = (patch.detune_cents / 1200.0).exp2();
    match patch.pitch_mode {
        PitchMode::Ratio => patch.ratio() * detune,
        PitchMode::Fixed => patch.fixed_hz * detune,
    }
}

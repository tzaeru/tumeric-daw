//! A chain's heard oscillator: one operator's settings played by up to seven copies, detuned
//! and spread in stereo. The copies share one envelope and one input box, so a Mod drives
//! them all alike; each keeps its own phase and feedback.
//!
//! A single copy starts at phase 0 like any operator. With more, every copy after the first
//! starts at a random phase, as free-running analog oscillators would, so the copies never
//! start in step and flange.

use std::f32::consts::TAU;

use fm_core::parts::{Envelope, ModInput, OperatorControls, Oscillator};
use fx_core::rng::Rng;

use crate::controls::UnisonControls;
use crate::limits::MAX_UNISON;

#[derive(Clone, Copy, Debug)]
struct OscillatorCopy {
    oscillator: Oscillator,
    /// Cycles added to the phase: where this copy starts.
    start_phase: f64,
    /// The last two enveloped outputs, for averaged feedback as in an operator.
    history: [f32; 2],
}

impl OscillatorCopy {
    fn new(seed: u32, start_phase: f64) -> Self {
        Self {
            oscillator: Oscillator::new(seed),
            start_phase,
            history: [0.0; 2],
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct UnisonOscillator {
    copies: [OscillatorCopy; MAX_UNISON as usize],
    envelope: Envelope,
}

impl UnisonOscillator {
    pub fn new() -> Self {
        Self {
            copies: [OscillatorCopy::new(0, 0.0); MAX_UNISON as usize],
            envelope: Envelope::IDLE,
        }
    }

    pub fn start(&mut self, seed: u32) {
        let mut rng = Rng::new(seed);
        for (index, copy) in self.copies.iter_mut().enumerate() {
            let start_phase = if index == 0 {
                0.0
            } else {
                rng.next_unit() as f64
            };
            *copy = OscillatorCopy::new(rng.next_u32(), start_phase);
        }
        self.envelope = Envelope::IDLE;
        self.envelope.start();
    }

    pub fn retrigger(&mut self) {
        self.envelope.retrigger();
    }

    pub fn release(&mut self) {
        self.envelope.release();
    }

    pub fn is_idle(&self) -> bool {
        self.envelope.is_idle()
    }

    pub fn envelope_level(&self) -> f32 {
        self.envelope.level()
    }

    /// One stereo sample of every active copy, enveloped and scaled like an operator's output:
    /// `level · velocity gain · (1 + AM)`.
    pub fn process(
        &mut self,
        controls: &OperatorControls,
        unison: &UnisonControls,
        note_hz: f32,
        inverse_sample_rate: f64,
        velocity: f32,
        input: ModInput,
    ) -> [f32; 2] {
        let increment =
            controls.hz(note_hz) as f64 * inverse_sample_rate * (1.0 + input.frequency) as f64;
        let shape = (controls.shape.value() + input.shape).clamp(0.0, 1.0);
        let feedback = controls.feedback.value() * 0.5;
        let envelope = self
            .envelope
            .next(&controls.envelope, controls.sustain.value());
        let gain = controls.gain(velocity, input.amplitude);

        let mut output = [0.0; 2];
        for (copy, place) in self
            .copies
            .iter_mut()
            .zip(&unison.copies)
            .take(unison.voices)
        {
            let fed_back = feedback * (copy.history[0] + copy.history[1]);
            let phase = (input.phase_cycles + fed_back / TAU) as f64 + copy.start_phase;
            let wave = copy.oscillator.next(
                controls.waveform,
                increment * place.factor as f64,
                phase,
                shape,
            );
            let enveloped = wave * envelope;
            copy.history = [enveloped, copy.history[0]];
            let sample = enveloped * gain;
            output[0] += sample * place.left;
            output[1] += sample * place.right;
        }
        output
    }
}

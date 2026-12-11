//! One operator: oscillator, envelope and feedback, driven by its input box's `ModInput`.

use std::f32::consts::TAU;

use crate::controls::OperatorControls;
use crate::envelope::{Envelope, EnvelopeRates};
use crate::modulation::ModInput;
use crate::oscillator::{self, Oscillator};

#[derive(Clone, Copy, Debug)]
pub struct Operator {
    oscillator: Oscillator,
    envelope: Envelope,
    /// The last two enveloped outputs, for DX7-style averaged feedback.
    history: [f32; 2],
    /// The latest sample's shape, gain and output, for series stacks (`stacked`).
    last_shape: f32,
    last_gain: f32,
    last_output: f32,
    /// Envelope rates scaled for this note's key (Key Rate), and what they were scaled for.
    scaled_rates: Option<ScaledRates>,
}

#[derive(Clone, Copy, Debug)]
struct ScaledRates {
    revision: u32,
    speed_octaves: f32,
    rates: EnvelopeRates,
}

impl Operator {
    pub fn new(seed: u32) -> Self {
        Self {
            oscillator: Oscillator::new(seed),
            envelope: Envelope::IDLE,
            history: [0.0; 2],
            last_shape: 0.0,
            last_gain: 0.0,
            last_output: 0.0,
            scaled_rates: None,
        }
    }

    pub fn start(&mut self, seed: u32) {
        *self = Self::new(seed);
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

    /// `octaves` is the note's distance from C4 for keyboard scaling, already limited.
    pub fn process(
        &mut self,
        controls: &OperatorControls,
        note_hz: f32,
        inverse_sample_rate: f64,
        velocity: f32,
        input: ModInput,
        octaves: f32,
    ) -> f32 {
        let hz = controls.hz(note_hz);
        let increment = hz as f64 * inverse_sample_rate * (1.0 + input.frequency) as f64;
        let feedback = controls.feedback.value() * 0.5 * (self.history[0] + self.history[1]);
        let phase_offset = input.phase_cycles + feedback / TAU;
        let shape = (controls.shape.value() + input.shape).clamp(0.0, 1.0);

        let wave = self
            .oscillator
            .next(controls.waveform, increment, phase_offset as f64, shape);
        let rates = self.envelope_rates(controls, octaves);
        let envelope = self.envelope.next(&rates, controls.sustain.value());
        let enveloped = wave * envelope;
        self.history = [enveloped, self.history[0]];

        let mut gain = controls.gain(velocity, input.amplitude);
        let key_level = controls.key_level.value();
        if key_level != 0.0 {
            gain *= (key_level * octaves).exp2();
        }
        let output = enveloped * gain;
        self.last_shape = shape;
        self.last_gain = envelope * gain;
        self.last_output = output;
        output
    }

    /// The operator's envelope rates, sped up or slowed down for the note by Key Rate.
    fn envelope_rates(&mut self, controls: &OperatorControls, octaves: f32) -> EnvelopeRates {
        let speed_octaves = controls.key_rate * octaves;
        if speed_octaves == 0.0 {
            return controls.envelope;
        }
        match self.scaled_rates {
            Some(scaled)
                if scaled.revision == controls.envelope_revision
                    && scaled.speed_octaves == speed_octaves =>
            {
                scaled.rates
            }
            _ => {
                let rates = controls.envelope.scaled(speed_octaves.exp2());
                self.scaled_rates = Some(ScaledRates {
                    revision: controls.envelope_revision,
                    speed_octaves,
                    rates,
                });
                rates
            }
        }
    }

    /// The latest sample's output as if its lookup phase had been `offset` cycles further on:
    /// one step of a series stack, computed without touching this operator. The stacked
    /// phase's own speed, measured from `previous`, drives the band-limiting. Noise has no
    /// phase to move, so it gives its output unchanged.
    pub fn stacked(
        &self,
        controls: &OperatorControls,
        offset: f64,
        previous: &mut Option<f64>,
    ) -> f32 {
        let Some((lookup, own_step)) = self.oscillator.last() else {
            return self.last_output;
        };
        let lookup = lookup + offset;
        let dt = oscillator::step(*previous, lookup, own_step as f64);
        *previous = Some(lookup);
        match oscillator::periodic(controls.waveform, lookup, dt, self.last_shape) {
            Some(wave) => wave * self.last_gain,
            None => self.last_output,
        }
    }
}

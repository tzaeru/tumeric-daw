//! One note: both chains playing the same key, with the voice's pitch envelope, LFO and glide.

use crate::chain::ChainVoice;
use crate::controls::Controls;
use crate::input::{InputState, Source};
use crate::limits;
use crate::modulation::ModInput;
use crate::voice_filter::VoiceFilter;
use crate::voice_modulation::VoiceModulators;
use crate::voices::{Note, PlayingVoice};

#[derive(Clone, Copy, Debug)]
pub(crate) struct Voice {
    note: Note,
    chains: [ChainVoice; 2],
    carrier_inputs: [InputState; 2],
    a_inputs: [InputState; 2],
    modulators: VoiceModulators,
    filter: VoiceFilter,
}

impl Voice {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            note: Note::new(sample_rate),
            chains: [ChainVoice::new(); 2],
            carrier_inputs: [InputState::default(); 2],
            a_inputs: [InputState::default(); 2],
            modulators: VoiceModulators::default(),
            filter: VoiceFilter::new(sample_rate),
        }
    }

    /// Adds this voice's carrier outputs for one sample to the chain buses.
    ///
    /// Both B's run first, then both A's, then both carriers, each only if it reaches a heard
    /// carrier (`Controls::reach`). Each A and carrier combines its connected sources in its
    /// input box; a disabled A outputs that combined signal unchanged. The pitch envelope and
    /// the LFO act on the chains they select.
    pub fn render(&mut self, controls: &Controls, buses: &mut [f32; 2]) {
        let velocity = self.note.next_velocity();
        let reach = &controls.reach;
        let rate = controls.inverse_sample_rate;
        let modulation = self.voice_modulation(controls);
        let (key, base_hz) = self.note.next_pitch();
        let note_hz = [0, 1].map(|i| {
            let semitones = modulation.semitones[i];
            let hz = if semitones != 0.0 {
                base_hz * (semitones / 12.0).exp2()
            } else {
                base_hz
            };
            hz * controls.chains[i].pitch.value()
        });
        let octaves = octaves_from_c4(self.note.key());

        let mut b_outputs = [0.0; 2];
        for i in 0..2 {
            if reach.b[i] {
                b_outputs[i] = self.chains[i].mod_b.process(
                    &controls.chains[i].mod_b.operator,
                    note_hz[i],
                    rate,
                    velocity,
                    ModInput::NONE,
                    octaves,
                );
            }
        }

        let mut a_outputs = [0.0; 2];
        for i in 0..2 {
            if !reach.a[i] {
                continue;
            }
            let b_sources = [0, 1].map(|j| Source {
                output: b_outputs[j],
                oscillator: reach.b[j]
                    .then(|| (&self.chains[j].mod_b, &controls.chains[j].mod_b.operator)),
            });
            let input = &controls.chains[i].mod_a_input;
            let combined = input.combine(b_sources, &mut self.a_inputs[i]);
            let a = &controls.chains[i].mod_a;
            a_outputs[i] = if a.enabled {
                self.chains[i].mod_a.process(
                    &a.operator,
                    note_hz[i],
                    rate,
                    velocity,
                    modulation.scale_index(i, input.drive(combined)),
                    octaves,
                )
            } else {
                combined
            };
        }

        let mut carrier_outputs = [0.0; 2];
        for i in 0..2 {
            if !reach.carriers[i] {
                continue;
            }
            let a_sources = [0, 1].map(|j| Source {
                output: a_outputs[j],
                oscillator: (reach.a[j] && controls.chains[j].mod_a.enabled)
                    .then(|| (&self.chains[j].mod_a, &controls.chains[j].mod_a.operator)),
            });
            let input = &controls.chains[i].carrier_input;
            let combined = input.combine(a_sources, &mut self.carrier_inputs[i]);
            let output = self.chains[i].carrier.process(
                &controls.chains[i].carrier,
                note_hz[i],
                rate,
                velocity,
                modulation.scale_index(i, input.drive(combined)),
                octaves,
            );
            carrier_outputs[i] = output * modulation.tremolo[i];
        }

        if controls.filter.is_active() {
            carrier_outputs = self.filter.process(
                &controls.filter,
                key,
                velocity,
                carrier_outputs,
                reach.carriers,
            );
        } else {
            self.filter.bypass(&controls.filter);
        }
        for i in 0..2 {
            if reach.carriers[i] {
                buses[i] += carrier_outputs[i];
            }
        }
    }

    /// Advances the pitch envelope and the LFO, and returns what they do this sample.
    fn voice_modulation(&mut self, controls: &Controls) -> VoiceModulation {
        let mut modulation = VoiceModulation::default();
        let (pitch, lfo) = self.modulators.next(&controls.voice, false);
        for (i, semitones) in modulation.semitones.iter_mut().enumerate() {
            if controls.pitch_chains.includes(i) {
                *semitones += pitch;
            }
        }
        if let Some(lfo) = lfo {
            for i in (0..2).filter(|&i| controls.lfo_chains.includes(i)) {
                modulation.semitones[i] += lfo.vibrato;
                modulation.tremolo[i] = lfo.tremolo;
                modulation.index[i] = lfo.index;
            }
        }
        modulation
    }

    /// A released voice ends once every audible chain's carrier has finished.
    pub fn finish_if_silent(&mut self, controls: &Controls) {
        if self.note.is_held() {
            return;
        }
        let silent = self
            .chains
            .iter()
            .zip(&controls.chains)
            .filter(|(_, chain_controls)| chain_controls.is_audible())
            .all(|(chain, _)| chain.is_silent());
        if silent {
            self.note.deactivate();
        }
    }
}

impl PlayingVoice for Voice {
    fn note(&self) -> &Note {
        &self.note
    }

    fn note_mut(&mut self) -> &mut Note {
        &mut self.note
    }

    /// Carrier envelope level, the louder chain's.
    fn loudness(&self) -> f32 {
        self.chains
            .iter()
            .map(ChainVoice::loudness)
            .fold(0.0, f32::max)
    }

    /// Starts from silence with every oscillator at phase 0.
    fn start(&mut self, key: u8, velocity: f32, age: u64) {
        self.note.start(key, velocity, age);
        let seed = (age as u32).wrapping_mul(6);
        for (chain, offset) in self.chains.iter_mut().zip([0, 3]) {
            chain.start(seed.wrapping_add(offset));
        }
        self.carrier_inputs = [InputState::default(); 2];
        self.a_inputs = [InputState::default(); 2];
        self.modulators.start(seed.wrapping_add(6));
        self.filter.start();
    }

    fn retrigger(&mut self, key: u8, velocity: f32, age: u64, glide_samples: f32) {
        self.note.retrigger(key, velocity, age, glide_samples);
        self.chains.iter_mut().for_each(ChainVoice::retrigger);
        self.filter.retrigger();
        self.modulators.restart();
    }

    fn release(&mut self) {
        self.note.release();
        self.chains.iter_mut().for_each(ChainVoice::release);
        self.filter.release();
    }
}

/// What the pitch envelope and LFO do to each chain this sample.
struct VoiceModulation {
    /// Pitch offset in semitones.
    semitones: [f32; 2],
    /// Carrier gain from tremolo.
    tremolo: [f32; 2],
    /// Factor on every input box's depths.
    index: [f32; 2],
}

impl Default for VoiceModulation {
    fn default() -> Self {
        Self {
            semitones: [0.0; 2],
            tremolo: [1.0; 2],
            index: [1.0; 2],
        }
    }
}

impl VoiceModulation {
    fn scale_index(&self, chain: usize, input: ModInput) -> ModInput {
        let factor = self.index[chain];
        if factor == 1.0 {
            input
        } else {
            input.scaled(factor)
        }
    }
}

fn octaves_from_c4(key: u8) -> f32 {
    let range = limits::KEY_SCALING_OCTAVES;
    ((key as f32 - limits::KEY_SCALING_CENTRE) / 12.0).clamp(-range, range)
}

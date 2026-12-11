//! One note: the three chains at their pitches, the three filters, and the voice's pitch
//! envelope, LFO and glide.

use std::f32::consts::TAU;

use fm_core::parts::{
    ModInput, Note, Operator, PlayingVoice, VoiceModulators, hash_seed, is_moving_or_on,
};

use crate::controls::Controls;
use crate::filter::{FilterInput, FilterVoice};
use crate::limits::CHAINS;
use crate::unison::UnisonOscillator;

/// Once its oscillators have finished, a voice ends after this many samples in a row below
/// `QUIET_LEVEL`, so a resonant filter can ring out.
const QUIET_SAMPLES: u32 = 512;
const QUIET_LEVEL: f32 = 1e-5;
/// Seeds per voice: three Mods and three Oscs.
const SEEDS_PER_VOICE: u32 = 6;

#[derive(Clone, Copy, Debug)]
struct ChainVoice {
    osc: UnisonOscillator,
    modulator: Operator,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Voice {
    note: Note,
    chains: [ChainVoice; CHAINS],
    /// The Mods' previous outputs, for the stacks between them.
    mod_outputs: [f32; CHAINS],
    filters: [FilterVoice; CHAINS],
    modulators: VoiceModulators,
    /// Samples in a row below `QUIET_LEVEL` since the oscillators finished.
    quiet_samples: u32,
}

impl Voice {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            note: Note::new(sample_rate),
            chains: [ChainVoice {
                osc: UnisonOscillator::new(),
                modulator: Operator::new(0),
            }; CHAINS],
            mod_outputs: [0.0; CHAINS],
            filters: [FilterVoice::new(); CHAINS],
            modulators: VoiceModulators::default(),
            quiet_samples: 0,
        }
    }

    /// Adds this voice's stereo output for one sample to `output`.
    ///
    /// The Mods run first, each phase-modulated by the Mods it stacks (their previous
    /// samples); then each heard Osc, driven by the sum of its box's Mods; then each filter in
    /// use (or still ringing), fed by the Oscs routed to it and moved by its own box's Mods.
    /// Oscs routed nowhere go straight out.
    pub fn render(&mut self, controls: &Controls, output: &mut [f32; 2]) {
        let velocity = self.note.next_velocity();
        let rate = controls.inverse_sample_rate;
        let modulation = self.voice_modulation(controls);
        let (key, base_hz) = self.note.next_pitch();
        let note_hz: [f32; CHAINS] = std::array::from_fn(|i| {
            let semitones = modulation.semitones[i];
            let hz = if semitones != 0.0 {
                base_hz * (semitones / 12.0).exp2()
            } else {
                base_hz
            };
            hz * controls.chains[i].pitch.value()
        });

        let previous = self.mod_outputs;
        let mut mods = [0.0; CHAINS];
        for (i, (chain, out)) in controls.chains.iter().zip(&mut mods).enumerate() {
            if !chain.mod_enabled {
                continue;
            }
            let stacked: f32 = (0..CHAINS)
                .filter(|&k| k != i && chain.mod_sources[k])
                .map(|k| previous[k])
                .sum();
            let input = ModInput {
                phase_cycles: chain.stack.value() * stacked / TAU,
                ..ModInput::NONE
            };
            *out = self.chains[i].modulator.process(
                &chain.modulator,
                note_hz[i],
                rate,
                velocity,
                modulation.scale_index(i, input),
                0.0,
            );
        }
        self.mod_outputs = mods;
        let sum_of = |sources: &[bool; CHAINS]| -> f32 {
            sources
                .iter()
                .zip(&mods)
                .filter(|(on, _)| **on)
                .map(|(_, out)| out)
                .sum()
        };

        let mut into_filters = [[0.0; 2]; CHAINS];
        let mut direct = [0.0; 2];
        let mut oscillators_done = true;
        for (i, chain) in controls.chains.iter().enumerate() {
            if !chain.is_audible() {
                continue;
            }
            let input = chain.osc_depths.current().drive(sum_of(&chain.osc_sources));
            let osc = &mut self.chains[i].osc;
            let [left, right] = osc.process(
                &chain.osc,
                &chain.unison,
                note_hz[i],
                rate,
                velocity,
                modulation.scale_index(i, input),
            );
            oscillators_done &= osc.is_idle();
            let gain = chain.gain.value() * modulation.tremolo[i];
            let target = match chain.route {
                Some(filter) => &mut into_filters[filter],
                None => &mut direct,
            };
            target[0] += left * gain;
            target[1] += right * gain;
        }

        let mut sum = direct;
        let filter_hz = base_hz * controls.bend.value();
        for (f, filter) in self.filters.iter_mut().enumerate() {
            let filter_controls = &controls.filters[f];
            if !controls.filters_in_use[f] && !filter.is_ringing() {
                filter.idle(filter_controls);
                continue;
            }
            let input = FilterInput {
                key,
                note_hz: filter_hz,
                velocity,
                lfo_octaves: modulation.cutoff[f],
                modulation: sum_of(&filter_controls.sources),
            };
            let [left, right] = filter.process(filter_controls, into_filters[f], &input);
            sum[0] += left;
            sum[1] += right;
        }
        output[0] += sum[0];
        output[1] += sum[1];

        if oscillators_done && sum[0].abs() + sum[1].abs() < QUIET_LEVEL {
            self.quiet_samples = self.quiet_samples.saturating_add(1);
        } else {
            self.quiet_samples = 0;
        }
    }

    /// Advances the pitch envelope and the LFO, and returns what they do this sample.
    fn voice_modulation(&mut self, controls: &Controls) -> VoiceModulation {
        let mut modulation = VoiceModulation::default();
        let cutoff = &controls.lfo_cutoff;
        let (pitch, lfo) = self
            .modulators
            .next(&controls.voice, is_moving_or_on(cutoff));
        for (i, semitones) in modulation.semitones.iter_mut().enumerate() {
            if controls.pitch_chains.includes(i) {
                *semitones += pitch;
            }
        }
        if let Some(lfo) = lfo {
            let octaves = cutoff.value() * lfo.swing;
            for i in (0..CHAINS).filter(|&i| controls.lfo_chains.includes(i)) {
                modulation.semitones[i] += lfo.vibrato;
                modulation.tremolo[i] = lfo.tremolo;
                modulation.index[i] = lfo.index;
                modulation.cutoff[i] = octaves;
            }
        }
        modulation
    }

    /// A released voice ends once its heard oscillators have finished and the filters have
    /// rung out.
    pub fn finish_if_silent(&mut self) {
        if !self.note.is_held() && self.quiet_samples >= QUIET_SAMPLES {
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

    /// The loudest oscillator envelope.
    fn loudness(&self) -> f32 {
        self.chains
            .iter()
            .map(|chain| chain.osc.envelope_level())
            .fold(0.0, f32::max)
    }

    /// Starts from silence with every oscillator at its start phase and the filters empty.
    fn start(&mut self, key: u8, velocity: f32, age: u64) {
        self.note.start(key, velocity, age);
        self.quiet_samples = 0;
        let seed = (age as u32).wrapping_mul(SEEDS_PER_VOICE);
        for (index, chain) in self.chains.iter_mut().enumerate() {
            let index = index as u32;
            chain.modulator.start(hash_seed(seed.wrapping_add(index)));
            chain
                .osc
                .start(hash_seed(seed.wrapping_add(CHAINS as u32 + index)));
        }
        self.mod_outputs = [0.0; CHAINS];
        self.filters.iter_mut().for_each(FilterVoice::start);
        self.modulators.start(hash_seed(seed ^ 0x1f0));
    }

    /// Restarts the envelopes from where they are and keeps the oscillators and filters
    /// running.
    fn retrigger(&mut self, key: u8, velocity: f32, age: u64, glide_samples: f32) {
        self.note.retrigger(key, velocity, age, glide_samples);
        self.quiet_samples = 0;
        for chain in &mut self.chains {
            chain.modulator.retrigger();
            chain.osc.retrigger();
        }
        self.filters.iter_mut().for_each(FilterVoice::retrigger);
        self.modulators.restart();
    }

    fn release(&mut self) {
        self.note.release();
        for chain in &mut self.chains {
            chain.modulator.release();
            chain.osc.release();
        }
        self.filters.iter_mut().for_each(FilterVoice::release);
    }
}

/// What the pitch envelope and LFO do to each chain (and the filter of the same number) this
/// sample.
struct VoiceModulation {
    /// Pitch offset in semitones.
    semitones: [f32; CHAINS],
    /// Osc gain from tremolo.
    tremolo: [f32; CHAINS],
    /// Factor on the input box's depths and on the Mod's stack.
    index: [f32; CHAINS],
    /// Cutoff offset in octaves.
    cutoff: [f32; CHAINS],
}

impl Default for VoiceModulation {
    fn default() -> Self {
        Self {
            semitones: [0.0; CHAINS],
            tremolo: [1.0; CHAINS],
            index: [1.0; CHAINS],
            cutoff: [0.0; CHAINS],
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

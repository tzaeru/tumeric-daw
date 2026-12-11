//! One note: three oscillators with their envelopes, the filter with its envelope and LFO, and
//! the per-frame tricks.

use fx_core::smoothing::Smoother;

use crate::controls::Controls;
use crate::decimator::Cascade;
use crate::envelope::Envelope;
use crate::filter::{Model, VoiceFilter};
use crate::limits;
use crate::oscillator::{Oscillator, increment};
use crate::patch::{OSCILLATORS, SOURCES};
use crate::synth::MAX_OVERSAMPLING;
use crate::tricks::{self, FrameClock, Phases, TrickValues, glide, triangle};
use crate::waveform::Waveform;

/// Each oscillator's full-scale output. With the decimator's overshoot on the waveforms' edges
/// a full pulse peaks near 0.1 (-20 dBFS); the init patch's eight-note chord and a triad on
/// all three oscillators stay under -1 dBFS.
pub const OSCILLATOR_GAIN: f32 = 0.08;
/// The filter's cutoff follows its envelope, LFO and knob this often, in host samples.
const CONTROL_SAMPLES: u64 = 16;
/// A retriggered or stolen voice glides to its new velocity this fast.
const VELOCITY_GLIDE_MS: f32 = 3.0;

#[derive(Clone)]
pub(crate) struct Voice {
    active: bool,
    /// The gate is on: the key (or the arpeggio) holds the note.
    held: bool,
    key: u8,
    /// When the voice was last (re)triggered, for stealing the oldest.
    age: u64,
    oscillators: [Oscillator; OSCILLATORS],
    envelopes: [Envelope; OSCILLATORS],
    filter_envelope: Envelope,
    filter: VoiceFilter,
    /// Set when the cutoff must be worked out on the next sample, whatever the control tick.
    cutoff_due: bool,
    clock: FrameClock,
    phases: Phases,
    tricks: TrickValues,
    glide: Glide,
    velocity: Smoother,
}

impl Voice {
    /// `filter_input` is the voice's copy of the decimator's upper stages.
    pub fn new(filter_input: Cascade, sample_rate: f32) -> Self {
        Self {
            active: false,
            held: false,
            key: 0,
            age: 0,
            oscillators: [Oscillator::new(); OSCILLATORS],
            envelopes: [Envelope::SILENT; OSCILLATORS],
            filter_envelope: Envelope::SILENT,
            filter: VoiceFilter::new(filter_input),
            cutoff_due: true,
            clock: FrameClock::default(),
            phases: Phases::default(),
            tricks: TrickValues::default(),
            glide: Glide::default(),
            velocity: Smoother::new(1.0, sample_rate).with_time(VELOCITY_GLIDE_MS, sample_rate),
        }
    }

    /// Starts from silence with every oscillator at phase 0.
    pub fn start(&mut self, key: u8, velocity: f32, age: u64, noise_seed: u32) {
        for (i, oscillator) in self.oscillators.iter_mut().enumerate() {
            oscillator.reset(
                noise_seed
                    .wrapping_mul(i as u32 * 2 + 1)
                    .wrapping_add(i as u32),
            );
        }
        self.envelopes = [Envelope::SILENT; OSCILLATORS];
        self.filter_envelope = Envelope::SILENT;
        self.filter.reset();
        self.velocity.snap(velocity);
        self.retrigger(key, velocity, age);
    }

    /// Gate on from wherever the envelopes are, with the oscillators running on: a
    /// retriggered or stolen voice does not click.
    pub fn retrigger(&mut self, key: u8, velocity: f32, age: u64) {
        self.active = true;
        self.held = true;
        self.age = age;
        self.set_key(key);
        self.velocity.set_target(velocity);
        for envelope in &mut self.envelopes {
            envelope.gate_on();
        }
        self.filter_envelope.gate_on();
        self.clock.restart();
        self.phases = Phases::default();
        self.cutoff_due = true;
    }

    /// Plays `key` from now on, without restarting anything: an arpeggio step.
    pub fn set_key(&mut self, key: u8) {
        self.key = key;
        self.glide = Glide::to(key_hz(key));
    }

    /// Moves to `key` in `seconds`, linearly in frequency, without restarting anything.
    pub fn legato(&mut self, key: u8, seconds: f32, sample_rate: f32) {
        self.key = key;
        let now = self.clock.elapsed() as f32 / sample_rate;
        self.glide = Glide {
            from: self.glide.hz_at(now),
            to: key_hz(key),
            start: now,
            seconds,
        };
    }

    pub fn release(&mut self) {
        self.held = false;
        for envelope in &mut self.envelopes {
            envelope.gate_off();
        }
        self.filter_envelope.gate_off();
    }

    pub fn deactivate(&mut self) {
        self.active = false;
        self.held = false;
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn is_held(&self) -> bool {
        self.held
    }

    pub fn key(&self) -> u8 {
        self.key
    }

    pub fn age(&self) -> u64 {
        self.age
    }

    /// The loudest envelope of an enabled oscillator, for stealing the quietest released voice.
    pub fn loudness(&self, controls: &Controls) -> f32 {
        self.envelopes
            .iter()
            .zip(&controls.patch.oscillators)
            .filter(|(_, oscillator)| oscillator.enabled)
            .map(|(envelope, _)| envelope.level())
            .fold(0.0, f32::max)
    }

    /// Adds one host sample's output: the oscillators going straight out to `direct` at the
    /// oscillators' rate, the filter's output to `filtered` at the filter rate.
    pub fn render(&mut self, controls: &Controls, direct: &mut [f32], filtered: &mut [f32]) {
        let patch = &controls.patch;
        let sample_rate = controls.sample_rate;
        let elapsed = self.clock.elapsed();
        let seconds = (elapsed as f64 / sample_rate as f64) as f32;
        if let Some(time) = self.clock.tick(patch.tricks.frame_rate, sample_rate) {
            self.tricks = tricks::evaluate(&patch.tricks, time, &mut self.phases);
        }

        let cycles = controls.cycles_per_sample;
        for (envelope, oscillator) in self.envelopes.iter_mut().zip(&patch.oscillators) {
            envelope.advance(&oscillator.envelope, cycles);
        }
        self.filter_envelope.advance(&patch.filter.envelope, cycles);
        let velocity = self.velocity.next();

        let routed = controls.any_filtered;
        if routed {
            if self.cutoff_due || elapsed.is_multiple_of(CONTROL_SAMPLES) {
                self.update_filter(controls, seconds);
                self.cutoff_due = false;
            }
        } else if !self.filter.is_quiet() {
            // Nothing goes through it any more: drop its state, so the voice can end.
            self.filter.reset();
            self.cutoff_due = true;
        }

        let level = OSCILLATOR_GAIN * (1.0 - controls.velocity.value() * (1.0 - velocity));
        let pitch = self.glide.hz_at(seconds) * self.tricks.pitch * controls.bend;
        let mut increments = [0; OSCILLATORS];
        let mut pulse_widths = [0; OSCILLATORS];
        let mut waveforms = [Waveform::Pulse; OSCILLATORS];
        let mut direct_gains = [0.0; OSCILLATORS];
        let mut filter_gains = [0.0; OSCILLATORS];
        for (i, oscillator) in patch.oscillators.iter().enumerate() {
            let hz = (pitch * controls.ratios[i]).min(limits::MAX_OSCILLATOR_HZ);
            increments[i] = increment(hz, controls.internal_rate);
            pulse_widths[i] = pulse_register(oscillator.pulse_width, &self.tricks);
            waveforms[i] = self.tricks.waveform.unwrap_or(oscillator.waveform);
            if oscillator.enabled {
                let gain = self.envelopes[i].level() * controls.levels[i].value() * level;
                if oscillator.filtered {
                    filter_gains[i] = gain;
                } else {
                    direct_gains[i] = gain;
                }
            }
        }
        let sounding = std::array::from_fn::<bool, OSCILLATORS, _>(|i| {
            direct_gains[i] != 0.0 || filter_gains[i] != 0.0
        });
        let reads_noise = waveforms.map(|waveform| waveform == Waveform::Noise);
        let running = controls.running;
        let factor = direct.len();

        if !sounding.contains(&true) {
            // Silent, held or not: keep the phases moving without computing anything.
            for i in 0..OSCILLATORS {
                if running[i] {
                    self.oscillators[i].skip(increments[i], factor as u32, reads_noise[i]);
                }
            }
            if routed && !self.filter.is_quiet() {
                let silence = [0.0; MAX_OVERSAMPLING];
                self.run_filter(controls, &silence[..factor], filtered, true);
            }
            return;
        }

        // First the phases, then each oscillator's waveform over the whole block.
        let mut accumulators = [[0u32; MAX_OVERSAMPLING]; OSCILLATORS];
        let mut noise = [[0u16; MAX_OVERSAMPLING]; OSCILLATORS];
        let sync = patch.oscillators.map(|oscillator| oscillator.sync);
        let synced = (0..OSCILLATORS).any(|i| sync[i] && running[i] && running[SOURCES[i]]);
        if synced {
            for step in 0..factor {
                let rose = std::array::from_fn::<bool, OSCILLATORS, _>(|i| {
                    running[i] && self.oscillators[i].step(increments[i], reads_noise[i])
                });
                for i in 0..OSCILLATORS {
                    if sync[i] && rose[SOURCES[i]] {
                        self.oscillators[i].sync();
                    }
                    accumulators[i][step] = self.oscillators[i].accumulator();
                    noise[i][step] = self.oscillators[i].noise();
                }
            }
        } else {
            for (i, oscillator) in self.oscillators.iter_mut().enumerate() {
                if running[i] {
                    let noise = reads_noise[i].then_some(&mut noise[i][..factor]);
                    oscillator.run(increments[i], &mut accumulators[i][..factor], noise);
                }
            }
        }

        let mut filter_input = [0.0; MAX_OVERSAMPLING];
        let filter_input = &mut filter_input[..factor];
        let mut values = [0.0; MAX_OVERSAMPLING];
        let values = &mut values[..factor];
        for (i, oscillator) in patch.oscillators.iter().enumerate() {
            if !sounding[i] {
                continue;
            }
            let ring = oscillator
                .ring
                .then_some(&accumulators[SOURCES[i]][..factor]);
            let block = &accumulators[i][..factor];
            waveforms[i].render(block, ring, pulse_widths[i], &noise[i][..factor], values);
            for (gains, out) in [
                (direct_gains[i], &mut *direct),
                (filter_gains[i], &mut *filter_input),
            ] {
                if gains != 0.0 {
                    for (out, value) in out.iter_mut().zip(values.iter()) {
                        *out += value * gains;
                    }
                }
            }
        }
        if routed {
            let silent_input = filter_gains.iter().all(|&gain| gain == 0.0);
            if !(silent_input && self.filter.is_quiet()) {
                self.run_filter(controls, filter_input, filtered, silent_input);
            }
        }
    }

    fn run_filter(&mut self, controls: &Controls, input: &[f32], output: &mut [f32], silent: bool) {
        let mix = controls.mix;
        match controls.patch.filter.model {
            Model::Mos6581 => self.filter.process::<true>(input, output, mix, silent),
            Model::Mos8580 => self.filter.process::<false>(input, output, mix, silent),
        }
    }

    /// The cutoff from the knob, the filter envelope and the LFO, `seconds` into the note.
    fn update_filter(&mut self, controls: &Controls, seconds: f32) {
        let filter = &controls.patch.filter;
        let phase = self.phases.filter_lfo.at(filter.lfo_hz, seconds);
        let lfo = controls.lfo_depth.value() * triangle(phase);
        let envelope = controls.envelope_amount.value() * self.filter_envelope.level();
        let register = controls.cutoff.value() + envelope + lfo;
        let hz = filter.model.cutoff_hz(register);
        self.filter.set(hz, controls.q, controls.filter_rate);
    }

    /// A released voice ends once every enabled oscillator's envelope is at zero and the filter
    /// has rung out.
    pub fn finish_if_silent(&mut self, controls: &Controls) {
        if self.held {
            return;
        }
        let envelopes_done = self
            .envelopes
            .iter()
            .zip(&controls.patch.oscillators)
            .filter(|(_, oscillator)| oscillator.enabled)
            .all(|(envelope, _)| envelope.is_silent());
        if envelopes_done && self.filter.is_quiet() {
            self.deactivate();
        }
    }
}

/// The 12-bit pulse width register for a width of 0..1 plus the sweep.
fn pulse_register(width: f32, tricks: &TrickValues) -> u16 {
    let swept = width + tricks.pulse_offset;
    if tricks.pulse_wraps {
        ((swept * 4096.0) as i32).rem_euclid(4096) as u16
    } else {
        (swept.clamp(0.0, 1.0) * 4095.0).round() as u16
    }
}

/// Portamento: linear in frequency, from `from` at `start` seconds into the note to `to`.
#[derive(Clone, Copy, Debug, Default)]
struct Glide {
    from: f32,
    to: f32,
    start: f32,
    seconds: f32,
}

impl Glide {
    fn to(hz: f32) -> Self {
        Self {
            from: hz,
            to: hz,
            start: 0.0,
            seconds: 0.0,
        }
    }

    fn hz_at(&self, seconds: f32) -> f32 {
        glide(self.from, self.to, seconds - self.start, self.seconds)
    }
}

pub(crate) fn key_hz(key: u8) -> f32 {
    440.0 * ((key as f32 - 69.0) / 12.0).exp2()
}

//! One note: source, drive, high-pass, low-pass, amp and Phantom, its envelopes and LFOs.
//!
//! A voice runs in mono until Detune makes its source stereo, and then runs both channels.
//! Phantom measures the filtered signal before the amp, so its harmonics rise and fall with the
//! amp envelope exactly, and the voice is silent the moment that envelope ends.

use fm_core::parts::{Envelope, Note, PlayingVoice, hash_seed, key_hz};
use fx_core::svf::{CoefficientCache, FilterMode, MultiCoefficients, MultiFilter};
use fx_core::tremolo::pan_gains;

use crate::controls::Controls;
use crate::drive::DriveChannel;
use crate::lfo::{LfoState, Modulation, fade_in};
use crate::limits::{self, LFOS};
use crate::patch::LfoTarget;
use crate::phantom::PhantomVoice;
use crate::source::Source;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Voice {
    note: Note,
    source: Source,
    drive: [DriveChannel; 2],
    high_pass: [MultiFilter; 2],
    low_pass: [MultiFilter; 2],
    low_pass_cache: CoefficientCache,
    filter_envelope: Envelope,
    amp_envelope: Envelope,
    lfos: [LfoState; LFOS],
    /// Samples since the note started, for the LFOs' fade-in.
    lfo_age: u32,
    phantom: PhantomVoice,
}

impl Voice {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            note: Note::new(sample_rate),
            source: Source::new(sample_rate),
            drive: [DriveChannel::default(); 2],
            high_pass: [MultiFilter::default(); 2],
            low_pass: [MultiFilter::default(); 2],
            low_pass_cache: CoefficientCache::default(),
            filter_envelope: Envelope::IDLE,
            amp_envelope: Envelope::IDLE,
            lfos: [LfoState::new(1); LFOS],
            lfo_age: 0,
            phantom: PhantomVoice::new(sample_rate),
        }
    }

    fn restart_envelopes(&mut self) {
        self.filter_envelope.retrigger();
        self.amp_envelope.retrigger();
        for lfo in &mut self.lfos {
            lfo.restart();
        }
        self.lfo_age = 0;
    }

    /// Adds this voice's stereo output for one sample to `output`.
    pub fn render(&mut self, controls: &Controls, output: &mut [f32; 2]) {
        let velocity = self.note.next_velocity();
        let modulation = self.modulation(controls);
        let key = self.note.next_pitch().0 + controls.voice.transpose + controls.bend.value();
        let note_hz = key_hz(key + modulation.semitones);
        let increment = note_hz as f64 * controls.inverse_sample_rate;

        let settings = controls.source.settings(
            modulation.pulse_width,
            modulation.harmonics,
            modulation.noise,
        );
        let source = self.source.next(&settings, increment);
        let channels = if source.stereo { 2 } else { 1 };

        let filter_envelope = self.filter_envelope.next(
            &controls.low_pass.envelope,
            controls.low_pass.sustain.value(),
        );
        let coefficients =
            self.low_pass_coefficients(controls, key, velocity, filter_envelope, &modulation);
        let drive = controls.drive_amount.value();
        let mut signal = source.channels;
        for (channel, sample) in signal.iter_mut().enumerate().take(channels) {
            let driven = self.drive[channel].process(*sample, drive, controls.drive_curve);
            let high_passed =
                self.high_pass[channel].process(driven, &controls.high_pass.coefficients);
            *sample = self.low_pass[channel].process(high_passed, &coefficients);
        }
        if channels == 1 {
            signal[1] = signal[0];
            // The idle right chain follows the left, so it is warm when Detune splits the note.
            self.drive[1] = self.drive[0];
            self.high_pass[1] = self.high_pass[0];
            self.low_pass[1] = self.low_pass[0];
        }

        let phantom_amount = controls.phantom_amount.value();
        let phantom = if phantom_amount > 0.0 {
            phantom_amount
                * self.phantom.process(
                    0.5 * (signal[0] + signal[1]),
                    note_hz,
                    self.source.centre_phase(),
                    controls.speaker_hz.value(),
                    controls.sample_rate,
                )
        } else {
            self.phantom.reset();
            0.0
        };

        let envelope = self
            .amp_envelope
            .next(&controls.amp.envelope, controls.amp.sustain.value());
        let velocity_gain = 1.0 - controls.amp.velocity.value() * (1.0 - velocity);
        let gain = envelope * velocity_gain * modulation.level;
        let [left, right] = balance(modulation.pan);
        output[0] += (signal[0] + phantom) * gain * left;
        output[1] += (signal[1] + phantom) * gain * right;
    }

    fn low_pass_coefficients(
        &mut self,
        controls: &Controls,
        key: f32,
        velocity: f32,
        envelope: f32,
        modulation: &Modulation,
    ) -> MultiCoefficients {
        let low_pass = &controls.low_pass;
        let velocity_scale = 1.0 - low_pass.velocity.value() * (1.0 - velocity);
        let octaves = low_pass.base_octaves(key)
            + low_pass.envelope_octaves.value() * envelope * velocity_scale
            + modulation.cutoff_octaves;
        let cutoff_hz = octaves
            .clamp(low_pass.min_octaves, low_pass.max_octaves)
            .exp2();
        self.low_pass_cache.coefficients(
            &mut self.low_pass,
            FilterMode::LowPass,
            low_pass.slope,
            cutoff_hz,
            low_pass.resonance.value(),
            controls.sample_rate,
        )
    }

    /// Advances the LFOs and returns what their routes do this sample.
    fn modulation(&mut self, controls: &Controls) -> Modulation {
        let mut modulation = Modulation::default();
        let seconds = self.lfo_age as f32 / controls.sample_rate;
        self.lfo_age = self.lfo_age.saturating_add(1);
        for (lfo, state) in controls.lfos.iter().zip(&mut self.lfos) {
            let source = if lfo.key_sync { *state } else { lfo.free };
            state.advance(lfo.increment);
            if !lfo.is_active() {
                continue;
            }
            let fade = fade_in(seconds, lfo.fade_seconds);
            if fade == 0.0 {
                continue;
            }
            let value = source.value(lfo.wave, lfo.edge);
            for route in &lfo.routes {
                let depth = route.depth.value() * fade;
                let swing = depth * value;
                match route.target {
                    LfoTarget::Off => {}
                    LfoTarget::Pitch => modulation.semitones += limits::LFO_PITCH_SEMITONES * swing,
                    LfoTarget::Cutoff => {
                        modulation.cutoff_octaves += limits::LFO_CUTOFF_OCTAVES * swing
                    }
                    // From full level at the LFO's peak (its trough with a negative depth)
                    // down by the depth.
                    LfoTarget::Level => {
                        modulation.level *= 1.0 - depth.abs() * (1.0 - value * depth.signum()) / 2.0
                    }
                    LfoTarget::Pan => modulation.pan += swing,
                    LfoTarget::PulseWidth => {
                        modulation.pulse_width += limits::LFO_PULSE_WIDTH * swing
                    }
                    LfoTarget::Harmonics => modulation.harmonics += swing,
                    LfoTarget::Noise => modulation.noise += swing,
                }
            }
        }
        modulation
    }

    /// A released voice ends with its amp envelope.
    pub fn finish_if_silent(&mut self) {
        if !self.note.is_held() && self.amp_envelope.is_idle() {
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

    fn loudness(&self) -> f32 {
        self.amp_envelope.level()
    }

    /// Starts from silence: phases at 0, filters empty.
    fn start(&mut self, key: u8, velocity: f32, age: u64) {
        self.note.start(key, velocity, age);
        let seed = age as u32;
        self.source.start(hash_seed(seed));
        self.drive = [DriveChannel::default(); 2];
        self.high_pass = [MultiFilter::default(); 2];
        self.low_pass = [MultiFilter::default(); 2];
        self.low_pass_cache.clear();
        self.filter_envelope = Envelope::IDLE;
        self.amp_envelope = Envelope::IDLE;
        for (index, lfo) in self.lfos.iter_mut().enumerate() {
            *lfo = LfoState::new(hash_seed(seed ^ (0x1f0 + index as u32)));
        }
        self.phantom.reset();
        self.restart_envelopes();
    }

    /// Restarts the envelopes from where they are and keeps the oscillator and filters running.
    fn retrigger(&mut self, key: u8, velocity: f32, age: u64, glide_samples: f32) {
        self.note.retrigger(key, velocity, age, glide_samples);
        self.restart_envelopes();
    }

    fn release(&mut self) {
        self.note.release();
        self.filter_envelope.release();
        self.amp_envelope.release();
    }
}

/// Left and right gains for a pan of -1..1 on a stereo signal: both 1 in the centre, constant
/// power either side of it.
fn balance(pan: f32) -> [f32; 2] {
    if pan == 0.0 {
        [1.0, 1.0]
    } else {
        pan_gains(pan)
    }
}

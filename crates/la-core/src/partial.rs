//! One partial within a voice: its wave generator (synth wave or PCM), filter, amplifier and
//! three envelopes.

use crate::controls::{CommonControls, PartialControls};
use crate::envelope::{Envelope, EnvelopeRates};
use crate::fast_math;
use crate::limits;
use crate::patch::{PcmWave, Source, Wave};
use crate::pcm::{PcmPlayer, PcmSet};
use crate::tvf::Tvf;
use crate::waveform;

/// A synth wave above this many cycles per sample would only alias, so it is left silent.
const MAX_INCREMENT: f64 = 0.45;
/// The pitch is converted to a frequency again once it has moved this far (0.05 cents), or
/// moved at all for `PITCH_REFRESH` samples: vibrato and envelopes stay smooth, and the
/// conversion runs on a few samples in a hundred instead of all of them.
const PITCH_TOLERANCE: f32 = 0.0005;
const PITCH_REFRESH: u32 = 64;
/// A change of source, synth wave or PCM wave crossfades over this long.
const SWITCH_SECONDS: f32 = 0.01;

/// What a partial plays: its source, and the synth and PCM waves it would use.
type Sound = (Source, Wave, PcmWave);

/// What a partial needs to know about its note this sample.
pub(crate) struct NoteState<'a> {
    /// The key, fractional while gliding.
    pub key: f32,
    pub velocity: f32,
    /// Whether the note is held, by its key or the pedal.
    pub held: bool,
    /// The voice LFO, -1..1, already faded in.
    pub lfo: f32,
    pub common: &'a CommonControls,
    pub pcm: &'a PcmSet,
    pub sample_rate: f32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct PartialVoice {
    /// Switched off and faded out: nothing runs, envelopes included.
    dormant: bool,
    /// Synth wave phase in cycles.
    phase: f64,
    pcm: PcmPlayer,
    tvf: Tvf,
    tva_envelope: Envelope,
    tvf_envelope: Envelope,
    pitch_envelope: Envelope,
    /// TVA and TVF rates scaled for this note's key, and the (rates version, octaves from C4)
    /// they were scaled for; NaN octaves until the first scaling.
    tva_rates: EnvelopeRates,
    tvf_rates: EnvelopeRates,
    scaled_for: (u32, f32),
    /// The pitch the frequencies below were computed for, in semitones, and how many samples
    /// ago.
    semitones: f32,
    pitch_age: u32,
    hz: f64,
    increment: f64,
    pcm_step: f64,
    /// What it plays, what it is crossfading from, and how far (1 when no switch is under
    /// way); the previous PCM wave keeps its own player during the crossfade.
    sound: Sound,
    previous_sound: Sound,
    switch_fade: f32,
    fading_pcm: PcmPlayer,
}

impl PartialVoice {
    pub fn new(sample_rate: f32) -> Self {
        let rates = EnvelopeRates::new(Default::default(), sample_rate);
        let sound = (Source::Synth, Wave::Square, PcmWave::Breath);
        Self {
            dormant: false,
            phase: 0.0,
            pcm: PcmPlayer::IDLE,
            tvf: Tvf::new(sample_rate),
            tva_envelope: Envelope::IDLE,
            tvf_envelope: Envelope::IDLE,
            pitch_envelope: Envelope::IDLE,
            tva_rates: rates,
            tvf_rates: rates,
            scaled_for: (0, f32::NAN),
            semitones: f32::NAN,
            pitch_age: 0,
            hz: 0.0,
            increment: 0.0,
            pcm_step: 0.0,
            sound,
            previous_sound: sound,
            switch_fade: 1.0,
            fading_pcm: PcmPlayer::IDLE,
        }
    }

    /// A new note from silence: oscillator at phase 0, filter at rest, envelopes from 0.
    pub fn start(&mut self, controls: &PartialControls, note: &NoteState) {
        self.phase = 0.0;
        self.tvf.reset();
        self.tva_envelope.start();
        self.tvf_envelope.start();
        self.pitch_envelope.start();
        self.start_pcm(controls, note);
    }

    /// Restarts the envelopes from where they are and the PCM wave from its beginning; the
    /// synth wave and the filter carry on, so a retriggered or stolen voice does not click.
    pub fn retrigger(&mut self, controls: &PartialControls, note: &NoteState) {
        self.tva_envelope.retrigger();
        self.tvf_envelope.retrigger();
        self.pitch_envelope.start();
        self.start_pcm(controls, note);
    }

    pub fn release(&mut self) {
        self.tva_envelope.release();
        self.tvf_envelope.release();
    }

    /// The amplifier envelope's level, for voice stealing.
    pub fn loudness(&self) -> f32 {
        self.tva_envelope.level()
    }

    pub fn is_finished(&self) -> bool {
        self.tva_envelope.is_idle()
    }

    /// Every partial of the voice is switched off: skip it without running anything.
    pub fn sleep(&mut self) {
        self.dormant = true;
    }

    /// Starts the PCM wave from its beginning, on the mipmap level for the highest pitch the
    /// note starts toward (its own pitch plus any upward pitch envelope and vibrato), and plays
    /// what the controls say without a crossfade.
    fn start_pcm(&mut self, c: &PartialControls, note: &NoteState) {
        let semitones =
            base_semitones(c, note) + c.pitch_depth.value().max(0.0) + c.vibrato.value();
        let hz = key_hz(semitones) as f64;
        self.pcm.start(PcmPlayer::step(
            note.pcm,
            c.pcm,
            hz,
            note.sample_rate as f64,
        ));
        self.semitones = f32::NAN;
        self.sound = (c.source, c.wave, c.pcm);
        self.switch_fade = 1.0;
    }

    /// Rescales the TVA and TVF rates when the patch's times or the note's key change.
    fn update_rates(&mut self, controls: &PartialControls, octaves: f32) {
        let wanted = (controls.rates_version, octaves);
        // The NaN in a fresh `scaled_for` never compares equal.
        if self.scaled_for == wanted {
            return;
        }
        let speed = (controls.time_key_follow * octaves).exp2();
        self.tva_rates = controls.tva_rates.scaled(speed);
        self.tvf_rates = controls.tvf_rates.scaled(speed);
        self.scaled_for = wanted;
    }

    /// Switched on again during a note: a held note starts this partial as if just played; a
    /// released one leaves it silent.
    fn wake(&mut self, c: &PartialControls, note: &NoteState) {
        self.dormant = false;
        if note.held {
            self.start(c, note);
        } else {
            self.tva_envelope = Envelope::IDLE;
            self.tvf_envelope = Envelope::IDLE;
            self.pitch_envelope = Envelope::IDLE;
        }
    }

    /// The controls play something else now: crossfade to it. A PCM wave that comes in starts
    /// from its beginning, while the one going out keeps playing to the end of the fade.
    fn switch_to(&mut self, sound: Sound, c: &PartialControls, note: &NoteState) {
        let (source, _, pcm) = sound;
        self.fading_pcm = self.pcm;
        let pcm_comes_in = source == Source::Pcm && (self.sound.0 != source || self.sound.2 != pcm);
        if pcm_comes_in {
            let hz = key_hz(base_semitones(c, note)) as f64;
            let step = PcmPlayer::step(note.pcm, pcm, hz, note.sample_rate as f64);
            self.pcm.start(step);
        }
        self.previous_sound = self.sound;
        self.sound = sound;
        self.switch_fade = 0.0;
        // Another PCM wave has another root: convert the pitch again.
        self.semitones = f32::NAN;
    }

    /// One sample, enveloped and filtered, before pan. `octaves` is the note's key from C4,
    /// limited, for time key follow.
    pub fn render(&mut self, c: &PartialControls, note: &NoteState, octaves: f32) -> f32 {
        if !c.is_audible() {
            self.dormant = true;
            return 0.0;
        }
        if self.dormant {
            self.wake(c, note);
        }
        self.update_rates(c, octaves);
        let tva =
            self.tva_envelope
                .next(&self.tva_rates, c.tva_break.value(), c.tva_sustain.value());
        let sustain = c.tvf_sustain.value();
        let tvf_envelope = self.tvf_envelope.next(&self.tvf_rates, sustain, sustain);
        let pitch_envelope = self.pitch_envelope.next(&c.pitch_rates, 0.0, 0.0);
        let gain = c.gain.value();
        if tva == 0.0 || gain == 0.0 {
            return 0.0;
        }

        let sound = (c.source, c.wave, c.pcm);
        if sound != self.sound {
            self.switch_to(sound, c, note);
        }
        self.refresh_pitch(c, note, pitch_envelope);
        let source = self.wave_sample(c, note);

        let from_c4 = (note.key - limits::KEY_CENTRE) / 12.0;
        let cutoff = c.cutoff_octaves.value() + c.filter_key_follow.value() * from_c4
            - c.filter_velocity_octaves.value() * (1.0 - note.velocity)
            + c.filter_depth.value() * tvf_envelope;
        let (lowest, highest) = note.common.cutoff_octaves_range;
        let cutoff = cutoff.clamp(lowest, highest);
        let filtered = self
            .tvf
            .process(source, cutoff, c.q.value(), note.sample_rate);

        let velocity_gain = 1.0 - c.velocity.value() * (1.0 - note.velocity);
        filtered * tva * c.level.value() * velocity_gain * gain
    }

    /// Converts the pitch to frequencies when it has moved, and lets the PCM player pick the
    /// mipmap level for it.
    fn refresh_pitch(&mut self, c: &PartialControls, note: &NoteState, pitch_envelope: f32) {
        let semitones = base_semitones(c, note)
            + c.pitch_depth.value() * pitch_envelope
            + c.vibrato.value() * note.lfo;
        let moved = (semitones - self.semitones).abs();
        self.pitch_age = self.pitch_age.saturating_add(1);
        // NaN (a fresh start or a switch) compares false, hence the negation.
        let settled = moved <= PITCH_TOLERANCE && (moved == 0.0 || self.pitch_age < PITCH_REFRESH);
        if settled {
            return;
        }
        self.semitones = semitones;
        self.pitch_age = 0;
        let sample_rate = note.sample_rate as f64;
        self.hz = key_hz(semitones) as f64;
        self.increment = self.hz / sample_rate;
        self.pcm_step = PcmPlayer::step(note.pcm, self.sound.2, self.hz, sample_rate);
        if self.sound.0 == Source::Pcm {
            self.pcm.retune(self.pcm_step);
        }
    }

    /// This sample of the wave generator, crossfading after a switch, then moves it on.
    fn wave_sample(&mut self, c: &PartialControls, note: &NoteState) -> f32 {
        let width = (c.pulse_width.value()
            + c.pulse_width_velocity.value() * note.velocity
            + c.pulse_width_lfo.value() * note.lfo)
            .clamp(0.0, 1.0);
        let now = self.play(self.sound, &self.pcm, note.pcm, width);
        let value = if self.switch_fade >= 1.0 {
            now
        } else {
            let before = self.play(self.previous_sound, &self.fading_pcm, note.pcm, width);
            let (previous_source, _, previous_pcm) = self.previous_sound;
            if previous_source == Source::Pcm {
                let step =
                    PcmPlayer::step(note.pcm, previous_pcm, self.hz, note.sample_rate as f64);
                self.fading_pcm.advance(note.pcm, previous_pcm, step);
            }
            let fade = self.switch_fade;
            self.switch_fade = (fade + 1.0 / (SWITCH_SECONDS * note.sample_rate)).min(1.0);
            before + fade * (now - before)
        };
        // A partial pitched above the sample rate is silent, but its phase must stay a phase.
        let phase = self.phase + self.increment;
        self.phase = if phase >= 1.0 { phase.fract() } else { phase };
        if self.sound.0 == Source::Pcm {
            self.pcm.advance(note.pcm, self.sound.2, self.pcm_step);
        }
        value
    }

    /// `sound` at the current phase or PCM position.
    fn play(&self, sound: Sound, player: &PcmPlayer, set: &PcmSet, width: f32) -> f32 {
        match sound {
            (Source::Synth, wave, _) => {
                if self.increment > MAX_INCREMENT {
                    0.0
                } else {
                    waveform::sample(wave, self.phase as f32, self.increment as f32, width)
                }
            }
            (Source::Pcm, _, pcm) => player.sample(set, pcm),
        }
    }
}

/// The partial's pitch before its envelope and vibrato: transpose, key follow around C4, and the
/// master tune and pitch bend.
fn base_semitones(c: &PartialControls, note: &NoteState) -> f32 {
    limits::KEY_CENTRE
        + c.transpose.value()
        + c.key_follow.value() * (note.key - limits::KEY_CENTRE)
        + note.common.pitch_offset.value()
}

fn key_hz(semitones: f32) -> f32 {
    440.0 * fast_math::exp2((semitones - 69.0) / 12.0)
}

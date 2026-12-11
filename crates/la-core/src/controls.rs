//! The patch as the voices see it: continuous values glide per sample, derived values (envelope
//! rates, the LFO increment, pan gains) are computed once per change instead of per voice.

use fx_core::smoothing::Smoother;
use fx_core::tempo::{DEFAULT_BPM, sanitize_bpm};

use crate::envelope::{EnvelopeRates, EnvelopeTimes};
use crate::limits;
use crate::patch::{
    CommonPatch, PartialPatch, Patch, PcmWave, PitchEnvelopePatch, Source, Structure, TvaPatch,
    TvfPatch, VoiceMode, Wave,
};
use crate::tvf;

/// Glide time for continuous values.
const SMOOTHING_MS: f32 = 10.0;

pub(crate) struct Controls {
    pub partials: [PartialControls; 4],
    pub structures: [Structure; 2],
    pub common: CommonControls,
    pub sample_rate: f32,
}

impl Controls {
    pub fn new(patch: &Patch, sample_rate: f32) -> Self {
        let mut controls = Self {
            partials: patch
                .partials
                .map(|partial| PartialControls::new(&partial, sample_rate)),
            structures: patch.structures,
            common: CommonControls::new(&patch.common, sample_rate),
            sample_rate,
        };
        controls.apply(patch, true);
        controls
    }

    pub fn apply(&mut self, patch: &Patch, snap: bool) {
        for (controls, partial) in self.partials.iter_mut().zip(&patch.partials) {
            controls.apply(partial, snap);
        }
        self.structures = patch.structures;
        self.common.apply(&patch.common, snap);
    }

    pub fn advance(&mut self) {
        self.partials.iter_mut().for_each(PartialControls::advance);
        self.common.advance();
    }

    /// Lands every glide on its target at once: while no voice sounds, nothing needs to glide.
    pub fn settle(&mut self) {
        self.partials.iter_mut().for_each(PartialControls::settle);
        self.common.settle();
    }
}

/// Lands a smoother on its target.
fn land(smoother: &mut Smoother) {
    smoother.snap(smoother.target());
}

fn smoother(value: f32, sample_rate: f32) -> Smoother {
    Smoother::new(value, sample_rate).with_time(SMOOTHING_MS, sample_rate)
}

fn on_off(enabled: bool) -> f32 {
    if enabled { 1.0 } else { 0.0 }
}

pub(crate) struct PartialControls {
    /// Fades the partial in and out when it is switched.
    pub gain: Smoother,
    pub source: Source,
    pub wave: Wave,
    pub pcm: PcmWave,
    pub pulse_width: Smoother,
    pub pulse_width_velocity: Smoother,
    pub pulse_width_lfo: Smoother,

    /// Coarse plus fine tune, in semitones.
    pub transpose: Smoother,
    pub key_follow: Smoother,
    /// Peak vibrato in semitones.
    pub vibrato: Smoother,
    pub pitch_depth: Smoother,
    pub pitch_rates: EnvelopeRates,

    /// log2 of the cutoff at C4.
    pub cutoff_octaves: Smoother,
    pub q: Smoother,
    pub filter_key_follow: Smoother,
    /// How many octaves velocity 0 lowers the cutoff.
    pub filter_velocity_octaves: Smoother,
    pub filter_depth: Smoother,
    pub tvf_sustain: Smoother,
    /// Before time key follow, which each voice applies for its key.
    pub tvf_rates: EnvelopeRates,

    pub level: Smoother,
    pub velocity: Smoother,
    pan: Smoother,
    /// Constant-power gains for the pan: (left, right).
    pub pan_gains: [f32; 2],
    pub tva_break: Smoother,
    pub tva_sustain: Smoother,
    pub tva_rates: EnvelopeRates,
    pub time_key_follow: f32,
    /// Changes whenever the TVA or TVF rates or the time key follow do, so voices know to
    /// rescale their copies.
    pub rates_version: u32,
    /// Whether any smoother is gliding; while none is, `advance` does nothing.
    moving: bool,

    patch: PartialPatch,
    sample_rate: f32,
}

impl PartialControls {
    fn new(patch: &PartialPatch, sample_rate: f32) -> Self {
        let s = |value| smoother(value, sample_rate);
        Self {
            gain: s(0.0),
            source: patch.wave.source,
            wave: patch.wave.wave,
            pcm: patch.wave.pcm,
            pulse_width: s(0.0),
            pulse_width_velocity: s(0.0),
            pulse_width_lfo: s(0.0),
            transpose: s(0.0),
            key_follow: s(1.0),
            vibrato: s(0.0),
            pitch_depth: s(0.0),
            pitch_rates: pitch_rates(&patch.pitch.envelope, sample_rate),
            cutoff_octaves: s(10.0),
            q: s(limits::MIN_Q),
            filter_key_follow: s(0.0),
            filter_velocity_octaves: s(0.0),
            filter_depth: s(0.0),
            tvf_sustain: s(0.0),
            tvf_rates: tvf_rates(&patch.tvf, sample_rate),
            level: s(0.0),
            velocity: s(0.0),
            pan: s(0.0),
            pan_gains: pan_gains(0.0),
            tva_break: s(0.0),
            tva_sustain: s(0.0),
            tva_rates: tva_rates(&patch.tva, sample_rate),
            time_key_follow: patch.tva.time_key_follow,
            rates_version: 0,
            moving: false,
            patch: *patch,
            sample_rate,
        }
    }

    fn apply(&mut self, patch: &PartialPatch, snap: bool) {
        let sample_rate = self.sample_rate;
        self.gain.set(on_off(patch.enabled), snap);

        let wave = &patch.wave;
        self.source = wave.source;
        self.wave = wave.wave;
        self.pcm = wave.pcm;
        self.pulse_width.set(wave.pulse_width, snap);
        self.pulse_width_velocity
            .set(wave.pulse_width_velocity, snap);
        self.pulse_width_lfo.set(wave.pulse_width_lfo, snap);

        let pitch = &patch.pitch;
        self.transpose
            .set(pitch.coarse as f32 + pitch.fine_cents / 100.0, snap);
        self.key_follow.set(pitch.key_follow, snap);
        self.vibrato.set(pitch.vibrato_cents / 100.0, snap);
        self.pitch_depth.set(pitch.envelope.depth, snap);
        if pitch.envelope != self.patch.pitch.envelope {
            self.pitch_rates = pitch_rates(&pitch.envelope, sample_rate);
        }

        let tvf = &patch.tvf;
        self.cutoff_octaves.set(tvf.cutoff_hz.log2(), snap);
        self.q.set(tvf::q_for(tvf.resonance), snap);
        self.filter_key_follow.set(tvf.key_follow, snap);
        self.filter_velocity_octaves
            .set(tvf.velocity * limits::FILTER_VELOCITY_OCTAVES, snap);
        self.filter_depth.set(tvf.envelope_octaves, snap);
        self.tvf_sustain.set(tvf.envelope.sustain, snap);

        let tva = &patch.tva;
        self.level.set(tva.level, snap);
        self.velocity.set(tva.velocity, snap);
        self.pan.set(tva.pan, snap);
        if snap {
            self.pan_gains = pan_gains(tva.pan);
        }
        self.tva_break.set(tva.envelope.break_level, snap);
        self.tva_sustain.set(tva.envelope.sustain, snap);

        let tvf_times_changed = tvf.envelope != self.patch.tvf.envelope;
        let tva_times_changed = tva.envelope != self.patch.tva.envelope;
        if tvf_times_changed {
            self.tvf_rates = tvf_rates(tvf, sample_rate);
        }
        if tva_times_changed {
            self.tva_rates = tva_rates(tva, sample_rate);
        }
        if tvf_times_changed || tva_times_changed || tva.time_key_follow != self.time_key_follow {
            self.time_key_follow = tva.time_key_follow;
            self.rates_version = self.rates_version.wrapping_add(1);
        }
        self.patch = *patch;
        self.moving = self.smoothers().iter().any(|s| s.is_moving());
    }

    fn smoothers(&mut self) -> [&mut Smoother; 19] {
        [
            &mut self.gain,
            &mut self.pulse_width,
            &mut self.pulse_width_velocity,
            &mut self.pulse_width_lfo,
            &mut self.transpose,
            &mut self.key_follow,
            &mut self.vibrato,
            &mut self.pitch_depth,
            &mut self.cutoff_octaves,
            &mut self.q,
            &mut self.filter_key_follow,
            &mut self.filter_velocity_octaves,
            &mut self.filter_depth,
            &mut self.tvf_sustain,
            &mut self.level,
            &mut self.velocity,
            &mut self.tva_break,
            &mut self.tva_sustain,
            &mut self.pan,
        ]
    }

    fn advance(&mut self) {
        if !self.moving {
            return;
        }
        let pan_moving = self.pan.is_moving();
        let mut moving = false;
        for smoother in self.smoothers() {
            smoother.next();
            moving |= smoother.is_moving();
        }
        if pan_moving {
            self.pan_gains = pan_gains(self.pan.value());
        }
        self.moving = moving;
    }

    fn settle(&mut self) {
        if self.moving {
            self.smoothers().into_iter().for_each(land);
            self.pan_gains = pan_gains(self.pan.value());
            self.moving = false;
        }
    }

    /// Whether the partial makes sound, or is still fading out.
    pub fn is_audible(&self) -> bool {
        self.gain.value() > 0.0 || self.gain.target() > 0.0
    }
}

fn pitch_rates(envelope: &PitchEnvelopePatch, sample_rate: f32) -> EnvelopeRates {
    let times = EnvelopeTimes {
        attack: envelope.attack,
        decay1: envelope.decay,
        ..EnvelopeTimes::default()
    };
    EnvelopeRates::new(times, sample_rate)
}

fn tvf_rates(tvf: &TvfPatch, sample_rate: f32) -> EnvelopeRates {
    let envelope = &tvf.envelope;
    let times = EnvelopeTimes {
        attack: envelope.attack,
        decay1: envelope.decay,
        release: envelope.release,
        ..EnvelopeTimes::default()
    };
    EnvelopeRates::new(times, sample_rate)
}

fn tva_rates(tva: &TvaPatch, sample_rate: f32) -> EnvelopeRates {
    let envelope = &tva.envelope;
    let times = EnvelopeTimes {
        attack: envelope.attack,
        decay1: envelope.decay1,
        decay2: envelope.decay2,
        release: envelope.release,
    };
    EnvelopeRates::new(times, sample_rate)
}

/// Constant power: each side -3 dB at the centre.
fn pan_gains(pan: f32) -> [f32; 2] {
    let angle = (pan.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
    [angle.cos(), angle.sin()]
}

pub(crate) struct CommonControls {
    /// The LFO's turn per sample, as (sin, cos) of its angle.
    pub lfo_rotation: (f64, f64),
    pub lfo_fade_samples: f32,
    pub mode: VoiceMode,
    pub portamento_samples: f32,
    pub volume: Smoother,
    /// Master tune plus pitch bend, in semitones.
    pub pitch_offset: Smoother,
    /// The lowest and highest cutoff a TVF may reach, in octaves (log2 Hz).
    pub cutoff_octaves_range: (f32, f32),
    tune: f32,
    bend: f32,
    lfo_hz: f32,
    /// Beats per LFO cycle while synced.
    lfo_beats: Option<f32>,
    tempo_bpm: f32,
    sample_rate: f32,
}

impl CommonControls {
    fn new(patch: &CommonPatch, sample_rate: f32) -> Self {
        let highest = limits::FILTER_MAX_NYQUIST * sample_rate / 2.0;
        Self {
            lfo_rotation: (0.0, 1.0),
            lfo_fade_samples: 0.0,
            mode: patch.mode,
            portamento_samples: 0.0,
            volume: smoother(0.0, sample_rate),
            pitch_offset: smoother(0.0, sample_rate),
            cutoff_octaves_range: (
                limits::FILTER_MIN_HZ.log2(),
                highest.max(limits::FILTER_MIN_HZ).log2(),
            ),
            tune: 0.0,
            bend: 0.0,
            lfo_hz: patch.lfo_rate_hz,
            lfo_beats: None,
            tempo_bpm: DEFAULT_BPM,
            sample_rate,
        }
    }

    fn apply(&mut self, patch: &CommonPatch, snap: bool) {
        let sample_rate = self.sample_rate;
        self.lfo_hz = patch.lfo_rate_hz;
        self.lfo_beats = patch.lfo_sync.then_some(patch.lfo_beats);
        self.update_lfo_rotation();
        self.lfo_fade_samples = patch.lfo_delay * sample_rate;
        self.mode = patch.mode;
        self.portamento_samples = patch.portamento * sample_rate;
        self.volume.set(patch.volume, snap);
        self.tune = patch.tune_cents / 100.0;
        self.update_pitch_offset(snap);
    }

    /// The host's tempo, for a synced LFO.
    pub fn set_tempo(&mut self, bpm: f32) {
        let bpm = sanitize_bpm(bpm);
        if bpm != self.tempo_bpm {
            self.tempo_bpm = bpm;
            self.update_lfo_rotation();
        }
    }

    fn update_lfo_rotation(&mut self) {
        let hz = match self.lfo_beats {
            Some(beats) => limits::LFO_HZ.clamp(self.tempo_bpm / 60.0 / beats),
            None => self.lfo_hz,
        };
        let angle = std::f64::consts::TAU * hz as f64 / self.sample_rate as f64;
        self.lfo_rotation = angle.sin_cos();
    }

    /// `semitones` of pitch bend.
    pub fn set_bend(&mut self, semitones: f32) {
        self.bend = semitones;
        self.update_pitch_offset(false);
    }

    fn update_pitch_offset(&mut self, snap: bool) {
        self.pitch_offset.set(self.tune + self.bend, snap);
    }

    fn advance(&mut self) {
        self.volume.next();
        self.pitch_offset.next();
    }

    fn settle(&mut self) {
        land(&mut self.volume);
        land(&mut self.pitch_offset);
    }
}

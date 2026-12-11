//! The patch as the voices see it: a ramp per continuous value, and what can be worked out once
//! per sample instead of per voice (pitch factors, the unison copies' detune and pan, which
//! filters have a heard chain).

use fm_core::parts::{DepthRamps, OperatorControls, VoiceControls, ramp};
use fx_core::smoothing::Smoother;

use crate::filter::FilterControls;
use crate::limits::{self, CHAINS, MAX_UNISON};
use crate::patch::{ChainPatch, ChainSelect, Patch, UnisonPatch, VoicePatch};

pub(crate) struct Controls {
    pub chains: [ChainControls; CHAINS],
    pub filters: [FilterControls; CHAINS],
    pub voice: VoiceControls,
    /// The chains the pitch envelope and the LFO act on, and the filters of the same numbers.
    pub pitch_chains: ChainSelect,
    pub lfo_chains: ChainSelect,
    /// The LFO's cutoff depth in octaves.
    pub lfo_cutoff: Smoother,
    pub master_gain: Smoother,
    /// Filters a heard (or fading) chain plays through, this sample.
    pub filters_in_use: [bool; CHAINS],
    /// Pitch bend as a frequency factor, for the filters' ratio mode; it glides like the
    /// chains' pitch.
    pub bend: Smoother,
    pub inverse_sample_rate: f64,
    bend_semitones: f32,
}

impl Controls {
    pub fn new(patch: &Patch, sample_rate: f32) -> Self {
        let mut controls = Self {
            chains: patch
                .chains
                .map(|chain| ChainControls::new(&chain, sample_rate)),
            filters: patch
                .filters
                .map(|filter| FilterControls::new(&filter, sample_rate)),
            voice: VoiceControls::new(&fm_voice(&patch.voice), sample_rate),
            pitch_chains: patch.voice.pitch_envelope.chains,
            lfo_chains: patch.voice.lfo.chains,
            lfo_cutoff: ramp(patch.voice.lfo.cutoff_octaves, sample_rate),
            master_gain: ramp(patch.master_gain, sample_rate),
            filters_in_use: [false; CHAINS],
            bend: ramp(1.0, sample_rate),
            inverse_sample_rate: 1.0 / sample_rate as f64,
            bend_semitones: 0.0,
        };
        controls.update_filters_in_use();
        controls
    }

    pub fn apply(&mut self, patch: &Patch, snap: bool) {
        for (controls, chain) in self.chains.iter_mut().zip(&patch.chains) {
            controls.apply(chain, self.bend_semitones, snap);
        }
        for (controls, filter) in self.filters.iter_mut().zip(&patch.filters) {
            controls.apply(filter, snap);
        }
        self.voice.apply(&fm_voice(&patch.voice), snap);
        self.pitch_chains = patch.voice.pitch_envelope.chains;
        self.lfo_chains = patch.voice.lfo.chains;
        self.lfo_cutoff.set(patch.voice.lfo.cutoff_octaves, snap);
        self.master_gain.set(patch.master_gain, snap);
        self.update_filters_in_use();
    }

    pub fn set_tempo(&mut self, bpm: f32) {
        self.voice.set_tempo(bpm);
    }

    /// `amount` is -1..1 of the bend range.
    pub fn set_pitch_bend(&mut self, amount: f32) {
        self.bend_semitones = amount.clamp(-1.0, 1.0) * limits::PITCH_BEND_SEMITONES;
        self.bend.set_target((self.bend_semitones / 12.0).exp2());
        for chain in &mut self.chains {
            chain.update_pitch(self.bend_semitones, false);
        }
    }

    pub fn advance(&mut self) {
        for chain in &mut self.chains {
            chain.advance();
        }
        for filter in &mut self.filters {
            filter.advance();
        }
        self.voice.advance();
        self.lfo_cutoff.next();
        self.master_gain.next();
        self.bend.next();
        self.update_filters_in_use();
    }

    fn update_filters_in_use(&mut self) {
        self.filters_in_use = [false; CHAINS];
        for chain in self.chains.iter().filter(|chain| chain.is_audible()) {
            if let Some(filter) = chain.route {
                self.filters_in_use[filter] = true;
            }
        }
    }
}

pub(crate) struct ChainControls {
    /// Fades the chain in and out when it is switched on or off.
    pub gain: Smoother,
    /// Multiplier of the note frequency: octave, interval, fine tune and pitch bend.
    pub pitch: Smoother,
    /// The filter the Osc plays through; `None` goes straight to the output.
    pub route: Option<usize>,
    pub osc: OperatorControls,
    pub unison: UnisonControls,
    pub osc_sources: [bool; CHAINS],
    pub osc_depths: DepthRamps,
    pub mod_enabled: bool,
    pub modulator: OperatorControls,
    pub mod_sources: [bool; CHAINS],
    pub stack: Smoother,
    semitones: f32,
}

impl ChainControls {
    fn new(patch: &ChainPatch, sample_rate: f32) -> Self {
        let mut controls = Self {
            gain: ramp(0.0, sample_rate),
            pitch: ramp(1.0, sample_rate),
            route: patch.route.filter(),
            osc: OperatorControls::new(&patch.osc.operator, sample_rate),
            unison: UnisonControls::new(&patch.osc.unison, patch.pan, sample_rate),
            osc_sources: patch.osc.sources,
            osc_depths: DepthRamps::new(&patch.osc.depths, sample_rate),
            mod_enabled: patch.modulator.enabled,
            modulator: OperatorControls::new(&patch.modulator.operator, sample_rate),
            mod_sources: patch.modulator.sources,
            stack: ramp(patch.modulator.stack, sample_rate),
            semitones: 0.0,
        };
        controls.apply(patch, 0.0, true);
        controls
    }

    fn apply(&mut self, patch: &ChainPatch, bend_semitones: f32, snap: bool) {
        self.gain.set(if patch.enabled { 1.0 } else { 0.0 }, snap);
        self.semitones = patch.semitones();
        self.update_pitch(bend_semitones, snap);
        self.route = patch.route.filter();
        self.osc.apply(&patch.osc.operator, snap);
        self.unison.apply(&patch.osc.unison, patch.pan, snap);
        self.osc_sources = patch.osc.sources;
        self.osc_depths.apply(&patch.osc.depths, snap);
        self.mod_enabled = patch.modulator.enabled;
        self.modulator.apply(&patch.modulator.operator, snap);
        self.mod_sources = patch.modulator.sources;
        self.stack.set(patch.modulator.stack, snap);
    }

    fn update_pitch(&mut self, bend_semitones: f32, snap: bool) {
        let semitones = self.semitones + bend_semitones;
        self.pitch.set((semitones / 12.0).exp2(), snap);
    }

    /// Whether the Osc makes sound, or is still fading out.
    pub fn is_audible(&self) -> bool {
        self.gain.value() > 0.0 || self.gain.target() > 0.0
    }

    fn advance(&mut self) {
        self.gain.next();
        self.pitch.next();
        self.osc.advance();
        self.unison.advance();
        self.osc_depths.advance();
        self.modulator.advance();
        self.stack.next();
    }
}

/// One unison copy's frequency factor and stereo gains, the same for every voice.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct UnisonCopy {
    pub factor: f32,
    pub left: f32,
    pub right: f32,
}

/// The copies' detune and placement: evenly spread over the detune range, from the lowest on
/// the left to the highest on the right (scaled by the width), around the chain's pan. Their
/// sum is scaled by `1/√n` so that more copies keep about the same loudness.
pub(crate) struct UnisonControls {
    pub voices: usize,
    pub copies: [UnisonCopy; MAX_UNISON as usize],
    detune_cents: Smoother,
    width: Smoother,
    pan: Smoother,
}

impl UnisonControls {
    fn new(patch: &UnisonPatch, pan: f32, sample_rate: f32) -> Self {
        let mut controls = Self {
            voices: patch.voices as usize,
            copies: [UnisonCopy::default(); MAX_UNISON as usize],
            detune_cents: ramp(patch.detune_cents, sample_rate),
            width: ramp(patch.width, sample_rate),
            pan: ramp(pan, sample_rate),
        };
        controls.update();
        controls
    }

    fn apply(&mut self, patch: &UnisonPatch, pan: f32, snap: bool) {
        let voices = (patch.voices as usize).clamp(1, MAX_UNISON as usize);
        let changed = voices != self.voices;
        self.voices = voices;
        self.detune_cents.set(patch.detune_cents, snap);
        self.width.set(patch.width, snap);
        self.pan.set(pan, snap);
        if changed || snap {
            self.update();
        }
    }

    fn advance(&mut self) {
        let moving =
            self.detune_cents.is_moving() || self.width.is_moving() || self.pan.is_moving();
        self.detune_cents.next();
        self.width.next();
        self.pan.next();
        if moving {
            self.update();
        }
    }

    fn update(&mut self) {
        let count = self.voices;
        let scale = 1.0 / (count as f32).sqrt();
        let (spread, width, pan) = (
            self.detune_cents.value(),
            self.width.value(),
            self.pan.value(),
        );
        for (index, copy) in self.copies.iter_mut().enumerate().take(count) {
            // -1 for the lowest copy, 1 for the highest.
            let position = if count == 1 {
                0.0
            } else {
                2.0 * index as f32 / (count - 1) as f32 - 1.0
            };
            let [left, right] = constant_power(pan + width * position);
            *copy = UnisonCopy {
                factor: (position * spread / 2.0 / 1200.0).exp2(),
                left: left * scale,
                right: right * scale,
            };
        }
    }
}

/// Left and right gains for a pan of -1..1, clamped: both 1/√2 in the centre.
pub(crate) fn constant_power(pan: f32) -> [f32; 2] {
    let angle = (pan.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
    [angle.cos(), angle.sin()]
}

/// Tumeric FM's voice settings with Hybrid's pitch envelope and LFO, for fm-core's shared
/// controls. Which chains they act on and the LFO's cutoff depth stay Hybrid's own.
fn fm_voice(voice: &VoicePatch) -> fm_core::VoicePatch {
    let (envelope, lfo) = (voice.pitch_envelope, voice.lfo);
    fm_core::VoicePatch {
        pitch_envelope: fm_core::PitchEnvelopePatch {
            amount: envelope.amount,
            attack: envelope.attack,
            decay: envelope.decay,
            ..Default::default()
        },
        lfo: fm_core::LfoPatch {
            waveform: lfo.waveform,
            rate_hz: lfo.rate_hz,
            sync: lfo.sync,
            sync_beats: lfo.sync_beats,
            retrigger: lfo.retrigger,
            delay: lfo.delay,
            fade: lfo.fade,
            pitch_cents: lfo.pitch_cents,
            amplitude: lfo.amplitude,
            index: lfo.index,
            ..Default::default()
        },
        ..Default::default()
    }
}

//! The patch: plain data describing every setting. The plugin fills one per block.
//!
//! Three chains, each an oscillator (Osc), its modulator (Mod) and a filter. Each chain's Osc
//! plays through one of the three filters (or none), so the oscillators can share a filter like
//! a classic three-oscillator synth or each have their own. Every Osc and every filter has an
//! input box taking any of the three Mods; a Mod moves the internals of what it drives (phase,
//! frequency, level and shape of an Osc; cutoff and resonance of a filter).
//!
//! `Patch::default()` is the init patch: Osc 1 is a saw through Filter 1, a 24 dB low-pass at
//! eight times the note frequency. Mods are off; turning Mod 1 on phase-modulates Osc 1 at
//! index 1. Chains 2 and 3 are off and also play through Filter 1.

pub use fm_core::{EnvelopePatch, LfoWaveform, ModDepths, OperatorPatch, PitchMode, VoiceMode};
pub use fx_core::svf::{FilterMode as FilterType, Slope as FilterSlope};

use crate::harmony::Interval;
use crate::limits::{self, CHAINS};

/// Copies of the oscillator, detuned and spread in stereo, all driven by the same input box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UnisonPatch {
    /// 1 to `MAX_UNISON` copies.
    pub voices: u8,
    /// Cents from the lowest copy to the highest.
    pub detune_cents: f32,
    /// 0 keeps every copy in the centre; 1 spreads them from left to right.
    pub width: f32,
}

impl Default for UnisonPatch {
    fn default() -> Self {
        Self {
            voices: 1,
            detune_cents: 20.0,
            width: 0.5,
        }
    }
}

/// The heard oscillator of a chain: an operator, its unison and its input box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OscPatch {
    /// Key level and key rate are not used.
    pub operator: OperatorPatch,
    pub unison: UnisonPatch,
    /// Which Mods drive it: `[Mod 1, Mod 2, Mod 3]`, summed.
    pub sources: [bool; CHAINS],
    pub depths: ModDepths,
}

/// A chain's modulator, never heard itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModPatch {
    /// A disabled Mod does not run and outputs nothing.
    pub enabled: bool,
    /// Key level and key rate are not used.
    pub operator: OperatorPatch,
    /// Other Mods that phase-modulate this one, summed, by their previous sample. Its own entry
    /// is ignored: that is the operator's feedback.
    pub sources: [bool; CHAINS],
    /// Phase modulation index of those Mods in radians.
    pub stack: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CutoffMode {
    /// The cutoff is `ratio` times the note frequency: it follows the keyboard exactly.
    #[default]
    Ratio,
    /// The cutoff is `cutoff_hz` at C4, moved by key tracking.
    Fixed,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FilterPatch {
    /// Off passes the chains through unfiltered and undriven.
    pub enabled: bool,
    pub kind: FilterType,
    pub slope: FilterSlope,
    pub cutoff_mode: CutoffMode,
    pub ratio: f32,
    pub cutoff_hz: f32,
    /// Fixed mode, 0..1: at 1 the cutoff moves an octave per octave of the note away from C4.
    pub key_tracking: f32,
    /// 0..1: from no peak to close to self-oscillation.
    pub resonance: f32,
    /// 0..1: saturation before the filter, from clean to heavily driven.
    pub drive: f32,
    /// How many octaves the envelope moves the cutoff at its peak.
    pub envelope_octaves: f32,
    /// 0..1: at 1 the envelope depth scales with velocity; at 0 velocity is ignored.
    pub velocity: f32,
    pub envelope: EnvelopePatch,
    /// Which Mods move the cutoff and resonance: `[Mod 1, Mod 2, Mod 3]`, summed.
    pub sources: [bool; CHAINS],
    /// Octaves of cutoff per unit of the sources' signal: audio-rate filter FM.
    pub cutoff_depth: f32,
    pub resonance_depth: f32,
}

impl Default for FilterPatch {
    fn default() -> Self {
        Self {
            enabled: true,
            kind: FilterType::LowPass,
            slope: FilterSlope::Db24,
            cutoff_mode: CutoffMode::Ratio,
            ratio: 8.0,
            cutoff_hz: 2_000.0,
            key_tracking: 0.5,
            resonance: 0.1,
            drive: 0.0,
            envelope_octaves: 0.0,
            velocity: 0.0,
            envelope: EnvelopePatch {
                attack: 0.001,
                decay: 0.4,
                sustain: 0.0,
                release: 0.3,
            },
            sources: [false; CHAINS],
            cutoff_depth: 2.0,
            resonance_depth: 0.0,
        }
    }
}

/// Where a chain's oscillator goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FilterRoute {
    #[default]
    Filter1,
    Filter2,
    Filter3,
    /// Straight to the output, unfiltered.
    Direct,
}

impl FilterRoute {
    /// The filter's index, or `None` for `Direct`.
    pub fn filter(self) -> Option<usize> {
        match self {
            Self::Filter1 => Some(0),
            Self::Filter2 => Some(1),
            Self::Filter3 => Some(2),
            Self::Direct => None,
        }
    }
}

/// One chain: Osc and Mod at the chain's pitch, and where the Osc is heard.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChainPatch {
    /// Whether the Osc is heard. The Mod runs either way if it is on.
    pub enabled: bool,
    /// The chain's pitch above the played note: `12 · octave + interval` semitones plus `fine`.
    pub octave: i32,
    pub interval: Interval,
    pub fine_cents: f32,
    /// -1 (left) to 1 (right), constant power; the unison spreads around it.
    pub pan: f32,
    pub route: FilterRoute,
    pub osc: OscPatch,
    pub modulator: ModPatch,
}

impl ChainPatch {
    fn init(index: usize) -> Self {
        let own = std::array::from_fn(|i| i == index);
        Self {
            enabled: index == 0,
            octave: 0,
            interval: Interval::Root,
            fine_cents: 0.0,
            pan: 0.0,
            route: FilterRoute::Filter1,
            osc: OscPatch {
                operator: OperatorPatch {
                    waveform: fm_core::Waveform::Saw,
                    velocity_sensitivity: 1.0,
                    ..OperatorPatch::default()
                },
                unison: UnisonPatch::default(),
                sources: own,
                depths: ModDepths {
                    phase: 1.0,
                    ..ModDepths::default()
                },
            },
            modulator: ModPatch {
                enabled: false,
                operator: OperatorPatch {
                    fixed_hz: 6.0,
                    ..OperatorPatch::default()
                },
                sources: [false; CHAINS],
                stack: 1.0,
            },
        }
    }

    /// The chain's transposition in semitones, before pitch bend and modulation.
    pub fn semitones(&self) -> f32 {
        (12 * self.octave + self.interval.semitones()) as f32 + self.fine_cents / 100.0
    }
}

/// Which chains a voice-wide modulator (pitch envelope, LFO) acts on. The LFO's cutoff depth
/// moves the filters with the same numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChainSelect {
    #[default]
    All,
    One,
    Two,
    Three,
}

impl ChainSelect {
    pub fn includes(self, index: usize) -> bool {
        match self {
            Self::All => true,
            Self::One => index == 0,
            Self::Two => index == 1,
            Self::Three => index == 2,
        }
    }
}

/// A linear rise from 0 to `amount` semitones, then an exponential fall back to 0 that lands
/// in the decay time. It moves the ratio-mode operators of the selected chains.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PitchEnvelopePatch {
    pub amount: f32,
    pub attack: f32,
    pub decay: f32,
    pub chains: ChainSelect,
}

impl Default for PitchEnvelopePatch {
    fn default() -> Self {
        Self {
            amount: 0.0,
            attack: 0.0,
            decay: 0.2,
            chains: ChainSelect::All,
        }
    }
}

/// One LFO per voice (or one shared, free-running LFO when `retrigger` is off).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LfoPatch {
    pub waveform: LfoWaveform,
    pub rate_hz: f32,
    /// Follow the host tempo instead of `rate_hz`: one cycle every `sync_beats` beats.
    pub sync: bool,
    pub sync_beats: f32,
    pub retrigger: bool,
    /// Seconds after a note starts before the LFO acts, then `fade` seconds to full depth.
    pub delay: f32,
    pub fade: f32,
    /// Vibrato depth in cents (peak).
    pub pitch_cents: f32,
    /// Tremolo 0..1: the oscillator level swings between `1 - amplitude` and 1.
    pub amplitude: f32,
    /// 0..1: the selected chains' Osc input boxes and Mod stacks are scaled by
    /// `1 + index · lfo` (the filters' boxes are not; `cutoff_octaves` moves the filters).
    pub index: f32,
    /// Octaves the selected filters' cutoffs swing (peak).
    pub cutoff_octaves: f32,
    pub chains: ChainSelect,
}

impl Default for LfoPatch {
    fn default() -> Self {
        Self {
            waveform: LfoWaveform::Sine,
            rate_hz: 5.0,
            sync: false,
            sync_beats: 1.0,
            retrigger: true,
            delay: 0.0,
            fade: 0.0,
            pitch_cents: 0.0,
            amplitude: 0.0,
            index: 0.0,
            cutoff_octaves: 0.0,
            chains: ChainSelect::All,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VoicePatch {
    pub mode: VoiceMode,
    /// Mono and legato: seconds to glide from one note's pitch to the next.
    pub glide: f32,
    pub pitch_envelope: PitchEnvelopePatch,
    pub lfo: LfoPatch,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Patch {
    pub chains: [ChainPatch; CHAINS],
    pub filters: [FilterPatch; CHAINS],
    pub voice: VoicePatch,
    /// Linear gain on the sum of every voice.
    pub master_gain: f32,
}

impl Default for Patch {
    fn default() -> Self {
        Self {
            chains: std::array::from_fn(ChainPatch::init),
            filters: [FilterPatch::default(); CHAINS],
            voice: VoicePatch::default(),
            master_gain: 0.5,
        }
    }
}

impl Patch {
    /// Which filters have a heard chain playing through them.
    pub fn filters_in_use(&self) -> [bool; CHAINS] {
        let mut used = [false; CHAINS];
        for chain in self.chains.iter().filter(|chain| chain.enabled) {
            if let Some(filter) = chain.route.filter() {
                used[filter] = true;
            }
        }
        used
    }

    /// Which Mods reach something heard: an Osc of a heard chain, a filter in use, or another
    /// Mod that does. Disabled Mods reach nothing.
    pub fn mods_in_use(&self) -> [bool; CHAINS] {
        let filters = self.filters_in_use();
        let mut used = [false; CHAINS];
        for (target, chain) in self.chains.iter().enumerate() {
            for (source, used) in used.iter_mut().enumerate() {
                if (chain.enabled && chain.osc.sources[source])
                    || (filters[target] && self.filters[target].sources[source])
                {
                    *used = true;
                }
            }
        }
        // A Mod stacked into a used Mod is used too; three passes cover the longest chain.
        for _ in 0..CHAINS {
            for target in 0..CHAINS {
                let modulator = &self.chains[target].modulator;
                if !(used[target] && modulator.enabled) {
                    continue;
                }
                for source in (0..CHAINS).filter(|&source| source != target) {
                    if modulator.sources[source] {
                        used[source] = true;
                    }
                }
            }
        }
        for (used, chain) in used.iter_mut().zip(&self.chains) {
            *used &= chain.modulator.enabled;
        }
        used
    }

    /// A copy with every value clamped into `limits`, NaNs replaced.
    pub fn sanitized(&self) -> Self {
        let mut patch = *self;
        for chain in &mut patch.chains {
            chain.sanitize();
        }
        for filter in &mut patch.filters {
            filter.sanitize();
        }
        patch.voice.sanitize();
        patch.master_gain = limits::MASTER_GAIN.clamp(patch.master_gain);
        patch
    }
}

impl ChainPatch {
    fn sanitize(&mut self) {
        self.octave = self.octave.clamp(-limits::OCTAVES, limits::OCTAVES);
        self.fine_cents = limits::FINE_CENTS.clamp(self.fine_cents);
        self.pan = limits::PAN.clamp(self.pan);
        sanitize_operator(&mut self.osc.operator);
        let unison = &mut self.osc.unison;
        unison.voices = unison.voices.clamp(1, limits::MAX_UNISON);
        unison.detune_cents = limits::UNISON_DETUNE_CENTS.clamp(unison.detune_cents);
        unison.width = limits::UNISON_WIDTH.clamp(unison.width);
        self.osc.depths.sanitize();
        sanitize_operator(&mut self.modulator.operator);
        self.modulator.stack = limits::STACK.clamp(self.modulator.stack);
    }
}

/// Tumeric FM's limits, without keyboard scaling.
fn sanitize_operator(operator: &mut OperatorPatch) {
    operator.sanitize();
    operator.key_level = 0.0;
    operator.key_rate = 0.0;
}

impl FilterPatch {
    fn sanitize(&mut self) {
        self.ratio = limits::FILTER_RATIO.clamp(self.ratio);
        self.cutoff_hz = limits::FILTER_CUTOFF_HZ.clamp(self.cutoff_hz);
        self.key_tracking = limits::FILTER_KEY_TRACKING.clamp(self.key_tracking);
        self.resonance = limits::FILTER_RESONANCE.clamp(self.resonance);
        self.drive = limits::FILTER_DRIVE.clamp(self.drive);
        self.envelope_octaves = limits::FILTER_ENVELOPE_OCTAVES.clamp(self.envelope_octaves);
        self.velocity = limits::FILTER_VELOCITY.clamp(self.velocity);
        self.envelope.sanitize();
        self.cutoff_depth = limits::CUTOFF_DEPTH_OCTAVES.clamp(self.cutoff_depth);
        self.resonance_depth = limits::RESONANCE_DEPTH.clamp(self.resonance_depth);
    }
}

impl VoicePatch {
    fn sanitize(&mut self) {
        self.glide = limits::GLIDE_SECONDS.clamp(self.glide);
        let envelope = &mut self.pitch_envelope;
        envelope.amount = limits::PITCH_ENVELOPE_SEMITONES.clamp(envelope.amount);
        envelope.attack = limits::ENVELOPE_SECONDS.clamp(envelope.attack);
        envelope.decay = limits::ENVELOPE_SECONDS.clamp(envelope.decay);
        let lfo = &mut self.lfo;
        lfo.rate_hz = limits::LFO_HZ.clamp(lfo.rate_hz);
        lfo.sync_beats = limits::LFO_SYNC_BEATS.clamp(lfo.sync_beats);
        lfo.delay = limits::LFO_SECONDS.clamp(lfo.delay);
        lfo.fade = limits::LFO_SECONDS.clamp(lfo.fade);
        lfo.pitch_cents = limits::LFO_PITCH_CENTS.clamp(lfo.pitch_cents);
        lfo.amplitude = limits::LFO_AMPLITUDE.clamp(lfo.amplitude);
        lfo.index = limits::LFO_INDEX.clamp(lfo.index);
        lfo.cutoff_octaves = limits::LFO_CUTOFF_OCTAVES.clamp(lfo.cutoff_octaves);
    }
}

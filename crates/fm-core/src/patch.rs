//! The patch: plain data describing every setting. The plugin fills one per block.
//!
//! Operators are named by chain: Carrier 1, A1 and B1 in chain 1 (`chains[0]`), Carrier 2, A2
//! and B2 in chain 2. Each carrier and each A has an input box choosing its sources and depths.
//! `Patch::default()` is the init patch: Carrier 1 is a sine phase-modulated by a sine A1 at
//! index 1, B1 is off, chain 2 is off, and every input box takes only its own chain.

use crate::filter::{FilterSlope, FilterType};
use crate::limits;
use crate::modulation::ModDepths;
use crate::routing::Routing;
use crate::waveform::Waveform;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PitchMode {
    /// Frequency is `ratio · note frequency`.
    #[default]
    Ratio,
    /// Frequency is `fixed_hz`, whatever the note.
    Fixed,
}

/// Times in seconds, sustain as a level 0..1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EnvelopePatch {
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
}

impl Default for EnvelopePatch {
    fn default() -> Self {
        Self {
            attack: 0.005,
            decay: 0.25,
            sustain: 1.0,
            release: 0.25,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OperatorPatch {
    pub waveform: Waveform,
    /// 0..1; what it does depends on the waveform, see `Waveform`.
    pub shape: f32,
    pub pitch_mode: PitchMode,
    /// Ratio mode: 0 means 0.5, otherwise the integer ratio.
    pub coarse: u8,
    /// Ratio mode: added to the coarse ratio.
    pub fine: f32,
    /// Fixed mode frequency.
    pub fixed_hz: f32,
    /// Applies in both modes.
    pub detune_cents: f32,
    /// Linear output gain 0..1.
    pub level: f32,
    /// 0: velocity is ignored; 1: gain follows velocity linearly.
    pub velocity_sensitivity: f32,
    /// Self phase modulation index in radians.
    pub feedback: f32,
    pub envelope: EnvelopePatch,
    /// -1..1: the level changes by `key_level × 6 dB` per octave away from C4 (doubling per
    /// octave at 1), within ±4 octaves.
    pub key_level: f32,
    /// 0..1: envelope times shrink by `2^(key_rate × octaves above C4)`, so higher notes
    /// move faster (and lower ones slower), within ±4 octaves.
    pub key_rate: f32,
}

impl Default for OperatorPatch {
    fn default() -> Self {
        Self {
            waveform: Waveform::Sine,
            shape: 0.0,
            pitch_mode: PitchMode::Ratio,
            coarse: 1,
            fine: 0.0,
            fixed_hz: 440.0,
            detune_cents: 0.0,
            level: 1.0,
            velocity_sensitivity: 0.0,
            feedback: 0.0,
            envelope: EnvelopePatch::default(),
            key_level: 0.0,
            key_rate: 0.0,
        }
    }
}

impl OperatorPatch {
    /// Ratio to the note frequency in ratio mode, before detune.
    pub fn ratio(&self) -> f32 {
        coarse_ratio(self.coarse) + self.fine
    }
}

pub fn coarse_ratio(coarse: u8) -> f32 {
    if coarse == 0 { 0.5 } else { coarse as f32 }
}

/// A or B: a plain signal generator. Where its output goes is chosen at the receiving end, in
/// that operator's `InputPatch`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModulatorPatch {
    /// A disabled modulator does not run. A disabled A outputs its input box's combined signal
    /// unchanged; a disabled B outputs nothing.
    pub enabled: bool,
    pub operator: OperatorPatch,
}

impl ModulatorPatch {
    fn init(enabled: bool) -> Self {
        Self {
            enabled,
            operator: OperatorPatch {
                fixed_hz: 6.0,
                ..OperatorPatch::default()
            },
        }
    }
}

/// How two selected sources combine in an input box.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InputMode {
    /// `m = w1 · m1 + w2 · m2`, the weights set by `InputPatch::balance`.
    #[default]
    Parallel,
    /// Source 1 phase-modulates source 2, and that stack drives the operator.
    FirstIntoSecond,
    /// Source 2 phase-modulates source 1, and that stack drives the operator.
    SecondIntoFirst,
}

/// What drives one operator: A1 and A2 take B1 and/or B2, Carrier 1 and Carrier 2 take A1
/// and/or A2.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InputPatch {
    /// Which of the two sources are connected: `[B1, B2]` for an A, `[A1, A2]` for a carrier.
    pub sources: [bool; 2],
    /// Only used when both sources are connected.
    pub mode: InputMode,
    /// Parallel mode, -1..1: weights `min(1, 1 - balance)` and `min(1, 1 + balance)`, so the
    /// centre gives both sources full weight and the ends one source only.
    pub balance: f32,
    /// Series mode: the phase modulation index (radians) of the first source into the second.
    pub stack: f32,
    /// How the combined signal drives this operator.
    pub depths: ModDepths,
}

impl InputPatch {
    /// Connected to the source in the operator's own chain only, at phase depth 1.
    fn init(chain: usize) -> Self {
        Self {
            sources: [chain == 0, chain == 1],
            mode: InputMode::Parallel,
            balance: 0.0,
            stack: 1.0,
            depths: ModDepths {
                phase: 1.0,
                ..ModDepths::default()
            },
        }
    }
}

/// The parallel weights of an input box's two sources for a balance of -1..1: both 1 at the
/// centre, one of them falling to 0 toward either end.
pub fn balance_weights(balance: f32) -> [f32; 2] {
    [(1.0 - balance).min(1.0), (1.0 + balance).min(1.0)]
}

/// One row of operators: Carrier, A and B, with the input boxes of the carrier and A. Its
/// transpose and fine tune set the pitch of all three operators.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChainPatch {
    /// Whether this chain's carrier is heard. Its A and B still run if they drive the other
    /// chain.
    pub enabled: bool,
    pub transpose_semitones: i32,
    pub fine_tune_cents: f32,
    pub carrier: OperatorPatch,
    /// What drives the carrier: A1 and/or A2.
    pub carrier_input: InputPatch,
    pub mod_a: ModulatorPatch,
    /// What drives A: B1 and/or B2.
    pub mod_a_input: InputPatch,
    pub mod_b: ModulatorPatch,
}

impl ChainPatch {
    fn init(enabled: bool, chain: usize) -> Self {
        Self {
            enabled,
            transpose_semitones: 0,
            fine_tune_cents: 0.0,
            carrier: OperatorPatch {
                velocity_sensitivity: 1.0,
                ..OperatorPatch::default()
            },
            carrier_input: InputPatch::init(chain),
            mod_a: ModulatorPatch::init(true),
            mod_a_input: InputPatch::init(chain),
            mod_b: ModulatorPatch::init(false),
        }
    }

    /// Carrier, A and B.
    pub fn operators_mut(&mut self) -> [&mut OperatorPatch; 3] {
        [
            &mut self.carrier,
            &mut self.mod_a.operator,
            &mut self.mod_b.operator,
        ]
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EqPatch {
    pub low_db: f32,
    pub mid_db: f32,
    pub mid_hz: f32,
    pub high_db: f32,
}

impl EqPatch {
    /// The EQ's gain in dB at `hz`, for drawing its curve.
    pub fn response_db(&self, hz: f32, sample_rate: f32) -> f32 {
        crate::eq::response_db(&self.sanitized(), hz, sample_rate)
    }

    fn sanitized(&self) -> Self {
        Self {
            low_db: limits::EQ_GAIN_DB.clamp(self.low_db),
            mid_db: limits::EQ_GAIN_DB.clamp(self.mid_db),
            mid_hz: limits::EQ_MID_HZ.clamp(self.mid_hz),
            high_db: limits::EQ_GAIN_DB.clamp(self.high_db),
        }
    }
}

/// Mixer settings for one chain's bus.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChannelPatch {
    /// Linear gain 0..1.
    pub level: f32,
    /// -1 (left) to 1 (right), constant power.
    pub pan: f32,
    pub eq: EqPatch,
}

impl Default for ChannelPatch {
    fn default() -> Self {
        Self {
            level: 1.0,
            pan: 0.0,
            eq: EqPatch {
                mid_hz: 1_000.0,
                ..EqPatch::default()
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MixerPatch {
    pub channels: [ChannelPatch; 2],
    /// Linear gain applied after summing the channels.
    pub master_gain: f32,
}

impl Default for MixerPatch {
    fn default() -> Self {
        Self {
            channels: [ChannelPatch::default(); 2],
            master_gain: 0.5,
        }
    }
}

/// Which chains a voice-wide modulator (pitch envelope, LFO) acts on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChainSelect {
    #[default]
    Both,
    One,
    Two,
}

impl ChainSelect {
    /// Whether chain `index` (0 or 1) is selected.
    pub fn includes(self, index: usize) -> bool {
        match self {
            Self::Both => true,
            Self::One => index == 0,
            Self::Two => index == 1,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VoiceMode {
    /// Up to 16 notes at once.
    #[default]
    Poly,
    /// One note at a time; each new note restarts the envelopes.
    Mono,
    /// One note at a time; a note played while another is held glides there without
    /// restarting the envelopes.
    Legato,
}

/// A pitch envelope for the whole voice: a linear rise from 0 to `amount` semitones, then an
/// exponential fall back to 0 that lands in the decay time. It moves ratio-mode operators of
/// the selected chains.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PitchEnvelopePatch {
    /// Semitones, ±48.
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
            chains: ChainSelect::Both,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LfoWaveform {
    #[default]
    Sine,
    Triangle,
    Square,
    /// A new random value every cycle.
    SampleHold,
}

/// One LFO per voice (or one shared, free-running LFO when `retrigger` is off).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LfoPatch {
    pub waveform: LfoWaveform,
    pub rate_hz: f32,
    /// Follow the host tempo instead of `rate_hz`: one cycle every `sync_beats` beats.
    pub sync: bool,
    pub sync_beats: f32,
    /// Restart each note's LFO at the note; otherwise all voices share one running LFO.
    pub retrigger: bool,
    /// Seconds after a note starts before the LFO acts, then `fade` seconds to full depth.
    pub delay: f32,
    pub fade: f32,
    /// Vibrato depth in cents (peak).
    pub pitch_cents: f32,
    /// Tremolo 0..1: the carrier gain swings between `1 - amplitude` and 1.
    pub amplitude: f32,
    /// 0..1: every input box's depths are scaled by `1 + index · lfo`.
    pub index: f32,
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
            chains: ChainSelect::Both,
        }
    }
}

/// Settings for the whole voice: note handling, pitch envelope and LFO.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VoicePatch {
    pub mode: VoiceMode,
    /// Mono and legato: seconds to glide from one note's pitch to the next.
    pub glide: f32,
    pub pitch_envelope: PitchEnvelopePatch,
    pub lfo: LfoPatch,
}

/// The voice filter: each voice filters both chains' signals after its carriers, with a cutoff
/// set at C4 that follows the key and the filter's own envelope. Off in the init patch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FilterPatch {
    pub enabled: bool,
    pub kind: FilterType,
    pub slope: FilterSlope,
    /// Cutoff at C4 with the envelope at zero.
    pub cutoff_hz: f32,
    /// 0..1: from no peak to close to self-oscillation.
    pub resonance: f32,
    /// 0..1: at 1 the cutoff moves an octave per octave of the note away from C4.
    pub key_tracking: f32,
    /// How many octaves the envelope moves the cutoff at its peak, ±8.
    pub envelope_octaves: f32,
    /// 0..1: at 1 the envelope depth scales with velocity; at 0 velocity is ignored.
    pub velocity: f32,
    pub envelope: EnvelopePatch,
}

impl Default for FilterPatch {
    fn default() -> Self {
        Self {
            enabled: false,
            kind: FilterType::LowPass,
            slope: FilterSlope::Db12,
            cutoff_hz: 2_000.0,
            resonance: 0.1,
            key_tracking: 0.0,
            envelope_octaves: 0.0,
            velocity: 0.0,
            envelope: EnvelopePatch {
                attack: 0.001,
                decay: 0.3,
                sustain: 0.0,
                release: 0.3,
            },
        }
    }
}

impl FilterPatch {
    /// The filter's gain in dB at `hz` for a note at C4 with the envelope at zero, for drawing
    /// its curve.
    pub fn response_db(&self, hz: f32, sample_rate: f32) -> f32 {
        let filter = self.sanitized();
        let cutoff = filter
            .cutoff_hz
            .min(limits::FILTER_MAX_NYQUIST * sample_rate / 2.0);
        crate::filter::response_db(
            filter.kind,
            filter.slope,
            cutoff,
            filter.resonance,
            hz,
            sample_rate,
        )
    }

    fn sanitized(&self) -> Self {
        let mut filter = *self;
        filter.cutoff_hz = limits::FILTER_CUTOFF_HZ.clamp(filter.cutoff_hz);
        filter.resonance = limits::FILTER_RESONANCE.clamp(filter.resonance);
        filter.key_tracking = limits::FILTER_KEY_TRACKING.clamp(filter.key_tracking);
        filter.envelope_octaves = limits::FILTER_ENVELOPE_OCTAVES.clamp(filter.envelope_octaves);
        filter.velocity = limits::FILTER_VELOCITY.clamp(filter.velocity);
        filter.envelope.sanitize();
        filter
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Patch {
    pub chains: [ChainPatch; 2],
    pub mixer: MixerPatch,
    pub filter: FilterPatch,
    pub voice: VoicePatch,
}

impl Default for Patch {
    fn default() -> Self {
        Self {
            chains: [ChainPatch::init(true, 0), ChainPatch::init(false, 1)],
            mixer: MixerPatch::default(),
            filter: FilterPatch::default(),
            voice: VoicePatch::default(),
        }
    }
}

impl Patch {
    /// The routing switches, with a carrier heard when its chain is on.
    pub fn routing(&self) -> Routing {
        let [one, two] = &self.chains;
        Routing {
            carriers: [one.enabled, two.enabled],
            a_enabled: [one.mod_a.enabled, two.mod_a.enabled],
            b_enabled: [one.mod_b.enabled, two.mod_b.enabled],
            carrier_sources: [one.carrier_input.sources, two.carrier_input.sources],
            a_sources: [one.mod_a_input.sources, two.mod_a_input.sources],
        }
    }

    /// A copy with every value clamped into `limits`, NaNs replaced.
    pub fn sanitized(&self) -> Self {
        let mut patch = *self;
        for chain in &mut patch.chains {
            chain.sanitize();
        }
        patch.mixer.sanitize();
        patch.filter = patch.filter.sanitized();
        patch.voice.sanitize();
        patch
    }
}

impl ChainPatch {
    fn sanitize(&mut self) {
        let range = limits::TRANSPOSE_SEMITONES;
        self.transpose_semitones = self.transpose_semitones.clamp(-range, range);
        self.fine_tune_cents = limits::FINE_TUNE_CENTS.clamp(self.fine_tune_cents);
        for operator in self.operators_mut() {
            operator.sanitize();
        }
        for input in [&mut self.carrier_input, &mut self.mod_a_input] {
            input.sanitize();
        }
    }
}

impl InputPatch {
    fn sanitize(&mut self) {
        self.balance = limits::BALANCE.clamp(self.balance);
        self.stack = limits::STACK.clamp(self.stack);
        self.depths.sanitize();
    }
}

impl ModDepths {
    /// Clamps every depth into `limits`.
    pub fn sanitize(&mut self) {
        self.phase = limits::PHASE_DEPTH.clamp(self.phase);
        self.frequency = limits::FREQUENCY_DEPTH.clamp(self.frequency);
        self.amplitude = limits::AMPLITUDE_DEPTH.clamp(self.amplitude);
        self.shape = limits::SHAPE_DEPTH.clamp(self.shape);
    }
}

impl OperatorPatch {
    /// Clamps every value into `limits`.
    pub fn sanitize(&mut self) {
        self.shape = limits::SHAPE.clamp(self.shape);
        self.coarse = self.coarse.min(limits::MAX_COARSE);
        self.fine = limits::FINE.clamp(self.fine);
        self.fixed_hz = limits::FIXED_HZ.clamp(self.fixed_hz);
        self.detune_cents = limits::DETUNE_CENTS.clamp(self.detune_cents);
        self.level = limits::LEVEL.clamp(self.level);
        self.velocity_sensitivity = limits::VELOCITY_SENSITIVITY.clamp(self.velocity_sensitivity);
        self.feedback = limits::FEEDBACK.clamp(self.feedback);
        self.envelope.sanitize();
        self.key_level = limits::KEY_LEVEL.clamp(self.key_level);
        self.key_rate = limits::KEY_RATE.clamp(self.key_rate);
    }
}

impl EnvelopePatch {
    /// Clamps every value into `limits`.
    pub fn sanitize(&mut self) {
        self.attack = limits::ENVELOPE_SECONDS.clamp(self.attack);
        self.decay = limits::ENVELOPE_SECONDS.clamp(self.decay);
        self.sustain = limits::SUSTAIN.clamp(self.sustain);
        self.release = limits::ENVELOPE_SECONDS.clamp(self.release);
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
    }
}

impl MixerPatch {
    fn sanitize(&mut self) {
        for channel in &mut self.channels {
            channel.level = limits::CHANNEL_LEVEL.clamp(channel.level);
            channel.pan = limits::PAN.clamp(channel.pan);
            channel.eq = channel.eq.sanitized();
        }
        self.master_gain = limits::MASTER_GAIN.clamp(self.master_gain);
    }
}

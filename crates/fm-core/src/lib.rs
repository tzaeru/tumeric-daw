//! FM synth DSP, plain Rust with no plugin or GUI dependencies.
//!
//! Every voice plays two chains of three operators: Carrier 1, A1, B1 and Carrier 2, A2, B2.
//! B's drive A's and A's drive carriers. Each receiving operator has an input box that picks
//! its sources (either chain or both), combines two of them in parallel or as a series stack,
//! and drives the operator's internals (phase, frequency, amplitude, shape) through its depth
//! knobs. A modulator never processes the next operator's output. Each voice can run both
//! carrier outputs through its own filter ([`FilterPatch`], off by default) swept by its own
//! envelope. Each chain's output then sums over voices into a mono bus that is EQ'd, panned
//! and mixed. The EQ, pan and levels are linear, so filtering before them sounds the same as
//! filtering each voice's stereo mix after them, without an EQ per voice.
//!
//! Fill a [`Patch`], pass it to [`Synth::set_patch`] before each block, send notes, and call
//! [`Synth::render`]. For sample-accurate timing, split blocks at event times.

mod allocator;
mod blep;
mod chain;
mod controls;
mod envelope;
mod eq;
mod filter;
mod glide;
mod input;
mod key_stack;
mod lfo;
pub mod limits;
mod mixer;
mod modulation;
mod noise;
mod operator;
mod oscillator;
mod patch;
mod pitch_envelope;
mod routing;
mod smoothing;
mod synth;
mod voice;
mod voice_filter;
mod voice_modulation;
mod voices;
mod waveform;

pub use filter::{FilterSlope, FilterType};

/// Building blocks for other synths (Tumeric Hybrid, Sub and LA): an operator and its shared
/// controls, the oscillator and envelope inside it, ramped modulation depths, the pitch envelope
/// and LFO every voice runs, note handling (each voice's note with its glide, the held keys, and
/// the voices with allocation, mono and legato), and the parameter ramp.
pub mod parts {
    pub use crate::controls::OperatorControls;
    pub use crate::envelope::{Envelope, EnvelopeRates};
    pub use crate::glide::Glide;
    pub use crate::key_stack::KeyStack;
    pub use crate::modulation::{DepthRamps, ModInput};
    pub use crate::operator::Operator;
    pub use crate::oscillator::{Oscillator, periodic};
    pub use crate::smoothing::ramp;
    pub use crate::voice_modulation::{LfoOutput, VoiceControls, VoiceModulators, is_moving_or_on};
    pub use crate::voices::{Note, PlayingVoice, Voices, hash_seed, key_hz};
}
pub use modulation::ModDepths;
pub use patch::{
    ChainPatch, ChainSelect, ChannelPatch, EnvelopePatch, EqPatch, FilterPatch, InputMode,
    InputPatch, LfoPatch, LfoWaveform, MixerPatch, ModulatorPatch, OperatorPatch, Patch,
    PitchEnvelopePatch, PitchMode, VoiceMode, VoicePatch, balance_weights, coarse_ratio,
};
pub use routing::{Reach, Routing};
pub use synth::Synth;
pub use voices::MAX_VOICES;
pub use waveform::Waveform;

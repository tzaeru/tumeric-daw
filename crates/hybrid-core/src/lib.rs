//! Tumeric Hybrid's DSP: a three-oscillator subtractive synth whose oscillators are FM
//! operators. Plain Rust with no plugin or GUI dependencies.
//!
//! Every note plays three chains. A chain is an oscillator (Osc, with up to seven detuned
//! unison copies) and its modulator (Mod), both Tumeric FM operators, and the chain plays
//! through one of three filters or straight out. Each Osc and each filter has an input box
//! that sums any of the three Mods and drives its internals: an Osc's phase, frequency, level
//! and shape, a filter's cutoff and resonance (at audio rate, filter FM). Mods can also
//! phase-modulate each other. Each filter drives a saturator into a resonant 12 or 24 dB
//! state-variable filter with its own envelope, its cutoff set as a ratio of the note or in
//! hertz. A pitch envelope, an LFO and glide act on the whole voice.
//!
//! [`harmony`] has the musical helpers: named intervals, chords across the three oscillators,
//! starting ratios for FM and what a ratio does to the harmonics.
//!
//! Fill a [`Patch`], pass it to [`Synth::set_patch`] before each block, send notes, and call
//! [`Synth::render`]. For sample-accurate timing, split blocks at event times.

mod controls;
mod filter;
pub mod harmony;
pub mod limits;
mod patch;
mod synth;
mod unison;
mod voice;

pub use filter::response_db;
pub use harmony::Interval;
pub use patch::{
    ChainPatch, ChainSelect, CutoffMode, EnvelopePatch, FilterPatch, FilterRoute, FilterSlope,
    FilterType, LfoPatch, LfoWaveform, ModDepths, ModPatch, OperatorPatch, OscPatch, Patch,
    PitchEnvelopePatch, PitchMode, UnisonPatch, VoiceMode, VoicePatch,
};
pub use synth::{MAX_VOICES, Synth};

pub use fm_core::Waveform;

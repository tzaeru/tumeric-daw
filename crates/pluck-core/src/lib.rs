//! Tumeric Pluck's DSP: physically modelled plucked and struck strings. Plain Rust with no
//! plugin or GUI dependencies.
//!
//! Every note plays a course of one to three strings. Each string is a digital waveguide
//! (extended Karplus-Strong): a delay line read at a fractional delay, a chain of allpasses for
//! stiffness and a one-pole loss filter whose design gives every key the same decay time.
//! A stroke (a pluck through a brightness low-pass, or a hammer's force pulse) is placed along
//! the string by a comb and fed into the loop. On note-off a damper glides the loss filter to a
//! muted design. The voices' sum drives a bank of sympathetic strings, and a small bank of body
//! resonators colours the result.
//!
//! Fill a [`Patch`], pass it to [`Synth::set_patch`] before each block, send notes, and call
//! [`Synth::render`]. For sample-accurate timing, split blocks at event times.

pub mod body;
pub mod delay;
pub mod dispersion;
pub mod excitation;
pub mod limits;
pub mod loss;
mod patch;
pub mod sympathetic;
mod synth;
pub mod tremolo;
mod vibrato;
mod voice;
pub mod waveguide;

pub use patch::{
    Body, BodyPatch, Excitation, ExcitationPatch, OutputPatch, Patch, PitchPatch, ReleasePatch,
    StringPatch, SympatheticPatch, SympatheticSet, TremoloPatch,
};
pub use synth::{CEILING, CONTROL_BLOCK, KNEE, LOWEST_HZ, MAX_VOICES, Synth};

/// Equal-tempered frequency of MIDI key `key`, with A4 (key 69) at 440 Hz.
pub fn key_hz(key: f32) -> f32 {
    440.0 * ((key - 69.0) / 12.0).exp2()
}

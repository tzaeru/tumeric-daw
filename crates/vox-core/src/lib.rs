//! Tumeric Vox's DSP: a voice that says short things, "oi", "hmm", "oh?", "moi!". Plain Rust
//! with no plugin or GUI dependencies.
//!
//! A word is written one letter per sound ([`text`]) and laid out in time as a [`score`]: the
//! shapes the mouth aims for, when voice, breath and hiss come and go, and the melody the
//! punctuation asks for. A [`performer`] follows the score with the inertia of a mouth. The
//! sound itself is a source and a filter: the [`glottis`] makes one Liljencrants-Fant pulse
//! per period, and the [`tract`] is a chain of formant resonators with a branch for the nose
//! and one for hisses. Who is speaking, and in what mood, is resolved from a few sliders into
//! a [`timbre`].
//!
//! Fill a [`Patch`], pass it to [`Synth::set_patch`] before each block, send notes, and call
//! [`Synth::render`]. For sample-accurate timing, split blocks at event times.

pub mod glottis;
pub mod limits;
mod patch;
pub mod performer;
pub mod phone;
pub mod score;
mod synth;
pub mod text;
pub mod timbre;
pub mod tract;
mod voice;
mod word;

pub use patch::{CharacterPatch, Mood, OutputPatch, Patch, PitchPatch, SourcePatch, SpeechPatch};
pub use synth::{CEILING, KNEE, MAX_VOICES, Synth};
pub use text::{Ending, Utterance};
pub use timbre::{SPEAKING_PITCH, Timbre};
pub use voice::CONTROL;
pub use word::Word;

/// Equal-tempered frequency of MIDI key `key`, with A4 (key 69) at 440 Hz.
pub fn key_hz(key: f32) -> f32 {
    440.0 * ((key - 69.0) / 12.0).exp2()
}

//! Tumeric Chip's DSP: a C64 SID-style synth. Plain Rust with no plugin or GUI dependencies.
//!
//! Every voice plays up to three oscillators computed as the SID computes them: a 24-bit phase
//! accumulator read as 12-bit waveforms, noise from the 23-bit shift register, ring modulation
//! and hard sync from the previous oscillator, and an ADSR per oscillator stepping through the
//! chip's rate table. Oscillators can go through the voice's filter (the chip's one filter,
//! 6581 or 8580 flavour). The C64 player tricks (pulse sweep, vibrato, slide, attack wave and
//! drum mode) are re-evaluated once per 50 or 60 Hz frame, or every sample; the filter's
//! envelope and LFO always move smoothly.
//! Voices run oversampled; one decimator brings their sum to the host rate, and the output
//! stage applies the master volume and removes DC.
//!
//! Fill a [`Patch`], pass it to [`Synth::set_patch`] before each block, send notes, and call
//! [`Synth::render`]. For sample-accurate timing, split blocks at event times.

mod controls;
pub mod decimator;
pub mod envelope;
pub mod filter;
mod keys;
pub mod limits;
mod oscillator;
mod patch;
mod synth;
mod tricks;
mod voice;
mod waveform;

pub use envelope::{Envelope, EnvelopePatch};
pub use filter::{Model, Modes};
pub use patch::{
    ArpeggioPatch, AttackWavePatch, Chord, DrumPatch, FilterPatch, FrameRate, OSCILLATORS,
    OscillatorPatch, OutputPatch, Patch, PlayMode, PlayPatch, SlidePatch, SweepMode, SweepPatch,
    TricksPatch, VibratoPatch,
};
pub use synth::{MAX_OVERSAMPLING, MAX_VOICES, Synth, TARGET_INTERNAL_RATE, oversampling_for};
pub use voice::OSCILLATOR_GAIN;
pub use waveform::Waveform;

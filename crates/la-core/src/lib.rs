//! Tumeric LA's DSP: an instrument in the spirit of linear arithmetic synthesis (the Roland
//! MT-32's), plain Rust with no plugin or GUI dependencies.
//!
//! A patch is four partials in two pairs. Each partial is a band-limited square or saw, or one
//! of a built-in set of PCM transients and loops the synth generates itself at startup; then a
//! resonant low-pass (TVF) and an amplifier (TVA), each with its own envelope, and a pitch
//! envelope. Each pair mixes its partials or ring-modulates the first by the second. The voices
//! sum into a stereo output, which can pass a model of the era's converter (Vintage).
//!
//! Fill a [`Patch`], pass it to [`Synth::set_patch`] before each block, send notes, and call
//! [`Synth::render`]. For sample-accurate timing, split blocks at event times.

mod allocator;
mod controls;
mod envelope;
mod fast_math;
mod interpolation;
mod lfo;
pub mod limits;
mod partial;
mod patch;
pub mod pcm;
mod synth;
mod tvf;
pub mod vintage;
mod voice;
mod waveform;

pub use patch::{
    AdsrPatch, CommonPatch, PartialPatch, Patch, PcmWave, PitchEnvelopePatch, PitchPatch, Source,
    Structure, TvaEnvelopePatch, TvaPatch, TvfPatch, VoiceMode, Wave, WavePatch,
};
pub use pcm::PcmSet;
pub use synth::{MAX_VOICES, Synth};
pub use vintage::Vintage;

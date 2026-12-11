//! Tumeric Sub's DSP: a one-oscillator subtractive synth for cozy, even basses, and for leads
//! and textures. Plain Rust with no plugin or GUI dependencies.
//!
//! Every note plays one oscillator whose waves (a sine with adjustable harmonics, triangle,
//! saw and square) read the same phase and mix by level, with a sub an octave or two down and
//! soft noise. Per voice it then goes through a drive, a resonant 12 dB high-pass and a
//! resonant 12 or 24 dB low-pass with its own envelope, and an amp envelope. Phantom adds
//! harmonics that keep low notes audible on small speakers. Two LFOs move pitch, cutoff, level,
//! pan, pulse width, harmonics and noise. The voices' sum goes through the level and an EQ.
//!
//! Fill a [`Patch`], pass it to [`Synth::set_patch`] before each block, send notes, and call
//! [`Synth::render`]. For sample-accurate timing, split blocks at event times.

mod controls;
mod drive;
pub mod harmonic_sine;
mod lfo;
pub mod limits;
mod noise;
mod patch;
pub mod phantom;
mod source;
mod synth;
mod voice;

use fx_core::svf::{FilterMode, MultiCoefficients};

pub use patch::{
    AmpPatch, DriveCurve, DrivePatch, EnvelopePatch, EqPatch, FilterSlope, HighPassPatch, LfoPatch,
    LfoRoute, LfoTarget, LfoWave, LowPassPatch, Patch, PhantomPatch, SourcePatch, SubOctave,
    VoiceMode, VoicePatch,
};
pub use source::waveform;
pub use synth::{MAX_VOICES, Synth};

/// The high-pass and low-pass together, in dB at `hz`, for a note at `key` with the envelope
/// and the LFOs at rest: for drawing the curve.
pub fn filter_response_db(patch: &Patch, key: f32, hz: f32, sample_rate: f32) -> f32 {
    let patch = patch.sanitized();
    let (high, low) = (&patch.high_pass, &patch.low_pass);
    let octaves = low.cutoff_hz.log2() + low.key_tracking * (key - limits::KEY_CENTRE) / 12.0;
    let max_hz = limits::FILTER_MAX_NYQUIST * sample_rate / 2.0;
    let cutoff = octaves.exp2().clamp(limits::FILTER_MIN_HZ, max_hz);
    let low_pass = MultiCoefficients::new(
        FilterMode::LowPass,
        low.slope,
        cutoff,
        low.resonance,
        sample_rate,
    );
    let high_pass = controls::high_pass_coefficients(high.cutoff_hz, high.resonance, sample_rate);
    low_pass.response_db(hz, sample_rate) + high_pass.response_db(hz, sample_rate)
}

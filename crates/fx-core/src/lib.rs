//! DSP for Tumeric Effects: plain Rust, testable without a host. One module per effect, plus
//! shared building blocks.
//!
//! Every effect implements [`effect::StereoEffect`]: it takes plain settings in the units of the
//! plugin contract (`ableton-import.md`), smooths them itself and processes stereo blocks.

// Effects
pub mod ambience;
pub mod chorus;
pub mod compressor;
pub mod delay;
pub mod drive;
pub mod ducker;
pub mod eq;
pub mod filter;
pub mod pitch;
pub mod reverb;
pub mod tape;
pub mod tremolo;
pub mod utility;
pub mod vintage_reverb;
pub mod voice;

// Shared building blocks
pub mod allpass;
pub mod cut;
pub mod delay_line;
pub mod effect;
pub mod fading_tap;
pub mod gain;
pub mod hadamard;
pub mod lfo;
pub mod one_pole;
pub mod ramp;
pub mod random_walk;
pub mod ring_out;
pub mod rng;
pub mod smoothing;
pub mod svf;
pub mod tempo;

//! Tumeric Acid's DSP: a mono synth after Roland's TB-303, whose knobs can move with the song
//! by themselves. Plain Rust with no plugin or GUI dependencies.
//!
//! One saw or square goes through a diode ladder low-pass with a decaying envelope on its cutoff,
//! an amp that knows only accents, and a drive that leaves the lows alone. Overlapping notes
//! slide, and hard ones are accented. On top of that:
//!
//! - [`FollowPatch`]: cutoff and resonance follow the note, cutoff the velocity.
//! - [`MotionPatch`]: two slow or fast movements locked to the song's position, each with a
//!   depth for five knobs.
//! - [`MutatePatch`]: accents, slides and octave jumps thrown in by dice that fall the same way
//!   every time the song passes the same place.
//!
//! Fill a [`Patch`], pass it to [`Synth::set_patch`] before each block, tell the synth where the
//! song is ([`Synth::set_transport`]), send notes, and call [`Synth::render`]. For
//! sample-accurate timing, split blocks at event times.

pub mod filter;
pub mod limits;
pub mod motion;
pub mod mutate;
mod oscillator;
mod patch;
mod synth;

pub use motion::Shape;
pub use patch::{DrivePatch, FilterPatch, FollowPatch, MotionPatch, MutatePatch, Patch, Waveform};
pub use synth::{Synth, envelope_range};

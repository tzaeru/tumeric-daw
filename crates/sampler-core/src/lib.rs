//! Tumeric Sampler's DSP: kits of zones that map samples onto keys, decoding, and a real-time
//! engine with looping, envelopes, choke groups and tempo following.
//!
//! Data flow: a [`Kit`] (the stored settings) goes through a [`KitLoader`] off the audio thread
//! and becomes a [`LoadedKit`] (decoded samples and playback regions). The
//! [`BackgroundLoader`]'s thread sends it through a [`KitMailbox`]; the [`Sampler`] picks it up
//! at the start of a block and hands the old kit back to be dropped elsewhere. Kits also live
//! on their own in kit files ([`read_kit_file`], [`write_kit_file`]).

mod background;
mod decode;
mod envelope;
mod kit;
mod kit_file;
mod loader;
mod mailbox;
mod mipmap;
mod reader;
mod sample;
mod sampler;
mod seam;
pub mod state;
mod stretch;
mod voice;

pub use background::BackgroundLoader;
pub use decode::{LoadError, MAX_SECONDS, decode_file, decode_file_up_to, is_audio_file};
pub use kit::{Kit, LoopRegion, Mode, Zone};
pub use kit_file::{KIT_FILE_EXTENSION, KitFileError, is_kit_file, read_kit_file, write_kit_file};
pub use loader::{KitLoader, LoadedKit, LoadedZone, Loop, Playback, Region};
pub use mailbox::KitMailbox;
pub use sample::{Frames, Peaks, SampleData};
pub use sampler::{POLYPHONY, Sampler};

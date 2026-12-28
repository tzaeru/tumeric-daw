//! The song model: plain data that serialises to RON, with no audio dependencies.
//!
//! A [`Song`] holds [`Track`]s; each track has a sound source (a CLAP instrument or a test
//! signal), an effect chain of [`PluginSlot`]s, mixer settings and its own [`Pattern`]s. The
//! tracks are summed into the [`Master`] bus, with an effect chain and a fader of its own. The
//! song's arrangement is a list of [`Clip`]s, each repeating one of a track's patterns.
//!
//! Time is measured in integer [`Tick`]s, `ticks_per_beat` to the beat. The tempo starts at
//! `bpm` and steps at each [`TempoChange`]; [`Timing`] converts ticks to seconds and samples
//! along that map. [`sequence`] turns a song into note and automation events for any tick or
//! sample range, as a pure function the engine and tests share.

mod earlier;
mod error;
mod ids;
pub mod keys;
mod last_export;
pub mod limits;
mod model;
mod plugin_state;
pub mod sequence;
mod sidechain;
mod state_bytes;
mod time;
mod wiring;

pub use earlier::{EarlierLane, EarlierSource};
pub use error::SongError;
pub use ids::{PatternId, SlotId, TrackId};
pub use last_export::{ExportedFormat, ExportedLoop, LastExport};
pub use model::*;
pub use plugin_state::{StateDamage, clap_param_id, crc32};
pub use sidechain::{BrokenSidechain, Sidechain, SidechainTap};
pub use time::{BarPosition, Tick, Timing};
pub use wiring::{Audibility, AuxSend, BrokenCable};

/// The format version written by this crate. Files with a newer version are rejected; older
/// ones load and are saved in this version.
///
/// - 1: plugin state as a bare base64 string.
/// - 2: plugin state as `(length, crc32, data)`.
/// - 3: tempo changes (`tempo_changes`). Later additions that files leave out while unused,
///   so that songs not using them still load in older versions: the master bus (`master`),
///   note lanes (`note_lanes`), a pattern's highlighted scale or chord (`highlight`), a
///   plugin's sidechain track (`sidechain`), the song's last export (`last_export`, and
///   its `layers`), a track's layer (`layer`) and its earlier sources (`earlier`).
pub const FORMAT_VERSION: u32 = 3;

/// Default tick resolution: 96 ticks per beat divides evenly into 1/32 notes and triplets.
pub const DEFAULT_TICKS_PER_BEAT: u32 = 96;

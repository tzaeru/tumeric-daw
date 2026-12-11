//! Starting points for new songs. They hold structure only, never musical content.

use crate::edit::{PluginRef, arrangement, tracks};
use song::{Song, Source};

pub const UNTITLED: &str = "Untitled";

pub fn empty() -> Song {
    Song::new(UNTITLED)
}

/// One track playing `instrument` (or nothing) with an empty one-bar pattern placed at the
/// start.
pub fn one_track(instrument: Option<&PluginRef>) -> Song {
    let mut song = empty();
    let track = match instrument {
        Some(plugin) => tracks::add_instrument_track(&mut song, plugin),
        None => tracks::add_track(&mut song, "Track", Source::None),
    };
    let pattern = song.track(track).expect("just added").patterns[0].id;
    arrangement::place_clip(&mut song, track, pattern, 0);
    song
}

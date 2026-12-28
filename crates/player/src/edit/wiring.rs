//! Cables between tracks: outputs, sends and notes (see [`song::Track::output`] and the fields
//! beside it). Each function returns whether it changed anything, and refuses what would make
//! a loop.

use super::tracks::{add_track, unique_track_name};
use super::{assign, keep_only};
use song::limits::VOLUME_DB;
use song::{AuxSend, Song, Source, Track, TrackId};

/// Appends a track with no sound or patterns of its own, for others to send theirs to.
pub fn add_bus(song: &mut Song) -> TrackId {
    let id = song.new_track_id();
    let name = unique_track_name(song, "Bus");
    song.tracks.push(Track::new(id, name, Source::None));
    id
}

/// Appends a track of notes for other tracks' instruments to play.
pub fn add_notes_track(song: &mut Song) -> TrackId {
    add_track(song, "Notes", Source::None)
}

/// Puts a new bus between `track` and wherever its sound goes now.
pub fn into_new_bus(song: &mut Song, track: TrackId) -> Option<TrackId> {
    let output = song.track(track)?.output;
    let bus = add_bus(song);
    song.track_mut(bus)?.output = output;
    song.track_mut(track)?.output = Some(bus);
    Some(bus)
}

/// Sends the sound of `track` to `to` (`None`: the master bus) instead of where it goes now.
pub fn set_output(song: &mut Song, track: TrackId, to: Option<TrackId>) -> bool {
    if to.is_some_and(|to| !song.can_feed(track, to)) {
        return false;
    }
    let Some(track) = song.track_mut(track) else {
        return false;
    };
    // The whole sound goes there now: a copy on top would only make it louder.
    track.sends.retain(|send| Some(send.track) != to);
    assign(&mut track.output, to)
}

/// Whether `from` may get a send to `to`: no loop, and not where its sound goes already.
pub fn can_send(song: &Song, from: TrackId, to: TrackId) -> bool {
    let goes = song.track(from).is_some_and(|t| t.output == Some(to));
    !goes && song.can_feed(from, to)
}

/// Sends a copy of the sound of `from` to `to`, at `level_db`.
pub fn set_send(song: &mut Song, from: TrackId, to: TrackId, level_db: f32) -> bool {
    if !can_send(song, from, to) {
        return false;
    }
    let level_db = level_db.clamp(*VOLUME_DB.start(), *VOLUME_DB.end());
    let Some(track) = song.track_mut(from) else {
        return false;
    };
    match track.sends.iter_mut().find(|send| send.track == to) {
        Some(send) => assign(&mut send.level_db, level_db),
        None => {
            track.sends.push(AuxSend {
                track: to,
                level_db,
            });
            true
        }
    }
}

pub fn remove_send(song: &mut Song, from: TrackId, to: TrackId) -> bool {
    song.track_mut(from)
        .is_some_and(|track| keep_only(&mut track.sends, |send| send.track != to))
}

/// Has the notes of `from` play the instrument of `to` as well, or no longer.
pub fn set_plays(song: &mut Song, from: TrackId, to: TrackId, plays: bool) -> bool {
    let allowed = song.can_play(from, to);
    let Some(track) = song.track_mut(from) else {
        return false;
    };
    if !plays {
        return keep_only(&mut track.plays, |t| *t != to);
    }
    if !allowed || track.plays.contains(&to) {
        return false;
    }
    track.plays.push(to);
    true
}

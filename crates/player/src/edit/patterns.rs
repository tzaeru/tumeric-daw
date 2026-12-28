//! A track's patterns.

use super::{assign, keep_only};
use song::{Pattern, PatternId, Song, Tick, TrackId};

/// Adds an empty pattern named "Pattern N" to a track.
pub fn add_pattern(song: &mut Song, track: TrackId, length: Tick) -> Option<PatternId> {
    let track = song.track_mut(track)?;
    let id = track.new_pattern_id();
    let name = format!("Pattern {}", id.0);
    track.patterns.push(Pattern::new(id, name, length.max(1)));
    Some(id)
}

/// Copies a pattern with its notes and automation, right after the original.
pub fn duplicate_pattern(song: &mut Song, track: TrackId, pattern: PatternId) -> Option<PatternId> {
    let track = song.track_mut(track)?;
    let index = track.patterns.iter().position(|p| p.id == pattern)?;
    let id = track.new_pattern_id();
    let mut copy = track.patterns[index].clone();
    copy.id = id;
    copy.name = format!("{} copy", copy.name);
    track.patterns.insert(index + 1, copy);
    Some(id)
}

/// Copies a pattern to the end of another track's patterns, under the same name, with its note
/// lanes (velocity and timing). Its plugin automation lanes stay behind: they move the source
/// track's plugins, which the other track does not have.
pub fn copy_pattern_to(
    song: &mut Song,
    from: TrackId,
    pattern: PatternId,
    to: TrackId,
) -> Option<PatternId> {
    let copy = song.track(from)?.pattern(pattern)?.clone();
    add_copy(song, to, copy, false)
}

/// Adds `pattern` to the end of `track`'s patterns under a fresh id, its plugin automation
/// lanes only with `keep_automation` (they move one track's plugins). Returns the new id.
pub fn add_copy(
    song: &mut Song,
    track: TrackId,
    mut pattern: Pattern,
    keep_automation: bool,
) -> Option<PatternId> {
    let target = song.track_mut(track)?;
    pattern.id = target.new_pattern_id();
    if !keep_automation {
        pattern.automation.clear();
    }
    target.patterns.push(pattern);
    Some(target.patterns.last()?.id)
}

/// Removes a pattern and the clips that play it.
pub fn remove_pattern(song: &mut Song, track: TrackId, pattern: PatternId) -> bool {
    let Some(t) = song.track_mut(track) else {
        return false;
    };
    let removed = keep_only(&mut t.patterns, |p| p.id != pattern);
    // Its id may come to another pattern.
    for earlier in &mut t.earlier {
        earlier.automation.retain(|lane| lane.pattern != pattern);
    }
    song.arrangement
        .retain(|c| !(c.track == track && c.pattern == pattern));
    removed
}

/// The longest pattern [`set_length`] makes.
pub const MAX_LENGTH: Tick = song::limits::MAX_TICK / 1024;

pub fn set_length(song: &mut Song, track: TrackId, pattern: PatternId, length: Tick) -> bool {
    let length = length.clamp(1, MAX_LENGTH);
    song.track_mut(track)
        .and_then(|t| t.pattern_mut(pattern))
        .is_some_and(|p| assign(&mut p.length, length))
}

pub fn rename(song: &mut Song, track: TrackId, pattern: PatternId, name: &str) -> bool {
    song.track_mut(track)
        .and_then(|t| t.pattern_mut(pattern))
        .is_some_and(|p| assign(&mut p.name, name.to_owned()))
}

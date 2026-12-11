//! What the engine plays: the song itself, or a variant of it for pattern mode and the
//! effect bench's A/B comparison. The variants never reach the saved song.

use song::{Clip, LoopRegion, PatternId, Song, TrackId};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlayMode {
    /// The arrangement, following the song's loop region when looping is on.
    #[default]
    Song,
    /// One pattern alone, looped, at the song's starting tempo.
    Pattern,
}

/// An effect chain A/B can bypass.
pub use crate::edit::chains::Chain;

/// How [`playback_song`] derives the song the engine plays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Playback {
    pub mode: PlayMode,
    /// The pattern pattern mode plays.
    pub pattern: Option<(TrackId, PatternId)>,
    /// A chain, a track's or the master's, whose effects are all bypassed (the "A" of an A/B
    /// comparison).
    pub bypass_chain: Option<Chain>,
}

/// The song the engine should play for `song` under `playback`.
pub fn playback_song(song: &Song, playback: &Playback) -> Song {
    let mut out = song.clone();
    if playback.mode == PlayMode::Pattern {
        out.tempo_changes.clear();
        let pattern = playback
            .pattern
            .and_then(|(track, id)| Some((track, song.track(track)?.pattern(id)?)));
        match pattern {
            Some((track, pattern)) => {
                out.arrangement = vec![Clip {
                    track,
                    pattern: pattern.id,
                    start: 0,
                    repeats: 1,
                }];
                out.loop_region = Some(LoopRegion {
                    start: 0,
                    end: pattern.length,
                });
            }
            None => {
                out.arrangement.clear();
                out.loop_region = None;
            }
        }
    }
    let bypassed = playback
        .bypass_chain
        .and_then(|chain| crate::edit::chains::effects_mut(&mut out, chain));
    for slot in bypassed.into_iter().flatten() {
        slot.bypass = true;
    }
    out
}

/// Where `tick` (a song position) falls inside `pattern` of `track`, if a clip plays it
/// there. Used to draw the playhead in the piano roll during song playback.
pub fn position_in_pattern(
    song: &Song,
    track: TrackId,
    pattern: PatternId,
    tick: f64,
) -> Option<f64> {
    let length = song.track(track)?.pattern(pattern)?.length as f64;
    song.arrangement
        .iter()
        .rev()
        .filter(|c| c.track == track && c.pattern == pattern)
        .find_map(|c| {
            let offset = tick - c.start as f64;
            (offset >= 0.0 && offset < length * c.repeats as f64).then(|| offset % length)
        })
}

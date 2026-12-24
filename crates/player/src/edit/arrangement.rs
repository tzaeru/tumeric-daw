//! Clips on the timeline, copying and pasting them, and the loop region.

use super::patterns::{add_copy, add_pattern, duplicate_pattern};
use super::{assign, remove_at};
use song::limits::{MAX_TICK, REPEATS};
use song::{Clip, LoopRegion, Pattern, PatternId, Song, Tick, TrackId};

/// Places one repetition of `pattern` at `start`; returns the clip's index.
pub fn place_clip(song: &mut Song, track: TrackId, pattern: PatternId, start: Tick) -> usize {
    song.arrangement.push(Clip {
        track,
        pattern,
        start,
        repeats: 1,
    });
    song.arrangement.len() - 1
}

/// Adds an empty one-bar pattern to `track` and places a clip of it at `start`, as a
/// double-click on empty lane space does. Returns the pattern and the clip's index.
pub fn new_pattern_clip(
    song: &mut Song,
    track: TrackId,
    start: Tick,
) -> Option<(PatternId, usize)> {
    let bar = song.timing().ticks_per_bar();
    let pattern = add_pattern(song, track, bar)?;
    let start = start.min(MAX_TICK / 2);
    Some((pattern, place_clip(song, track, pattern, start)))
}

/// Adds the ready-made `pattern` to `track` under a fresh id, without plugin automation, and
/// with `start` places a clip of it there. Returns the pattern and the clip's index; `None`
/// when the track is gone.
pub fn add_pattern_clip(
    song: &mut Song,
    track: TrackId,
    pattern: Pattern,
    start: Option<Tick>,
) -> Option<(PatternId, Option<usize>)> {
    let id = add_copy(song, track, pattern, false)?;
    let clip = start.map(|start| place_clip(song, track, id, start.min(MAX_TICK / 2)));
    Some((id, clip))
}

/// A copied clip's pattern as it was when copied, with the patterns pasting it has made.
#[derive(Clone, Debug, PartialEq)]
pub struct Clipboard {
    pub track: TrackId,
    /// The copied pattern, its id included.
    pub pattern: Pattern,
    /// The pattern a paste made on a track, as made, placed again by later pastes there.
    copies: Vec<(TrackId, Pattern)>,
}

impl Clipboard {
    /// Copies `pattern` of `track` as it is now.
    pub fn new(song: &Song, track: TrackId, pattern: PatternId) -> Option<Self> {
        Some(Self {
            track,
            pattern: song.track(track)?.pattern(pattern)?.clone(),
            copies: Vec::new(),
        })
    }
}

/// What a paste placed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pasted {
    pub track: TrackId,
    pub pattern: PatternId,
    /// The new clip's index.
    pub clip: usize,
    /// Where the clip ends: where the next paste goes.
    pub end: Tick,
}

/// Places a clip of the copied pattern, as it was copied, on `track` at `start`. On the
/// pattern's own track the clip plays that pattern while it is unchanged; on another track it
/// plays a copy (note lanes come along, plugin automation stays behind), made by the first
/// paste there and placed again by later ones while that copy is unchanged. Otherwise (the
/// pattern was edited, removed, or an undo let another pattern take its id) a new pattern is
/// made from what was copied, and later pastes on that track place it. `None` when the track
/// is gone.
pub fn paste(
    song: &mut Song,
    clipboard: &mut Clipboard,
    track: TrackId,
    start: Tick,
) -> Option<Pasted> {
    let unchanged =
        |song: &Song, p: &Pattern| song.track(track).and_then(|t| t.pattern(p.id)) == Some(p);
    let earlier = clipboard
        .copies
        .iter()
        .find(|(t, copy)| *t == track && unchanged(song, copy));
    let pattern = if track == clipboard.track && unchanged(song, &clipboard.pattern) {
        clipboard.pattern.id
    } else if let Some((_, copy)) = earlier {
        copy.id
    } else {
        let own_track = track == clipboard.track;
        let id = add_copy(song, track, clipboard.pattern.clone(), own_track)?;
        let made = song.track(track)?.pattern(id)?.clone();
        clipboard.copies.retain(|(t, _)| *t != track);
        clipboard.copies.push((track, made));
        id
    };
    let length = song.track(track)?.pattern(pattern)?.length;
    let start = start.min(MAX_TICK / 2);
    let clip = place_clip(song, track, pattern, start);
    Some(Pasted {
        track,
        pattern,
        clip,
        end: start + length,
    })
}

/// Where a paste with no cursor goes: right after `clip`, on its track.
pub fn after_clip(song: &Song, clip: usize) -> Option<(TrackId, Tick)> {
    let clip = song.arrangement.get(clip)?;
    Some((clip.track, clip.start + song.clip_length(clip)?))
}

/// Whether `clip` only automates: its pattern has automation lanes and no notes. Such clips
/// (an imported track's "Automation" pattern spanning the song) are drawn as a strip along the
/// bottom of the lane, under the note clips.
pub fn is_automation_only(song: &Song, clip: &Clip) -> bool {
    song.clip_pattern(clip)
        .is_some_and(|p| p.notes.is_empty() && !p.automation.is_empty())
}

/// The clip on `track` playing at `tick`; the last placed wins where clips overlap. Clips
/// that only automate are found only `on_strip` (the pointer is on the lane's automation
/// strip), and there before the others.
pub fn clip_at(song: &Song, track: TrackId, tick: f64, on_strip: bool) -> Option<usize> {
    clips_at(song, track, tick, on_strip).first().copied()
}

/// Every clip [`clip_at`] could find at `tick`, its pick first and then the ones beneath it,
/// latest placed first: the automation-only clips `on_strip` when there are any there,
/// otherwise the note clips.
pub fn clips_at(song: &Song, track: TrackId, tick: f64, on_strip: bool) -> Vec<usize> {
    let covers = |clip: &Clip| {
        clip.track == track
            && tick >= clip.start as f64
            && song
                .clip_length(clip)
                .is_some_and(|length| tick < (clip.start + length) as f64)
    };
    let stack = |automation: bool| -> Vec<usize> {
        let found = song.arrangement.iter().enumerate().rev();
        found
            .filter(|(_, clip)| covers(clip) && is_automation_only(song, clip) == automation)
            .map(|(index, _)| index)
            .collect()
    };
    match on_strip.then(|| stack(true)) {
        Some(strip) if !strip.is_empty() => strip,
        _ => stack(false),
    }
}

/// The clip a press at `tick` takes: `selected` while it is under the pointer (the lanes draw
/// it on top), otherwise [`clip_at`]'s.
pub fn pressed_clip(
    song: &Song,
    track: TrackId,
    tick: f64,
    on_strip: bool,
    selected: Option<usize>,
) -> Option<usize> {
    let stack = clips_at(song, track, tick, on_strip);
    selected
        .filter(|index| stack.contains(index))
        .or_else(|| stack.first().copied())
}

/// The clip after `current` among those under the pointer ([`clips_at`]'s order, wrapping
/// round): what another click on overlapping clips selects. `None` when `current` is not
/// there or nothing else is.
pub fn next_clip_at(
    song: &Song,
    track: TrackId,
    tick: f64,
    on_strip: bool,
    current: usize,
) -> Option<usize> {
    let stack = clips_at(song, track, tick, on_strip);
    let at = stack.iter().position(|&index| index == current)?;
    (stack.len() > 1).then(|| stack[(at + 1) % stack.len()])
}

/// Places a copy of clip `index`, its repeats included, right after it; returns its index.
pub fn duplicate_clip(song: &mut Song, index: usize) -> Option<usize> {
    let (track, end) = after_clip(song, index)?;
    let Clip {
        pattern, repeats, ..
    } = *song.arrangement.get(index)?;
    let copy = place_clip(song, track, pattern, end.min(MAX_TICK / 2));
    set_repeats(song, copy, repeats);
    Some(copy)
}

pub fn move_clip(song: &mut Song, index: usize, start: Tick) -> bool {
    let start = start.min(MAX_TICK / 2);
    song.arrangement
        .get_mut(index)
        .is_some_and(|clip| assign(&mut clip.start, start))
}

/// Sets a clip's repeat count, kept within what a song file allows.
pub fn set_repeats(song: &mut Song, index: usize, repeats: u32) -> bool {
    let repeats = repeats.clamp(*REPEATS.start(), *REPEATS.end());
    song.arrangement
        .get_mut(index)
        .is_some_and(|clip| assign(&mut clip.repeats, repeats))
}

/// How many other clips play the same pattern as clip `index`.
pub fn clips_sharing(song: &Song, index: usize) -> usize {
    let Some(clip) = song.arrangement.get(index) else {
        return 0;
    };
    song.arrangement
        .iter()
        .enumerate()
        .filter(|(i, c)| *i != index && c.track == clip.track && c.pattern == clip.pattern)
        .count()
}

/// Gives clip `index`, if it shares its pattern with other clips, a copy of the pattern of
/// its own (notes and automation), so editing it leaves the others as they are. Returns the
/// copy.
pub fn make_unique(song: &mut Song, index: usize) -> Option<PatternId> {
    if clips_sharing(song, index) == 0 {
        return None;
    }
    let Clip { track, pattern, .. } = *song.arrangement.get(index)?;
    let copy = duplicate_pattern(song, track, pattern)?;
    song.arrangement[index].pattern = copy;
    Some(copy)
}

pub fn remove_clip(song: &mut Song, index: usize) -> bool {
    remove_at(&mut song.arrangement, index)
}

/// One of the loop region's two markers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoopEdge {
    Start,
    End,
}

/// The loop region, or where its markers stand while the song has none: from the start to the
/// end of the song's last bar, at least one bar.
pub fn loop_or_default(song: &Song) -> LoopRegion {
    song.loop_region.unwrap_or_else(|| {
        let bar = song.timing().ticks_per_bar().max(1);
        LoopRegion {
            start: 0,
            end: song.length().div_ceil(bar).max(1) * bar,
        }
    })
}

/// Moves one marker of the loop region (the [default](loop_or_default) one if the song has
/// none) to `target`. It stops a grid step of `step` ticks short of the other marker.
pub fn move_loop_edge(song: &mut Song, edge: LoopEdge, target: Tick, step: Tick) -> bool {
    let step = step.max(1);
    let LoopRegion { start, end } = loop_or_default(song);
    let region = match edge {
        LoopEdge::Start => LoopRegion {
            start: target.min((end - 1) / step * step),
            end,
        },
        LoopEdge::End => LoopRegion {
            start,
            end: target.min(MAX_TICK / 2).max((start / step + 1) * step),
        },
    };
    assign(&mut song.loop_region, Some(region))
}

/// Moves the loop region (the [default](loop_or_default) one if the song has none) to begin
/// at `start`, keeping its length.
pub fn move_loop(song: &mut Song, start: Tick) -> bool {
    let LoopRegion { start: from, end } = loop_or_default(song);
    let length = end - from;
    let start = start.min((MAX_TICK / 2).saturating_sub(length));
    assign(
        &mut song.loop_region,
        Some(LoopRegion {
            start,
            end: start + length,
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::patterns::add_pattern;
    use song::{Source, Track};

    fn song() -> (Song, TrackId, PatternId) {
        let mut song = Song::new("t");
        song.tracks.push(Track::new(TrackId(1), "a", Source::None));
        let p = add_pattern(&mut song, TrackId(1), 384).unwrap();
        (song, TrackId(1), p)
    }

    #[test]
    fn clip_edits_keep_the_arrangement_valid() {
        // Repeats stay within the file's limits; moves and removals say whether they did.
        let (mut song, track, pattern) = song();
        let a = place_clip(&mut song, track, pattern, 0);
        let b = place_clip(&mut song, track, pattern, 768);
        assert!(set_repeats(&mut song, a, 3));
        assert_eq!(
            clip_at(&song, track, 1000.0, false),
            Some(b),
            "newest on top"
        );
        assert!(move_clip(&mut song, b, 1152));
        assert!(!move_clip(&mut song, b, 1152));
        assert_eq!(song.length(), 1536);
        assert!(set_repeats(&mut song, a, 0));
        assert_eq!(song.arrangement[a].repeats, 1);
        assert!(set_repeats(&mut song, a, u32::MAX));
        assert_eq!(
            song.arrangement[a].repeats, 10_000,
            "within the file limits"
        );
        song.validate().unwrap();
        assert!(remove_clip(&mut song, a));
        assert!(!remove_clip(&mut song, 5));

        // A paste onto another track copies the pattern there. An undo takes the copy away
        // and a new pattern there takes its id: the next paste does not place that pattern,
        // it makes the copy again.
        let (mut song, one, first) = self::song();
        let other = TrackId(2);
        song.tracks.push(Track::new(other, "b", Source::None));
        song.track_mut(one).unwrap().patterns[0]
            .notes
            .push(song::Note {
                start: 0,
                length: 96,
                key: 60,
                velocity: 1.0,
            });
        let mut clipboard = Clipboard::new(&song, one, first).unwrap();
        let copied = paste(&mut song, &mut clipboard, other, 0).unwrap();
        song.track_mut(other).unwrap().patterns.clear();
        song.arrangement.retain(|c| c.track != other);
        let unrelated = add_pattern(&mut song, other, 96).unwrap();
        assert_eq!(unrelated, copied.pattern, "the id came back");
        let again = paste(&mut song, &mut clipboard, other, 0).unwrap();
        assert_ne!(again.pattern, unrelated);
        let made = song.track(other).unwrap().pattern(again.pattern).unwrap();
        assert_eq!((made.length, made.notes.len()), (384, 1));

        // The same when the source pattern goes and another takes its id.
        song.track_mut(one).unwrap().patterns.clear();
        song.arrangement.retain(|c| c.track != one);
        let reused = add_pattern(&mut song, one, 96).unwrap();
        assert_eq!(reused, first);
        let remade = paste(&mut song, &mut clipboard, one, 0).unwrap();
        assert_ne!(remade.pattern, reused);
        let pasted = song.track(one).unwrap().pattern(remade.pattern).unwrap();
        assert_eq!((pasted.length, pasted.notes.len()), (384, 1));
        let next = paste(&mut song, &mut clipboard, one, 384).unwrap();
        assert_eq!(
            next.pattern, remade.pattern,
            "the remade one is placed again"
        );
        song.validate().unwrap();
    }
}

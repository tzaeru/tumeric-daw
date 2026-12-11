//! Pure event generation: which notes and automation values fall in a tick or sample range.
//!
//! The engine calls [`events_within`] once per audio block; tests and tools can call the
//! same functions without any audio. Ranges are half-open, so consecutive ranges see every
//! event exactly once. Callbacks receive events unordered; sort by [`Event::sort_key`] when
//! order matters (the [`collect_ticks`] and [`collect_samples`] helpers do).
//!
//! Tick ranges give the notes as drawn. Sample ranges give them as they play: a pattern's
//! [note lanes](crate::NoteLane) scale their velocities and move them in time.

use crate::limits::NOTE_TIMING_MS;
use crate::{
    Curve, LoopRegion, Note, NoteLane, NoteTarget, ParamTarget, Pattern, Song, Tick, Timing,
};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EventKind {
    NoteOn {
        key: u8,
        velocity: f32,
    },
    NoteOff {
        key: u8,
    },
    /// A parameter value: an automation point, the held value at the start of each pattern
    /// repetition, or (sample ranges only) an intermediate step of a linear ramp.
    Param {
        target: ParamTarget,
        value: f64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Event<T> {
    /// A song tick for tick ranges, an absolute sample index for sample ranges.
    pub time: T,
    /// Index into `song.tracks`.
    pub track: usize,
    pub kind: EventKind,
    /// For note events, the song tick the note is drawn on, the same for its on and its off:
    /// which note an off ends when notes on one key overlap. 0 for parameter events.
    pub note: Tick,
}

impl<T: Copy + Ord> Event<T> {
    /// Orders by time; at equal times note-offs come first, then parameter changes, then
    /// note-ons, so a retriggered key restarts cleanly and starts with the new parameters.
    pub fn sort_key(&self) -> (T, u8) {
        let rank = match self.kind {
            EventKind::NoteOff { .. } => 0,
            EventKind::Param { .. } => 1,
            EventKind::NoteOn { .. } => 2,
        };
        (self.time, rank)
    }
}

/// Where playback started or last jumped, and the loop it wraps at. Notes that a timing lane
/// moves stay within them: see [`events_within`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bounds {
    /// The sample playback started from or last jumped to. Notes drawn before it do not play,
    /// and notes drawn after it start there at the earliest.
    pub from: u64,
    /// The loop region while playback wraps at its end. Notes drawn at or after its end do not
    /// play, and notes drawn inside it start at its start at the earliest.
    pub looping: Option<LoopRegion>,
}

/// Note on/off events and automation points whose tick lies in `range`, notes as drawn.
///
/// Linear automation segments yield only their end points here; use
/// [`Lane::value_at`](crate::Lane::value_at) to interpolate, or [`events_within`], which also
/// yields ramp steps.
fn events_in_ticks(song: &Song, range: Range<Tick>, mut emit: impl FnMut(Event<Tick>)) {
    for_each_repetition(song, range.clone(), |track, pattern, base| {
        for note in playable(pattern) {
            let (on, off) = drawn_ticks(note, pattern, base);
            if range.contains(&on) {
                let kind = EventKind::NoteOn {
                    key: note.key,
                    velocity: note.velocity,
                };
                emit(Event {
                    time: on,
                    track,
                    kind,
                    note: on,
                });
            }
            if range.contains(&off) {
                let kind = EventKind::NoteOff { key: note.key };
                emit(Event {
                    time: off,
                    track,
                    kind,
                    note: on,
                });
            }
        }
    });
    params_in_ticks(song, range, emit);
}

/// Automation points and the held value at each repetition's start, in `range`.
fn params_in_ticks(song: &Song, range: Range<Tick>, mut emit: impl FnMut(Event<Tick>)) {
    for_each_repetition(song, range.clone(), |track, pattern, base| {
        let mut send = |time: Tick, target, value| {
            if range.contains(&time) {
                let kind = EventKind::Param { target, value };
                emit(Event {
                    time,
                    track,
                    kind,
                    note: 0,
                });
            }
        };
        for lane in &pattern.automation {
            let Some(first) = lane.points.first() else {
                continue;
            };
            if first.tick > 0 {
                send(base, lane.target, first.value);
            }
            for point in lane.points.iter().filter(|p| p.tick < pattern.length) {
                send(base.saturating_add(point.tick), lane.target, point.value);
            }
        }
    });
}

/// The events in sample `range` while playing within `bounds`, placed by `timing` (the song's
/// [`Song::timing`], which the caller keeps so this never allocates). Linear automation
/// segments also yield intermediate values on every sample that is a multiple of
/// `ramp_interval`, so plugins without smoothing still see a gradual change. While looping, no
/// event of a tick at or after the loop end plays.
///
/// Notes play as their pattern's note lanes say, read at the note's drawn start: a velocity
/// lane scales the velocity (clamped to 0..=1), a timing lane moves the note's start and end
/// together by its milliseconds. A note moved earlier than `bounds` allow starts at the bound
/// and keeps its length; a note that would end where it starts (shorter than a sample) is
/// left out.
pub fn events_within(
    song: &Song,
    timing: &Timing,
    sample_rate: f64,
    range: Range<u64>,
    ramp_interval: u32,
    bounds: &Bounds,
    mut emit: impl FnMut(Event<u64>),
) {
    if range.is_empty() {
        return;
    }
    let shortest_tick = timing.min_samples_per_tick(sample_rate);
    if !(shortest_tick > 0.0 && shortest_tick.is_finite()) {
        return;
    }
    let window = TickWindow {
        timing,
        sample_rate,
        // Ticks whose rounded sample falls in the range lie up to half a sample outside it;
        // below one sample per tick that is many ticks. Events found are filtered by sample.
        slack: ((0.5 / shortest_tick).ceil() as Tick).saturating_add(1),
    };
    let ticks = window.around(range.clone());
    let looping = bounds.looping.filter(|r| r.end > r.start);
    // While looping, nothing at or after the loop end plays before the wrap, wherever the
    // loop's rounded length puts its last sample.
    let before_loop_end = |tick: f64| looping.is_none_or(|r| tick < r.end as f64);

    params_in_ticks(song, ticks.clone(), |event| {
        let time = timing.tick_to_sample(event.time, sample_rate);
        if range.contains(&time) && before_loop_end(event.time as f64) {
            emit(Event { time, ..event });
        }
    });

    // A note moved by a timing lane can start or end this far from where it is drawn, so
    // patterns with one are searched over a wider window.
    let reach = (NOTE_TIMING_MS.end() / 1000.0 * sample_rate).ceil() as u64 + 2;
    let moved_ticks =
        window.around(range.start.saturating_sub(2 * reach)..range.end.saturating_add(2 * reach));
    let placer = Placer {
        timing,
        sample_rate,
        bounds,
        loop_start: looping.map(|r| timing.tick_to_sample(r.start, sample_rate)),
    };
    for (note_ticks, timed) in [(&ticks, false), (&moved_ticks, true)] {
        for_each_repetition(song, note_ticks.clone(), |track, pattern, base| {
            let lanes = NoteLanes::of(pattern);
            if lanes.timing.is_some() != timed {
                return;
            }
            for note in playable(pattern) {
                let (on_tick, off_tick) = drawn_ticks(note, pattern, base);
                if !note_ticks.contains(&on_tick) && !note_ticks.contains(&off_tick) {
                    continue;
                }
                let Some(placed) = placer.place(note, on_tick, off_tick, &lanes) else {
                    continue;
                };
                if range.contains(&placed.on) {
                    let kind = EventKind::NoteOn {
                        key: note.key,
                        velocity: placed.velocity,
                    };
                    emit(Event {
                        time: placed.on,
                        track,
                        kind,
                        note: on_tick,
                    });
                }
                if range.contains(&placed.off) {
                    let kind = EventKind::NoteOff { key: note.key };
                    emit(Event {
                        time: placed.off,
                        track,
                        kind,
                        note: on_tick,
                    });
                }
            }
        });
    }

    let interval = ramp_interval.max(1) as u64;
    let to_ticks = |sample: u64| timing.samples_to_ticks(sample as f64, sample_rate);
    for_each_repetition(song, ticks, |track, pattern, base| {
        for lane in &pattern.automation {
            for (point, next) in lane.points.iter().zip(lane.points.iter().skip(1)) {
                if point.curve != Curve::Linear || point.tick >= pattern.length {
                    continue;
                }
                let start = timing.tick_to_sample(base.saturating_add(point.tick), sample_rate);
                let end = timing.tick_to_sample(
                    base.saturating_add(next.tick.min(pattern.length)),
                    sample_rate,
                );
                let Some(from) = start
                    .saturating_add(1)
                    .max(range.start)
                    .checked_next_multiple_of(interval)
                else {
                    continue;
                };
                for sample in (from..end.min(range.end)).step_by(interval as usize) {
                    let song_tick = to_ticks(sample);
                    if !before_loop_end(song_tick) {
                        break;
                    }
                    if let Some(value) = lane.value_at(song_tick - base as f64) {
                        let kind = EventKind::Param {
                            target: lane.target,
                            value,
                        };
                        emit(Event {
                            time: sample,
                            track,
                            kind,
                            note: 0,
                        });
                    }
                }
            }
        }
    });
}

/// The ticks that may hold events in a sample range.
struct TickWindow<'a> {
    timing: &'a Timing,
    sample_rate: f64,
    slack: Tick,
}

impl TickWindow<'_> {
    fn around(&self, samples: Range<u64>) -> Range<Tick> {
        let to_ticks = |sample: u64| {
            self.timing
                .samples_to_ticks(sample as f64, self.sample_rate)
        };
        let first = (to_ticks(samples.start).floor() as Tick).saturating_sub(self.slack);
        let end = (to_ticks(samples.end).ceil() as Tick).saturating_add(self.slack);
        first..end
    }
}

/// A pattern's note lanes.
struct NoteLanes<'a> {
    velocity: Option<&'a NoteLane>,
    timing: Option<&'a NoteLane>,
}

impl<'a> NoteLanes<'a> {
    fn of(pattern: &'a Pattern) -> Self {
        Self {
            velocity: pattern.note_lane(NoteTarget::Velocity),
            timing: pattern.note_lane(NoteTarget::Timing),
        }
    }
}

/// Where a note plays, in samples, and how loud.
struct Placed {
    on: u64,
    off: u64,
    velocity: f32,
}

/// Places notes as they play within `bounds`.
struct Placer<'a> {
    timing: &'a Timing,
    sample_rate: f64,
    bounds: &'a Bounds,
    /// The sample the loop starts on, while looping.
    loop_start: Option<u64>,
}

impl Placer<'_> {
    /// `note` of a repetition, drawn from `on_tick` to `off_tick`, as it plays; `None` when it
    /// does not play.
    fn place(
        &self,
        note: &Note,
        on_tick: Tick,
        off_tick: Tick,
        lanes: &NoteLanes,
    ) -> Option<Placed> {
        let (timing, rate) = (self.timing, self.sample_rate);
        let drawn = timing.tick_to_sample(on_tick, rate);
        if drawn < self.bounds.from {
            return None;
        }
        let mut earliest = self.bounds.from;
        if let (Some(region), Some(loop_start)) = (self.bounds.looping, self.loop_start) {
            if on_tick >= region.end {
                return None;
            }
            if on_tick >= region.start {
                earliest = earliest.max(loop_start);
            }
        }
        let offset = lanes
            .timing
            .and_then(|lane| lane.value_at(note.start as f64))
            .map_or(0.0, |ms| {
                ms.clamp(*NOTE_TIMING_MS.start(), *NOTE_TIMING_MS.end()) / 1000.0 * rate
            });
        let (on, off) = if offset == 0.0 {
            (drawn as f64, timing.tick_to_sample(off_tick, rate) as f64)
        } else {
            let at = |tick: Tick| (timing.ticks_to_samples(tick as f64, rate) + offset).round();
            (at(on_tick), at(off_tick))
        };
        // Moved to the earliest sample allowed, keeping its length.
        let shift = (earliest as f64 - on).max(0.0);
        let (on, off) = (on + shift, off + shift);
        if !(on.is_finite() && off > on) {
            return None;
        }
        let (on, off) = (on as u64, off as u64);
        let velocity = match lanes.velocity.and_then(|l| l.value_at(note.start as f64)) {
            Some(scale) => (note.velocity as f64 * scale.clamp(0.0, 2.0)).clamp(0.0, 1.0) as f32,
            None => note.velocity,
        };
        Some(Placed { on, off, velocity })
    }
}

/// The notes of `pattern` that sound: not empty, and starting before its end.
fn playable(pattern: &Pattern) -> impl Iterator<Item = &Note> {
    pattern
        .notes
        .iter()
        .filter(move |n| n.length > 0 && n.start < pattern.length)
}

/// Where `note` of the repetition at `base` starts and ends, cut at the pattern's end.
fn drawn_ticks(note: &Note, pattern: &Pattern, base: Tick) -> (Tick, Tick) {
    let on = base.saturating_add(note.start);
    let off = base.saturating_add(note.start.saturating_add(note.length).min(pattern.length));
    (on, off)
}

/// The longest a timing lane in `song` delays a note, in seconds: how much later than drawn
/// the music may end.
pub fn latest_note_delay(song: &Song) -> f64 {
    song.tracks
        .iter()
        .flat_map(|t| &t.patterns)
        .filter_map(|p| p.note_lane(NoteTarget::Timing))
        .flat_map(|lane| &lane.points)
        .map(|p| p.value.clamp(0.0, *NOTE_TIMING_MS.end()) / 1000.0)
        .fold(0.0, f64::max)
}

/// The value of every automation lane playing at `tick`, for chasing automation when
/// playback starts or jumps. Lanes outside any clip are not reported.
pub fn automation_at(song: &Song, tick: Tick, mut emit: impl FnMut(usize, ParamTarget, f64)) {
    for_each_repetition(
        song,
        tick..tick.saturating_add(1),
        |track, pattern, base| {
            if tick < base || tick >= base.saturating_add(pattern.length) {
                return;
            }
            for lane in &pattern.automation {
                if let Some(value) = lane.value_at((tick - base) as f64) {
                    emit(track, lane.target, value);
                }
            }
        },
    );
}

/// All events in a tick range, sorted. Allocates; meant for tests and tools.
pub fn collect_ticks(song: &Song, range: Range<Tick>) -> Vec<Event<Tick>> {
    let mut events = Vec::new();
    events_in_ticks(song, range, |e| events.push(e));
    events.sort_by_key(|e| e.sort_key());
    events
}

/// All events in a sample range, playing from the song's start, sorted. Allocates; meant for
/// tests and tools.
pub fn collect_samples(
    song: &Song,
    sample_rate: f64,
    range: Range<u64>,
    ramp_interval: u32,
) -> Vec<Event<u64>> {
    collect_within(song, sample_rate, range, ramp_interval, &Bounds::default())
}

/// [`collect_samples`] while playing within `bounds`.
fn collect_within(
    song: &Song,
    sample_rate: f64,
    range: Range<u64>,
    ramp_interval: u32,
    bounds: &Bounds,
) -> Vec<Event<u64>> {
    let mut events = Vec::new();
    let timing = song.timing();
    events_within(
        song,
        &timing,
        sample_rate,
        range,
        ramp_interval,
        bounds,
        |e| events.push(e),
    );
    events.sort_by_key(|e| e.sort_key());
    events
}

/// Calls `visit(track_index, pattern, base_tick)` for every clip repetition that could hold
/// an event in `range`, including a note-off on its final tick.
fn for_each_repetition(
    song: &Song,
    range: Range<Tick>,
    mut visit: impl FnMut(usize, &Pattern, Tick),
) {
    for clip in &song.arrangement {
        if range.end <= clip.start {
            continue;
        }
        let Some(track_index) = song.track_index(clip.track) else {
            continue;
        };
        let Some(pattern) = song.tracks[track_index].pattern(clip.pattern) else {
            continue;
        };
        let length = pattern.length;
        if length == 0 {
            continue;
        }
        let first = ((range.start.saturating_sub(clip.start)) / length).saturating_sub(1);
        let last = (range.end - clip.start)
            .div_ceil(length)
            .min(clip.repeats as Tick);
        for repetition in first..last {
            visit(
                track_index,
                pattern,
                clip.start.saturating_add(repetition.saturating_mul(length)),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::*;

    const SLOT: SlotId = SlotId(7);
    const TARGET: ParamTarget = ParamTarget {
        slot: SLOT,
        param_id: 3,
    };

    /// One track; a one-bar pattern with a note on every beat, played twice from bar 1.
    fn song() -> Song {
        let mut song = Song::new("test");
        let mut track = Track::new(
            TrackId(1),
            "t",
            Source::Instrument(PluginSlot::new(SLOT, "x")),
        );
        let mut pattern = Pattern::new(PatternId(1), "p", 384);
        for (beat, key) in [60, 62, 64, 65].into_iter().enumerate() {
            pattern.notes.push(Note {
                start: beat as Tick * 96,
                length: 48,
                key,
                velocity: 1.0,
            });
        }
        track.patterns.push(pattern);
        song.tracks.push(track);
        song.arrangement.push(Clip {
            track: TrackId(1),
            pattern: PatternId(1),
            start: 384,
            repeats: 2,
        });
        song
    }

    #[test]
    fn events_land_once_whatever_the_blocks_and_the_tempo() {
        let mut song = song();
        // Half speed from the third note of the first repetition, double speed from the
        // second repetition on.
        song.tempo_changes = [(576, 60.0), (768, 240.0)]
            .map(|(tick, bpm)| TempoChange { tick, bpm })
            .to_vec();
        let rate = 48_000.0;
        let end = 6 * 48_000;
        let whole = collect_samples(&song, rate, 0..end, 64);
        let onsets: Vec<u64> = whole
            .iter()
            .filter(|e| matches!(e.kind, EventKind::NoteOn { .. }))
            .map(|e| e.time)
            .collect();
        // 250 samples a tick up to tick 576, 500 up to 768, then 125.
        let at_768 = 576 * 250 + 192 * 500;
        let expected: Vec<u64> = [384 * 250, 480 * 250, 576 * 250, 576 * 250 + 96 * 500]
            .into_iter()
            .chain((0..4).map(|beat| at_768 + beat * 96 * 125))
            .collect();
        assert_eq!(onsets, expected);

        for block in [1, 64, 511, 4096] {
            let mut pieces = Vec::new();
            for start in (0..end).step_by(block) {
                let range = start..(start + block as u64).min(end);
                pieces.extend(collect_samples(&song, rate, range, 64));
            }
            pieces.sort_by_key(|e| e.sort_key());
            assert_eq!(whole, pieces, "{block}-sample blocks");
        }

        // At fine tick resolutions one sample covers many ticks (0.024 samples per tick here);
        // a note-off still lands in exactly one block.
        let mut song = Song::new("t");
        song.ticks_per_beat = 1_000_000;
        let mut track = Track::new(TrackId(1), "t", Source::None);
        let mut pattern = Pattern::new(PatternId(1), "p", 10_000_000);
        pattern.notes.push(Note {
            start: 0,
            length: 21_317,
            key: 60,
            velocity: 1.0,
        });
        track.patterns.push(pattern);
        song.tracks.push(track);
        song.arrangement.push(Clip {
            track: TrackId(1),
            pattern: PatternId(1),
            start: 0,
            repeats: 1,
        });
        let whole = collect_samples(&song, 48_000.0, 0..2048, 64);
        let blocks: Vec<_> = (0..4)
            .flat_map(|b| collect_samples(&song, 48_000.0, b * 512..(b + 1) * 512, 64))
            .collect();
        assert_eq!(whole, blocks);
        assert!(
            blocks
                .iter()
                .any(|e| matches!(e.kind, EventKind::NoteOff { .. })),
            "the note ends"
        );
    }

    #[test]
    fn notes_and_automation_stay_inside_their_clips() {
        // A note longer than its pattern is cut at the pattern's end, before the next
        // repetition could start it again.
        let mut song = song();
        song.tracks[0].patterns[0].notes = vec![Note {
            start: 300,
            length: 500,
            key: 70,
            velocity: 1.0,
        }];
        let events = collect_ticks(&song, 0..2000);
        let off = events
            .iter()
            .find(|e| matches!(e.kind, EventKind::NoteOff { .. }))
            .unwrap();
        assert_eq!(off.time, 384 + 384);
        assert!(matches!(events[1].kind, EventKind::NoteOff { .. }));

        // Automation holds from each clip's start.
        let mut song = self::song();
        let lane = song.tracks[0].patterns[0].lane_mut(TARGET);
        lane.insert(AutomationPoint {
            tick: 96,
            value: 0.25,
            curve: Curve::Step,
        });
        lane.insert(AutomationPoint {
            tick: 192,
            value: 0.75,
            curve: Curve::Step,
        });
        let params: Vec<(Tick, f64)> = collect_ticks(&song, 0..2000)
            .iter()
            .filter_map(|e| match e.kind {
                EventKind::Param { value, .. } => Some((e.time, value)),
                _ => None,
            })
            .collect();
        assert_eq!(
            params,
            [
                (384, 0.25),
                (480, 0.25),
                (576, 0.75),
                (768, 0.25),
                (864, 0.25),
                (960, 0.75)
            ]
        );

        // Chasing, for a seek: the value at a tick, inside clips only.
        let mut song = self::song();
        let lane = song.tracks[0].patterns[0].lane_mut(TARGET);
        lane.insert(AutomationPoint {
            tick: 0,
            value: 0.0,
            curve: Curve::Linear,
        });
        lane.insert(AutomationPoint {
            tick: 384,
            value: 1.0,
            curve: Curve::Step,
        });
        let at = |tick| {
            let mut found = Vec::new();
            automation_at(&song, tick, |track, target, value| {
                found.push((track, target, value))
            });
            found
        };
        assert!(at(100).is_empty());
        assert_eq!(at(384 + 192), [(0, TARGET, 0.5)]);
        assert_eq!(at(768 + 96), [(0, TARGET, 0.25)]);
        assert!(at(1152).is_empty());
    }
}

//! Notes in a pattern. Notes are addressed by index; operations keep the order of the notes
//! they do not remove, so a selection of indices survives moves and resizes.

use super::patterns::MAX_LENGTH;
use super::{assign, keep_only};
use song::{Note, Pattern, Tick};

/// Notes as they were when a drag started, so the drag applies one total offset rather than
/// accumulating per-frame rounding.
pub type Origin = Vec<(usize, Note)>;

pub fn origin(pattern: &Pattern, indices: &[usize]) -> Origin {
    indices
        .iter()
        .filter_map(|&i| Some((i, *pattern.notes.get(i)?)))
        .collect()
}

pub fn add_note(pattern: &mut Pattern, note: Note) -> usize {
    pattern.notes.push(Note {
        key: note.key.min(127),
        length: note.length.max(1),
        velocity: note.velocity.clamp(0.0, 1.0),
        ..note
    });
    pattern.notes.len() - 1
}

pub fn remove_notes(pattern: &mut Pattern, indices: &[usize]) -> bool {
    let mut index = 0;
    keep_only(&mut pattern.notes, |_| {
        let keep = !indices.contains(&index);
        index += 1;
        keep
    })
}

/// The note on `key` sounding at `tick`; the last drawn wins where notes overlap.
pub fn note_at(pattern: &Pattern, tick: f64, key: u8) -> Option<usize> {
    pattern
        .notes
        .iter()
        .rposition(|n| n.key == key && tick >= n.start as f64 && tick < (n.start + n.length) as f64)
}

/// Notes overlapping the tick span on keys `low..=high`, for rubber-band selection.
pub fn notes_in(pattern: &Pattern, from: f64, to: f64, low: u8, high: u8) -> Vec<usize> {
    let (from, to) = (from.min(to), from.max(to));
    pattern
        .notes
        .iter()
        .enumerate()
        .filter(|(_, n)| {
            (low..=high).contains(&n.key)
                && (n.start as f64) < to
                && ((n.start + n.length) as f64) > from
        })
        .map(|(i, _)| i)
        .collect()
}

/// Moves the `origin` notes together by `ticks` and `keys`, limited so that none starts
/// before 0 or leaves the key range. Returns whether anything changed.
pub fn move_notes(pattern: &mut Pattern, origin: &Origin, ticks: i64, keys: i32) -> bool {
    let Some(earliest) = origin.iter().map(|(_, n)| n.start).min() else {
        return false;
    };
    let ticks = ticks.max(-(earliest as i64));
    let low = origin.iter().map(|(_, n)| n.key as i32).min().unwrap_or(0);
    let high = origin
        .iter()
        .map(|(_, n)| n.key as i32)
        .max()
        .unwrap_or(127);
    let keys = keys.clamp(-low, 127 - high);
    let mut changed = false;
    for &(index, note) in origin {
        if let Some(target) = pattern.notes.get_mut(index) {
            let moved = Note {
                start: (note.start as i64 + ticks) as Tick,
                key: (note.key as i32 + keys) as u8,
                ..*target
            };
            changed |= assign(target, moved);
        }
    }
    changed
}

/// Lengthens or shortens the `origin` notes by `ticks`, keeping each at least `min_length`, or
/// its own length if that is shorter (a note recorded off the grid).
pub fn resize_notes(pattern: &mut Pattern, origin: &Origin, ticks: i64, min_length: Tick) -> bool {
    let mut changed = false;
    for &(index, note) in origin {
        if let Some(target) = pattern.notes.get_mut(index) {
            let least = min_length.min(note.length).max(1);
            let length = (note.length as i64 + ticks).max(least as i64) as Tick;
            changed |= assign(&mut target.length, length);
        }
    }
    changed
}

/// Moves the starts of the notes at `indices` to the nearest line of a `step` grid (see
/// [`grid::quantize`](crate::grid::quantize)); lengths stay. Whether any moved.
pub fn quantize_starts(pattern: &mut Pattern, indices: &[usize], step: Tick) -> bool {
    let length = pattern.length;
    let mut moved = false;
    for &index in indices {
        if let Some(note) = pattern.notes.get_mut(index) {
            let start = crate::grid::quantize(note.start as f64, step, length);
            moved |= start != note.start;
            note.start = start;
        }
    }
    moved
}

pub fn set_velocity(pattern: &mut Pattern, indices: &[usize], velocity: f32) -> bool {
    let velocity = velocity.clamp(0.0, 1.0);
    let mut changed = false;
    for &index in indices {
        if let Some(note) = pattern.notes.get_mut(index) {
            changed |= assign(&mut note.velocity, velocity);
        }
    }
    changed
}

/// Copies the notes `shift` ticks later and returns the copies' indices.
pub fn duplicate_notes(pattern: &mut Pattern, indices: &[usize], shift: Tick) -> Vec<usize> {
    let copies: Vec<Note> = indices
        .iter()
        .filter_map(|&i| pattern.notes.get(i))
        .map(|n| Note {
            start: n.start + shift,
            ..*n
        })
        .collect();
    let first = pattern.notes.len();
    pattern.notes.extend(copies);
    (first..pattern.notes.len()).collect()
}

/// The first of `notes`: the earliest, and of notes starting together the lowest. A paste at
/// a spot puts this note there.
pub fn first_note(notes: &[Note]) -> Option<Note> {
    notes.iter().min_by_key(|n| (n.start, n.key)).copied()
}

/// How far to move notes whose first starts at `first` so they start once the pattern's last
/// note has ended: in whole grid steps of `step` ticks, so they keep their place on the grid.
pub fn shift_past_notes(pattern: &Pattern, first: Tick, step: Tick) -> i64 {
    let end = pattern
        .notes
        .iter()
        .map(|n| n.start + n.length)
        .max()
        .unwrap_or(0) as i64;
    let step = step.max(1) as i64;
    // Rounded up to a whole step, either way.
    (end - first as i64 + step - 1).div_euclid(step) * step
}

/// Adds copies of `copied`, `ticks` later and `keys` higher (limited so that all stay in the
/// key range, keeping their shape), and lengthens the pattern to whole bars of `bar` ticks to
/// hold them. Returns the copies' indices: none if they would start before 0 or end past the
/// longest pattern.
pub fn paste_notes(
    pattern: &mut Pattern,
    copied: &[Note],
    ticks: i64,
    keys: i32,
    bar: Tick,
) -> Vec<usize> {
    let keys_of = || copied.iter().map(|n| n.key as i32);
    let (Some(low), Some(high), Some(earliest), Some(end)) = (
        keys_of().min(),
        keys_of().max(),
        copied.iter().map(|n| n.start).min(),
        copied.iter().map(|n| n.start + n.length).max(),
    ) else {
        return Vec::new();
    };
    let end = end as i64 + ticks;
    if earliest as i64 + ticks < 0 || end > MAX_LENGTH as i64 {
        return Vec::new();
    }
    let keys = keys.clamp(-low, 127 - high);
    let first = pattern.notes.len();
    pattern.notes.extend(copied.iter().map(|n| Note {
        start: (n.start as i64 + ticks) as Tick,
        key: (n.key as i32 + keys) as u8,
        ..*n
    }));
    let bar = bar.max(1);
    let needed = (end as Tick).div_ceil(bar) * bar;
    if needed > pattern.length {
        pattern.length = needed.min(MAX_LENGTH);
    }
    (first..pattern.notes.len()).collect()
}

/// The span of the notes, from the earliest start to the latest end.
pub fn span(pattern: &Pattern, indices: &[usize]) -> Option<(Tick, Tick)> {
    let notes = indices.iter().filter_map(|&i| pattern.notes.get(i));
    let start = notes.clone().map(|n| n.start).min()?;
    let end = notes.map(|n| n.start + n.length).max()?;
    Some((start, end))
}

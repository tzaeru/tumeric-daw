//! Tempo changes: steps in the song's tempo map, kept sorted with at most one per tick and
//! none at tick 0 (the song's own `bpm` is the starting tempo).

use super::{assign, remove_at};
use song::limits::{BPM, MAX_TEMPO_CHANGES, MAX_TICK};
use song::{Song, TempoChange, Tick};

/// Adds a change to `bpm` at `tick` (moved to tick 1 if 0), or sets the tempo of the change
/// already there. Returns its index; `None` when the song already holds the most changes a
/// file allows.
pub fn add_tempo_change(song: &mut Song, tick: Tick, bpm: f64) -> Option<usize> {
    let tick = tick.clamp(1, MAX_TICK);
    let bpm = valid_bpm(bpm);
    match song.tempo_changes.binary_search_by_key(&tick, |c| c.tick) {
        Ok(index) => {
            song.tempo_changes[index].bpm = bpm;
            Some(index)
        }
        Err(_) if song.tempo_changes.len() >= MAX_TEMPO_CHANGES => None,
        Err(index) => {
            song.tempo_changes.insert(index, TempoChange { tick, bpm });
            Some(index)
        }
    }
}

/// Whether change `index` could move to `tick`: it exists, the tick is a new one for it and
/// no other change holds it.
pub fn can_move_tempo_change(song: &Song, index: usize, tick: Tick) -> bool {
    let tick = tick.clamp(1, MAX_TICK);
    index < song.tempo_changes.len() && song.tempo_changes.iter().all(|c| c.tick != tick)
}

/// Moves change `index` to `tick` (at least 1), past other changes if need be. Returns its
/// new index, or `None` if it cannot move there (see [`can_move_tempo_change`]).
pub fn move_tempo_change(song: &mut Song, index: usize, tick: Tick) -> Option<usize> {
    if !can_move_tempo_change(song, index, tick) {
        return None;
    }
    let tick = tick.clamp(1, MAX_TICK);
    let change = song.tempo_changes.remove(index);
    let index = song.tempo_changes.partition_point(|c| c.tick < tick);
    song.tempo_changes
        .insert(index, TempoChange { tick, ..change });
    Some(index)
}

pub fn set_tempo_change_bpm(song: &mut Song, index: usize, bpm: f64) -> bool {
    song.tempo_changes
        .get_mut(index)
        .is_some_and(|change| assign(&mut change.bpm, valid_bpm(bpm)))
}

/// The tempo playing just before change `index`: the previous change's, or the start's.
pub fn tempo_before(song: &Song, index: usize) -> Option<f64> {
    match index {
        _ if index >= song.tempo_changes.len() => None,
        0 => Some(song.bpm),
        i => Some(song.tempo_changes[i - 1].bpm),
    }
}

pub fn remove_tempo_change(song: &mut Song, index: usize) -> bool {
    remove_at(&mut song.tempo_changes, index)
}

/// `bpm` within what a song file allows.
fn valid_bpm(bpm: f64) -> f64 {
    if bpm.is_nan() {
        120.0
    } else {
        bpm.clamp(*BPM.start(), *BPM.end())
    }
}

//! Effect chains, a track's or the master bus's: moving and copying effects between them.
//!
//! A moved effect keeps its slot, so the engine moves its running plugin along. Its automation
//! lives in the patterns of the track it was on: moving to another track takes the lanes along
//! (see [`move_effect`]); the master bus plays no automation, so moving there removes them.

use super::patterns::add_copy;
use super::tracks::drop_broken_sidechain;
use song::{Clip, Pattern, PatternId, PluginSlot, SlotId, Song, TrackId};

/// An effect chain: a track's, or the master bus's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Chain {
    Track(TrackId),
    Master,
}

/// What a move did besides moving the effect.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Moved {
    /// Automation lanes of the effect that went to the other track with it or, into the master
    /// bus, were removed.
    pub lanes: usize,
    /// The sidechain track the effect stopped listening to: the track it moved to, or one that
    /// listens back to that track.
    pub dropped_sidechain: Option<TrackId>,
}

pub fn effects(song: &Song, chain: Chain) -> Option<&Vec<PluginSlot>> {
    match chain {
        Chain::Track(id) => song.track(id).map(|t| &t.effects),
        Chain::Master => Some(&song.master.effects),
    }
}

pub fn effects_mut(song: &mut Song, chain: Chain) -> Option<&mut Vec<PluginSlot>> {
    match chain {
        Chain::Track(id) => song.track_mut(id).map(|t| &mut t.effects),
        Chain::Master => Some(&mut song.master.effects),
    }
}

/// The chain holding effect `slot`, and its index there. Instruments are in none.
pub fn chain_of(song: &Song, slot: SlotId) -> Option<(Chain, usize)> {
    let tracks = song.tracks.iter().map(|t| (Chain::Track(t.id), &t.effects));
    tracks
        .chain([(Chain::Master, &song.master.effects)])
        .find_map(|(chain, effects)| Some((chain, effects.iter().position(|s| s.id == slot)?)))
}

/// Where a move takes an effect from, and its index in the target chain once moved.
struct Landing {
    from: Chain,
    at: usize,
    index: usize,
}

/// Where moving `slot` into `chain` before the effect at `index` (as the chain is now; `None`
/// or past the end: the end) puts it. `None` when there is no such effect or chain, or the
/// effect would stay where it is.
fn landing(song: &Song, slot: SlotId, chain: Chain, index: Option<usize>) -> Option<Landing> {
    let (from, at) = chain_of(song, slot)?;
    let length = effects(song, chain)?.len();
    let mut index = index.unwrap_or(length).min(length);
    if from == chain {
        // The effect's own place closes up first.
        if index > at {
            index -= 1;
        }
        if index == at {
            return None;
        }
    }
    Some(Landing { from, at, index })
}

/// Whether [`move_effect`] with these arguments would change anything.
pub fn can_move(song: &Song, slot: SlotId, chain: Chain, index: Option<usize>) -> bool {
    landing(song, slot, chain, index).is_some()
}

/// Moves effect `slot` into `chain` before the effect at `index` as the chain is now (the end
/// for `None` or past it); within its own chain, that reorders it. Its automation lanes follow
/// it to another track, keeping when they play: a pattern of the old track holding nothing else
/// moves there whole, clips and all, and from any other the lanes go to a new pattern there
/// (named after the old one and `effect`), placed wherever the old one is. Into the master bus,
/// which plays no automation, the lanes are removed, and with them the patterns that held
/// nothing else, clips and all. Returns `None` when nothing changed.
pub fn move_effect(
    song: &mut Song,
    slot: SlotId,
    chain: Chain,
    index: Option<usize>,
    effect: &str,
) -> Option<Moved> {
    let Landing { from, at, index } = landing(song, slot, chain, index)?;
    let moved = effects_mut(song, from)?.remove(at);
    effects_mut(song, chain)?.insert(index, moved);
    let lanes = match (from, chain) {
        (Chain::Track(a), Chain::Track(b)) if a != b => carry_automation(song, slot, a, b, effect),
        (Chain::Track(_), Chain::Master) => drop_automation(song, slot),
        _ => 0,
    };
    let dropped_sidechain = drop_broken_sidechain(song, slot);
    Some(Moved {
        lanes,
        dropped_sidechain,
    })
}

/// Inserts `effect` (a copy of another, its state included) into `chain` before the effect at
/// `index` (the end for `None` or past it), as a new slot. Its sidechain goes unless it works
/// there (see [`drop_broken_sidechain`]). Returns the new slot's id.
pub fn insert_copy(
    song: &mut Song,
    effect: PluginSlot,
    chain: Chain,
    index: Option<usize>,
) -> Option<SlotId> {
    let id = song.new_slot_id();
    let effects = effects_mut(song, chain)?;
    let index = index.unwrap_or(effects.len()).min(effects.len());
    effects.insert(index, PluginSlot { id, ..effect });
    drop_broken_sidechain(song, id);
    Some(id)
}

/// The automation lanes for `slot`'s parameters in the song's patterns.
pub fn automation_lanes(song: &Song, slot: SlotId) -> usize {
    song.tracks
        .iter()
        .flat_map(|t| &t.patterns)
        .flat_map(|p| &p.automation)
        .filter(|lane| lane.target.slot == slot)
        .count()
}

/// The patterns that hold nothing but automation of `slot`: what removing it leaves empty.
pub fn patterns_only_automating(song: &Song, slot: SlotId) -> usize {
    song.tracks
        .iter()
        .flat_map(|t| &t.patterns)
        .filter(|p| only_automates(p, slot))
        .count()
}

fn only_automates(pattern: &Pattern, slot: SlotId) -> bool {
    pattern.notes.is_empty()
        && pattern.note_lanes.is_empty()
        && !pattern.automation.is_empty()
        && pattern.automation.iter().all(|l| l.target.slot == slot)
}

/// A pattern of `slot`'s automation that a move takes to another track, and the pattern of the
/// old track it comes from: `whole` when it is that pattern itself, else a new one.
struct Carried {
    from: PatternId,
    pattern: Pattern,
    whole: bool,
}

/// Moves the automation of `slot` from `from`'s patterns to `to`'s; see [`move_effect`].
/// Returns how many lanes moved.
fn carry_automation(
    song: &mut Song,
    slot: SlotId,
    from: TrackId,
    to: TrackId,
    effect: &str,
) -> usize {
    let Some(source) = song.track_mut(from) else {
        return 0;
    };
    let mut carried = Vec::new();
    let mut index = 0;
    while index < source.patterns.len() {
        let pattern = &mut source.patterns[index];
        if only_automates(pattern, slot) {
            let pattern = source.patterns.remove(index);
            carried.push(Carried {
                from: pattern.id,
                pattern,
                whole: true,
            });
            continue;
        }
        let (lanes, rest) = std::mem::take(&mut pattern.automation)
            .into_iter()
            .partition(|lane| lane.target.slot == slot);
        pattern.automation = rest;
        if !lanes.is_empty() {
            let name = format!("{} ({effect})", pattern.name);
            let mut split = Pattern::new(pattern.id, name, pattern.length);
            split.automation = lanes;
            carried.push(Carried {
                from: pattern.id,
                pattern: split,
                whole: false,
            });
        }
        index += 1;
    }

    let mut lanes = 0;
    for Carried {
        from: old,
        pattern,
        whole,
    } in carried
    {
        lanes += pattern.automation.len();
        let Some(new) = add_copy(song, to, pattern, true) else {
            continue;
        };
        let plays_old = |clip: &Clip| clip.track == from && clip.pattern == old;
        if whole {
            for clip in song.arrangement.iter_mut().filter(|c| plays_old(c)) {
                clip.track = to;
                clip.pattern = new;
            }
        } else {
            let clips: Vec<Clip> = song
                .arrangement
                .iter()
                .filter(|c| plays_old(c))
                .map(|c| Clip {
                    track: to,
                    pattern: new,
                    ..*c
                })
                .collect();
            song.arrangement.extend(clips);
        }
    }
    lanes
}

/// Removes the automation of `slot`, and the patterns that held nothing else with their clips.
/// Returns how many lanes went.
fn drop_automation(song: &mut Song, slot: SlotId) -> usize {
    let lanes = automation_lanes(song, slot);
    for track in &mut song.tracks {
        let emptied: Vec<PatternId> = track
            .patterns
            .iter()
            .filter(|p| only_automates(p, slot))
            .map(|p| p.id)
            .collect();
        track.patterns.retain(|p| !emptied.contains(&p.id));
        song.arrangement
            .retain(|c| !(c.track == track.id && emptied.contains(&c.pattern)));
        for pattern in &mut track.patterns {
            pattern.automation.retain(|lane| lane.target.slot != slot);
        }
    }
    lanes
}

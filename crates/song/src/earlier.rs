//! The sources a track had before its present one, kept so that changing instruments back
//! brings the old settings back.

use crate::{AutomationLane, PatternId, PluginSlot, SlotId, Song, Source, Track, TrackId};
use serde::{Deserialize, Serialize};

/// A source a track had earlier, as it was when another took its place. It makes no sound.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EarlierSource {
    pub source: Source,
    /// The automation of its plugin.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub automation: Vec<EarlierLane>,
}

/// An automation lane and the pattern of the track it was in.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EarlierLane {
    pub pattern: PatternId,
    pub lane: AutomationLane,
}

impl Source {
    /// Whether both are the same instrument, or both a test signal: a track keeps one earlier
    /// source of each kind.
    pub fn same_kind(&self, other: &Source) -> bool {
        match (self, other) {
            (Source::Instrument(a), Source::Instrument(b)) => a.plugin_id == b.plugin_id,
            (Source::TestSignal(_), Source::TestSignal(_)) => true,
            _ => false,
        }
    }

    /// The instrument's plugin.
    pub fn slot(&self) -> Option<&PluginSlot> {
        match self {
            Source::Instrument(slot) => Some(slot),
            _ => None,
        }
    }

    pub(crate) fn slot_mut(&mut self) -> Option<&mut PluginSlot> {
        match self {
            Source::Instrument(slot) => Some(slot),
            _ => None,
        }
    }
}

impl Track {
    /// The track's earlier source of `source`'s kind.
    pub fn earlier_like(&self, source: &Source) -> Option<&EarlierSource> {
        self.earlier.iter().find(|e| e.source.same_kind(source))
    }

    /// Makes `source` the track's source. The present one is kept with its automation, and if
    /// the track had one of `source`'s kind earlier, that comes back in place of `source`.
    fn change_source(&mut self, source: Source) {
        let returning = self
            .earlier
            .iter()
            .position(|e| e.source.same_kind(&source))
            .map(|index| self.earlier.remove(index));
        let old = std::mem::replace(&mut self.source, source);
        let lanes = old
            .slot()
            .map(|slot| self.take_lanes(slot.id))
            .unwrap_or_default();
        // The same instrument again is a fresh start.
        if !matches!(old, Source::None) && !old.same_kind(&self.source) {
            self.earlier.push(EarlierSource {
                source: old,
                automation: lanes,
            });
        }
        let Some(returning) = returning else { return };
        self.source = returning.source;
        for EarlierLane { pattern, lane } in returning.automation {
            if let Some(pattern) = self.pattern_mut(pattern) {
                pattern.automation.push(lane);
            }
        }
    }

    /// Takes the lanes that automate `slot` out of the patterns.
    fn take_lanes(&mut self, slot: SlotId) -> Vec<EarlierLane> {
        let mut taken = Vec::new();
        for pattern in &mut self.patterns {
            let id = pattern.id;
            let lanes = pattern
                .automation
                .extract_if(.., |lane| lane.target.slot == slot);
            taken.extend(lanes.map(|lane| EarlierLane { pattern: id, lane }));
        }
        taken
    }
}

impl Song {
    /// Gives `track` another source, as an earlier one of the same kind left it if there is
    /// one. `None` without such a track; otherwise the instrument's slot, if it is one.
    ///
    /// The sidechain of a plugin that comes back is dropped if it cannot work any more.
    pub fn change_source(&mut self, track: TrackId, source: Source) -> Option<Option<SlotId>> {
        self.track_mut(track)?.change_source(source);
        let slot = self.track(track)?.source.slot().map(|slot| slot.id);
        if let Some(id) = slot
            && self.broken_sidechains().iter().any(|b| b.slot == id)
            && let Some(slot) = self.plugin_slot_mut(id)
        {
            slot.sidechain = None;
        }
        Some(slot)
    }

    /// Every plugin slot whose settings the song holds: the ones that play
    /// ([`all_slots`](Self::all_slots)) and the tracks' earlier instruments.
    pub fn stored_slots(&self) -> impl Iterator<Item = &PluginSlot> {
        let earlier = self.tracks.iter().flat_map(|t| &t.earlier);
        self.all_slots()
            .chain(earlier.filter_map(|e| e.source.slot()))
    }

    pub fn stored_slots_mut(&mut self) -> impl Iterator<Item = &mut PluginSlot> {
        self.tracks
            .iter_mut()
            .flat_map(|track| {
                let earlier = track.earlier.iter_mut().map(|e| &mut e.source);
                [&mut track.source]
                    .into_iter()
                    .chain(earlier)
                    .filter_map(Source::slot_mut)
                    .chain(&mut track.effects)
            })
            .chain(&mut self.master.effects)
    }
}

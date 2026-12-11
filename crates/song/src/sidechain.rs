//! Sidechains: a plugin slot may listen to another track's sound on its sidechain input (a
//! ducker on the bass listening to the kick). A track whose plugins listen to other tracks is
//! rendered after them, so tracks may never listen to each other in a loop.

use crate::{PluginSlot, SlotId, Song, Track, TrackId};
use serde::{Deserialize, Serialize};

/// What a plugin's sidechain input hears: a track, and where in that track.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "SidechainFile")]
pub struct Sidechain {
    pub track: TrackId,
    #[serde(default, skip_serializing_if = "SidechainTap::is_default")]
    pub tap: SidechainTap,
}

/// Where a sidechain listens to its track.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SidechainTap {
    /// After the track's effects, before its fader, pan, mute and solo: turning the track down
    /// or muting it changes nothing, so a muted track can be a silent trigger.
    #[default]
    PreFader,
    /// As the track is heard in the mix: after its fader, pan, mute and solo. Turning it down
    /// weakens the sidechain; muting it, or soloing another track, silences it.
    PostFader,
}

impl Sidechain {
    /// Listening to `track` before its fader.
    pub fn new(track: TrackId) -> Self {
        Self {
            track,
            tap: SidechainTap::PreFader,
        }
    }

    /// Listening to `track` after its fader.
    pub fn post_fader(track: TrackId) -> Self {
        Self {
            track,
            tap: SidechainTap::PostFader,
        }
    }
}

impl SidechainTap {
    pub const ALL: [SidechainTap; 2] = [SidechainTap::PreFader, SidechainTap::PostFader];

    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// [`Sidechain`] as read from song files: also the bare track id the first files held.
#[derive(Deserialize)]
#[serde(untagged)]
enum SidechainFile {
    Track(TrackId),
    Full(SidechainFields),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SidechainFields {
    track: TrackId,
    #[serde(default)]
    tap: SidechainTap,
}

impl From<SidechainFile> for Sidechain {
    fn from(file: SidechainFile) -> Self {
        match file {
            SidechainFile::Track(track) => Sidechain::new(track),
            SidechainFile::Full(SidechainFields { track, tap }) => Sidechain { track, tap },
        }
    }
}

/// A sidechain the engine cannot serve: its plugin hears silence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrokenSidechain {
    pub slot: SlotId,
    /// The track the slot belongs to, or `None` for the master bus.
    pub track: Option<TrackId>,
    pub problem: String,
}

impl Song {
    /// The tracks in the order to render them: each after every track its plugins listen to,
    /// otherwise in song order. Tracks caught in a sidechain loop come last, in song order.
    pub fn render_order(&self) -> Vec<TrackId> {
        let mut order: Vec<TrackId> = Vec::with_capacity(self.tracks.len());
        let mut waiting: Vec<&Track> = self.tracks.iter().collect();
        loop {
            let ready = waiting.iter().position(|track| {
                listens_to(track)
                    .all(|key| key == track.id || order.contains(&key) || self.track(key).is_none())
            });
            match ready {
                Some(index) => order.push(waiting.remove(index).id),
                None => break,
            }
        }
        order.extend(waiting.iter().map(|t| t.id));
        order
    }

    /// Whether a plugin on track `listener` (`None`: the master bus) may listen to track `key`
    /// without closing a loop: `key` exists, is not `listener` and does not itself listen,
    /// directly or through other tracks, to `listener`.
    pub fn can_listen(&self, listener: Option<TrackId>, key: TrackId) -> bool {
        if self.track(key).is_none() {
            return false;
        }
        match listener {
            None => true,
            Some(listener) => listener != key && !self.reaches(key, listener),
        }
    }

    /// The slots listening to track `key`, with the track each belongs to (`None`: master).
    pub fn listeners(&self, key: TrackId) -> Vec<(Option<TrackId>, &PluginSlot)> {
        self.owned_slots()
            .filter(|(_, slot)| slot.sidechain.is_some_and(|s| s.track == key))
            .collect()
    }

    /// Every sidechain naming a missing track, the slot's own track, or closing a loop.
    pub fn broken_sidechains(&self) -> Vec<BrokenSidechain> {
        let mut broken = Vec::new();
        for (track, slot) in self.owned_slots() {
            let Some(Sidechain { track: key, .. }) = slot.sidechain else {
                continue;
            };
            let problem = match self.track(key) {
                None => format!("its sidechain track {key} does not exist"),
                Some(_) if track == Some(key) => "it listens to its own track".to_owned(),
                Some(key_track) if track.is_some_and(|t| self.reaches(key, t)) => format!(
                    "sidechain loop: track {:?} listens back to this one",
                    key_track.name
                ),
                Some(_) => continue,
            };
            broken.push(BrokenSidechain {
                slot: slot.id,
                track,
                problem,
            });
        }
        broken
    }

    pub(crate) fn check_sidechains(&self) -> Result<(), String> {
        match self.broken_sidechains().first() {
            Some(broken) => Err(format!("slot {}: {}", broken.slot, broken.problem)),
            None => Ok(()),
        }
    }

    /// Every plugin slot with the track it belongs to (`None`: the master bus).
    fn owned_slots(&self) -> impl Iterator<Item = (Option<TrackId>, &PluginSlot)> {
        let tracks = self
            .tracks
            .iter()
            .flat_map(|t| t.slots().map(move |s| (Some(t.id), s)));
        tracks.chain(self.master.effects.iter().map(|s| (None, s)))
    }

    /// Whether track `from` listens to track `to`, directly or through other tracks.
    fn reaches(&self, from: TrackId, to: TrackId) -> bool {
        let mut seen = vec![from];
        let mut stack = vec![from];
        while let Some(id) = stack.pop() {
            let Some(track) = self.track(id) else {
                continue;
            };
            for key in listens_to(track) {
                if key == to {
                    return true;
                }
                if !seen.contains(&key) {
                    seen.push(key);
                    stack.push(key);
                }
            }
        }
        false
    }
}

/// The tracks `track`'s plugins listen to (with repeats).
fn listens_to(track: &Track) -> impl Iterator<Item = TrackId> + '_ {
    track.slots().filter_map(|slot| Some(slot.sidechain?.track))
}

//! Wiring: where each track's sound and notes go. A track's sound runs through its fader to
//! the master bus, or into another track, a bus, whose effects it then shares; sends take
//! further copies of it to other tracks. Its notes can play other tracks' instruments besides
//! its own. Sidechains ([`crate::sidechain`]) are the third kind of cable.
//!
//! A track that hears others (by any cable but notes) is rendered after them, so sound may
//! never run in a loop.

use crate::{Sidechain, Song, Source, Track, TrackId};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// A copy of a track's sound, after its fader, for another track to put its effects on.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuxSend {
    pub track: TrackId,
    /// In dB; 0.0 is as loud as the track itself.
    #[serde(default)]
    pub level_db: f32,
}

impl AuxSend {
    pub fn new(track: TrackId) -> Self {
        Self {
            track,
            level_db: 0.0,
        }
    }

    pub fn gain(&self) -> f32 {
        10f32.powf(self.level_db / 20.0)
    }
}

/// A cable the engine cannot serve: nothing comes through it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrokenCable {
    pub from: TrackId,
    pub problem: String,
}

impl Track {
    /// The tracks this one's sound goes to: its output, unless that is the master bus, and
    /// its sends.
    pub fn sound_goes_to(&self) -> impl Iterator<Item = TrackId> + '_ {
        let sends = self.sends.iter().map(|send| send.track);
        self.output.into_iter().chain(sends)
    }

    /// The tracks its plugins' sidechains listen to (with repeats).
    fn listens_to(&self) -> impl Iterator<Item = TrackId> + '_ {
        let sidechains = self.slots().filter_map(|slot| slot.sidechain);
        sidechains.map(|Sidechain { track, .. }| track)
    }
}

impl Song {
    /// The tracks whose sound comes into `track`, by their outputs and sends.
    pub fn fed_by(&self, track: TrackId) -> impl Iterator<Item = &Track> + '_ {
        let feeds = move |t: &&Track| t.sound_goes_to().any(|to| to == track);
        self.tracks.iter().filter(feeds)
    }

    /// The tracks in the order to render them: each after every track it hears, otherwise in
    /// song order. Tracks caught in a loop come last, in song order.
    pub fn render_order(&self) -> Vec<TrackId> {
        let mut order: Vec<TrackId> = Vec::with_capacity(self.tracks.len());
        let mut waiting: Vec<&Track> = self.tracks.iter().collect();
        loop {
            let ready = waiting.iter().position(|track| {
                self.heard_by(track)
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

    /// Whether the sound of `from` may go into `to` without closing a loop: both exist, and
    /// `from` does not itself hear `to`, directly or through other tracks.
    pub fn can_feed(&self, from: TrackId, to: TrackId) -> bool {
        from != to
            && self.track(from).is_some()
            && self.track(to).is_some()
            && !self.reaches(from, to)
    }

    /// Whether the notes of `from` may play `to`: another track that is there. Notes are not
    /// passed on, so they need no order and make no loops.
    pub fn can_play(&self, from: TrackId, to: TrackId) -> bool {
        from != to && self.track(from).is_some() && self.track(to).is_some()
    }

    /// Every output, send and note cable that names a missing track or its own, or closes a
    /// loop.
    pub fn broken_cables(&self) -> Vec<BrokenCable> {
        let mut broken = Vec::new();
        for track in &self.tracks {
            let sound = track.sound_goes_to().map(|to| ("sound", to));
            let notes = track.plays.iter().map(|to| ("notes", *to));
            for (what, to) in sound.chain(notes) {
                let problem = match self.track(to) {
                    None => format!("its {what} go to track {to}, which does not exist"),
                    Some(_) if to == track.id => format!("its {what} go to itself"),
                    Some(other) if what == "sound" && self.reaches(track.id, to) => {
                        format!("loop: its sound comes back from track {:?}", other.name)
                    }
                    Some(_) => continue,
                };
                broken.push(BrokenCable {
                    from: track.id,
                    problem,
                });
            }
        }
        broken
    }

    pub(crate) fn check_cables(&self) -> Result<(), String> {
        for track in &self.tracks {
            let mut seen = HashSet::new();
            if !track.sends.iter().all(|send| seen.insert(send.track)) {
                return Err(format!("track {:?}: two sends to one track", track.name));
            }
            let mut seen = HashSet::new();
            if !track.plays.iter().all(|to| seen.insert(to)) {
                return Err(format!("track {:?}: plays a track twice", track.name));
            }
        }
        match self.broken_cables().first() {
            Some(broken) => {
                let name = self.track(broken.from).map_or("", |t| t.name.as_str());
                Err(format!("track {name:?}: {}", broken.problem))
            }
            None => Ok(()),
        }
    }

    /// Pulls out every cable to `track`: outputs return to the master bus, and sidechains to
    /// silence.
    pub fn unplug(&mut self, track: TrackId) {
        for other in &mut self.tracks {
            other.output = other.output.filter(|to| *to != track);
            other.sends.retain(|send| send.track != track);
            other.plays.retain(|to| *to != track);
        }
        for slot in self.stored_slots_mut() {
            slot.sidechain = slot.sidechain.filter(|s| s.track != track);
        }
    }

    /// Whether track `from` hears track `to`, directly or through other tracks.
    pub(crate) fn reaches(&self, from: TrackId, to: TrackId) -> bool {
        self.closure([from], |track| self.heard_by(track).collect())
            .into_iter()
            .any(|(track, distance)| track == to && distance > 0)
    }

    /// The tracks that must be rendered before `track` (with repeats).
    fn heard_by<'a>(&'a self, track: &'a Track) -> impl Iterator<Item = TrackId> + 'a {
        track
            .listens_to()
            .chain(self.fed_by(track.id).map(|feeder| feeder.id))
    }

    /// The tracks reached from `starts` by following `next`, each with how many steps away it
    /// first was; one that leads back to a start is listed again for that.
    fn closure(
        &self,
        starts: impl IntoIterator<Item = TrackId>,
        next: impl Fn(&Track) -> Vec<TrackId>,
    ) -> Vec<(TrackId, usize)> {
        let mut reached: Vec<(TrackId, usize)> = starts.into_iter().map(|t| (t, 0)).collect();
        let mut index = 0;
        while let Some(&(id, distance)) = reached.get(index) {
            index += 1;
            for id in self.track(id).map(&next).unwrap_or_default() {
                if !reached.iter().any(|(seen, d)| *seen == id && *d > 0) {
                    reached.push((id, distance + 1));
                }
            }
        }
        reached
    }

    /// What is heard of each track, by the mutes and solos.
    pub fn audibility(&self) -> Audibility {
        let ids = |of: &dyn Fn(&Track) -> bool| -> HashSet<TrackId> {
            let tracks = self.tracks.iter().filter(|t| of(t));
            tracks.map(|t| t.id).collect()
        };
        let muted = ids(&|t| t.mute);
        let soloed = ids(&|t| t.solo);
        let set = |closure: Vec<(TrackId, usize)>| -> HashSet<TrackId> {
            closure.into_iter().map(|(track, _)| track).collect()
        };
        let feeders = |track: &Track| self.fed_by(track.id).map(|t| t.id).collect();
        let towards = set(self.closure(soloed.iter().copied(), feeders));
        // What a soloed track plays is heard with it, in full.
        let players = self.tracks.iter().filter(|t| t.solo);
        let played = players.flat_map(|t| t.plays.iter().copied());
        let sounding: Vec<TrackId> = soloed.iter().copied().chain(played).collect();
        let feeding = set(self.closure(sounding.iter().copied(), feeders));
        let carrying = set(self.closure(sounding, |track| track.sound_goes_to().collect()));
        Audibility {
            muted,
            soloed,
            towards,
            feeding,
            carrying,
        }
    }

    /// The layers the tracks play in, for a layered export: [`MAIN_LAYER`] first, then by
    /// name. A track that only passes sound or notes on plays in the layers of the others.
    ///
    /// [`MAIN_LAYER`]: crate::MAIN_LAYER
    pub fn layers(&self) -> Vec<String> {
        let sounding = self.tracks.iter().filter(|t| !self.only_passes_on(t));
        let mut layers: Vec<String> = sounding.map(|t| t.layer_name().into()).collect();
        layers.sort_by(|a, b| (a != crate::MAIN_LAYER, a).cmp(&(b != crate::MAIN_LAYER, b)));
        layers.dedup();
        layers
    }

    /// The song with only the tracks of `layer` heard, through whatever buses they take. The
    /// others are muted rather than left out, so every plugin still runs, and a sidechain
    /// before a fader still hears its track.
    pub fn only_layer(&self, layer: &str) -> Song {
        let members = self.tracks.iter().filter(|t| !self.only_passes_on(t));
        let members: HashSet<TrackId> = members
            .filter(|t| t.layer_name() == layer)
            .map(|t| t.id)
            .collect();
        let carrying: HashSet<TrackId> = self
            .closure(members.iter().copied(), |t| t.sound_goes_to().collect())
            .into_iter()
            .map(|(track, _)| track)
            .collect();
        let mut song = self.clone();
        for track in &mut song.tracks {
            if members.contains(&track.id) {
                continue;
            }
            let plays_members = track.plays.iter().any(|to| members.contains(to));
            if !(carrying.contains(&track.id) || plays_members) {
                track.mute = true;
                continue;
            }
            // It passes the layer's sound or notes on, but has nothing to add to it.
            match &mut track.source {
                Source::Instrument(slot) => slot.bypass = true,
                source => *source = Source::None,
            }
        }
        song
    }

    /// Whether `track` has no sound of its own, only cables: a bus, or notes for others.
    pub fn only_passes_on(&self, track: &Track) -> bool {
        track.source == Source::None
            && (!track.plays.is_empty() || self.fed_by(track.id).next().is_some())
    }
}

/// What the mutes and solos let through each cable. Mute silences a track's sound and the
/// notes it sends to others. With any track soloed, only what the soloed ones make is heard,
/// through the buses they go to, and a soloed bus is heard with what feeds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Audibility {
    muted: HashSet<TrackId>,
    soloed: HashSet<TrackId>,
    /// The soloed tracks, and those whose sound goes to them.
    towards: HashSet<TrackId>,
    /// The same, counting the tracks that soloed ones play as soloed.
    feeding: HashSet<TrackId>,
    /// Those, and the tracks their sound goes to.
    carrying: HashSet<TrackId>,
}

impl Audibility {
    /// Whether the sound of `from` is heard at `to` (`None`: the master bus).
    pub fn sound(&self, from: TrackId, to: Option<TrackId>) -> bool {
        let through = || {
            self.carrying.contains(&from)
                || to.is_some_and(|to| self.feeding.contains(&from) && self.feeding.contains(&to))
        };
        !self.muted.contains(&from) && (self.soloed.is_empty() || through())
    }

    /// Whether the notes of `from` play `to`.
    pub fn notes(&self, from: TrackId, to: TrackId) -> bool {
        let through = || self.soloed.contains(&from) || self.towards.contains(&to);
        !self.muted.contains(&from) && (self.soloed.is_empty() || through())
    }
}

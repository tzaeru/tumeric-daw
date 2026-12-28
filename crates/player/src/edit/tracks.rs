//! Tracks, sources and effect chains, the master bus's included.

use super::patterns::add_pattern;
use super::{assign, keep_only};
use song::{PluginSlot, Sidechain, SidechainTap, SlotId, Song, Source, TestSignal, Track, TrackId};
use std::collections::HashSet;
use std::path::PathBuf;

/// A plugin to put in a slot, as found by plugin discovery.
#[derive(Clone, Debug, PartialEq)]
pub struct PluginRef {
    pub plugin_id: String,
    pub name: String,
    pub bundle: Option<PathBuf>,
}

impl PluginRef {
    fn slot(&self, id: SlotId) -> PluginSlot {
        PluginSlot {
            bundle: self.bundle.clone(),
            ..PluginSlot::new(id, self.plugin_id.clone())
        }
    }
}

/// `base`, or `base 2`, `base 3`... whichever no track uses yet.
fn unique_track_name(song: &Song, base: &str) -> String {
    let taken: HashSet<&str> = song.tracks.iter().map(|t| t.name.as_str()).collect();
    if !taken.contains(base) {
        return base.to_owned();
    }
    (2..)
        .map(|n| format!("{base} {n}"))
        .find(|name| !taken.contains(name.as_str()))
        .expect("some number is free")
}

/// Appends a track playing `source`, with an empty one-bar pattern ready for notes.
pub fn add_track(song: &mut Song, name: &str, source: Source) -> TrackId {
    let id = song.new_track_id();
    let name = unique_track_name(song, name);
    song.tracks.push(Track::new(id, name, source));
    let bar = song.timing().ticks_per_bar();
    add_pattern(song, id, bar);
    id
}

pub fn add_instrument_track(song: &mut Song, plugin: &PluginRef) -> TrackId {
    let slot = plugin.slot(song.new_slot_id());
    add_track(song, &plugin.name, Source::Instrument(slot))
}

pub fn add_signal_track(song: &mut Song, signal: TestSignal) -> TrackId {
    add_track(song, "Test signal", Source::TestSignal(signal))
}

/// Removes a track with its clips. Plugins that listened to it on their sidechain hear
/// nothing now.
pub fn remove_track(song: &mut Song, track: TrackId) -> bool {
    let removed = keep_only(&mut song.tracks, |t| t.id != track);
    song.arrangement.retain(|c| c.track != track);
    for slot in song.stored_slots_mut() {
        if slot.sidechain.is_some_and(|s| s.track == track) {
            slot.sidechain = None;
        }
    }
    removed
}

/// Moves a track to `index` in the track list (clamped).
pub fn move_track(song: &mut Song, track: TrackId, index: usize) -> bool {
    let Some(from) = song.track_index(track) else {
        return false;
    };
    let moved = song.tracks.remove(from);
    let index = index.min(song.tracks.len());
    song.tracks.insert(index, moved);
    from != index
}

/// A new source playing `plugin`, for a track of `song`.
pub fn instrument(song: &Song, plugin: &PluginRef) -> Source {
    Source::Instrument(plugin.slot(song.new_slot_id()))
}

/// Forgets the settings of the sources `track` had before.
pub fn forget_earlier(song: &mut Song, track: TrackId) -> bool {
    song.track_mut(track)
        .is_some_and(|t| keep_only(&mut t.earlier, |_| false))
}

/// Inserts an effect at `index` (or the end) of a track's chain.
pub fn add_effect(
    song: &mut Song,
    track: TrackId,
    plugin: &PluginRef,
    index: Option<usize>,
) -> Option<SlotId> {
    let id = song.new_slot_id();
    let slot = plugin.slot(id);
    let effects = &mut song.track_mut(track)?.effects;
    let index = index.unwrap_or(effects.len()).min(effects.len());
    effects.insert(index, slot);
    Some(id)
}

/// Inserts an effect at `index` (or the end) of the master bus's chain.
pub fn add_master_effect(song: &mut Song, plugin: &PluginRef, index: Option<usize>) -> SlotId {
    let id = song.new_slot_id();
    let effects = &mut song.master.effects;
    let index = index.unwrap_or(effects.len()).min(effects.len());
    effects.insert(index, plugin.slot(id));
    id
}

/// Removes an effect (a track's or the master's), or empties the source if `slot` is an
/// instrument. Its automation lanes go too.
pub fn remove_slot(song: &mut Song, slot: SlotId) -> bool {
    let mut removed = false;
    for track in &mut song.tracks {
        if track.instrument().is_some_and(|s| s.id == slot) {
            track.source = Source::None;
            removed = true;
        }
        removed |= keep_only(&mut track.effects, |s| s.id != slot);
    }
    removed |= keep_only(&mut song.master.effects, |s| s.id != slot);
    prune_automation(song);
    removed
}

/// Moves an effect to `index` within its chain (clamped), a track's or the master's.
pub fn move_effect(song: &mut Song, slot: SlotId, index: usize) -> bool {
    let chains = song
        .tracks
        .iter_mut()
        .map(|t| &mut t.effects)
        .chain([&mut song.master.effects]);
    for effects in chains {
        if let Some(from) = effects.iter().position(|s| s.id == slot) {
            let moved = effects.remove(from);
            let index = index.min(effects.len());
            effects.insert(index, moved);
            return from != index;
        }
    }
    false
}

/// Whether `slot` is one of the master bus's effects.
pub fn is_master_slot(song: &Song, slot: SlotId) -> bool {
    song.master_slot(slot).is_some()
}

pub fn set_bypass(song: &mut Song, slot: SlotId, bypass: bool) -> bool {
    song.plugin_slot_mut(slot)
        .is_some_and(|s| assign(&mut s.bypass, bypass))
}

/// Makes `slot` listen to `track` on its sidechain input, where it listened before (before
/// the fader for a new sidechain), or to nothing. Refused when `track` is the slot's own or
/// listens back to it, directly or through other tracks.
pub fn set_sidechain(song: &mut Song, slot: SlotId, track: Option<TrackId>) -> bool {
    let owner = track_of_slot(song, slot);
    if track.is_some_and(|key| !song.can_listen(owner, key)) {
        return false;
    }
    song.plugin_slot_mut(slot).is_some_and(|s| {
        let tap = s.sidechain.map(|old| old.tap).unwrap_or_default();
        let sidechain = track.map(|track| Sidechain { track, tap });
        assign(&mut s.sidechain, sidechain)
    })
}

/// Makes `slot`'s sidechain listen before or after its track's fader. Nothing to change
/// without a sidechain.
pub fn set_sidechain_tap(song: &mut Song, slot: SlotId, tap: SidechainTap) -> bool {
    song.plugin_slot_mut(slot)
        .and_then(|s| s.sidechain.as_mut())
        .is_some_and(|sidechain| assign(&mut sidechain.tap, tap))
}

/// Clears `slot`'s sidechain if it cannot work where the slot is now (on the track it listens
/// to, or one listening back to it), e.g. after a move. Returns the track it listened to.
pub fn drop_broken_sidechain(song: &mut Song, slot: SlotId) -> Option<TrackId> {
    if !song.broken_sidechains().iter().any(|b| b.slot == slot) {
        return None;
    }
    Some(song.plugin_slot_mut(slot)?.sidechain.take()?.track)
}

/// Names a slot. Blank text (or the plugin's own name, `plugin_name`) clears the label, so the
/// plugin's name shows; a long label is cut to what a song file allows.
pub fn set_label(song: &mut Song, slot: SlotId, label: &str, plugin_name: &str) -> bool {
    let clean: String = label
        .chars()
        .filter(|c| !c.is_control())
        .take(song::limits::MAX_LABEL_CHARS)
        .collect();
    let clean = clean.trim();
    let label = (!clean.is_empty() && clean != plugin_name).then(|| clean.to_owned());
    song.plugin_slot_mut(slot)
        .is_some_and(|s| assign(&mut s.label, label))
}

/// Drops automation lanes whose plugin is no longer in the lane's own track.
pub fn prune_automation(song: &mut Song) {
    for track in &mut song.tracks {
        let slots: HashSet<SlotId> = track.slots().map(|s| s.id).collect();
        for pattern in &mut track.patterns {
            pattern
                .automation
                .retain(|l| slots.contains(&l.target.slot));
        }
    }
}

/// The track holding `slot`.
pub fn track_of_slot(song: &Song, slot: SlotId) -> Option<TrackId> {
    song.slot(slot).map(|(track, _)| track.id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use song::{AutomationPoint, Curve, ParamTarget, SignalGate, SignalKind};

    fn plugin(id: &str) -> PluginRef {
        PluginRef {
            plugin_id: id.into(),
            name: "Synth".into(),
            bundle: Some("/x/y.clap".into()),
        }
    }

    fn signal() -> TestSignal {
        TestSignal {
            kind: SignalKind::Noise,
            amplitude: 0.25,
            gate: SignalGate::Playing,
        }
    }

    #[test]
    fn track_and_effect_edits_keep_the_song_valid() {
        // New tracks get unique ids, names and a bar-long pattern, and reorder.
        let mut song = Song::new("t");
        let a = add_instrument_track(&mut song, &plugin("a"));
        let b = add_instrument_track(&mut song, &plugin("a"));
        let c = add_signal_track(&mut song, signal());
        assert_ne!(a, b);
        assert_eq!(song.track(b).unwrap().name, "Synth 2");
        assert_eq!(song.track(c).unwrap().patterns[0].length, 384);
        let slots: Vec<SlotId> = song
            .tracks
            .iter()
            .flat_map(|t| t.slots())
            .map(|s| s.id)
            .collect();
        assert_eq!(slots.len(), 2);
        assert_ne!(slots[0], slots[1]);
        assert_eq!(
            song.track(a).unwrap().instrument().unwrap().bundle,
            Some("/x/y.clap".into())
        );
        song.validate().unwrap();

        let mut song = Song::new("t");
        let a = add_signal_track(&mut song, signal());
        let b = add_signal_track(&mut song, signal());
        let c = add_signal_track(&mut song, signal());
        assert!(move_track(&mut song, c, 0));
        let ids: Vec<TrackId> = song.tracks.iter().map(|t| t.id).collect();
        assert_eq!(ids, vec![c, a, b]);
        assert_eq!(song.tracks[2].name, "Test signal 2");

        // Effects insert, move, bypass and remove.
        let mut song = Song::new("t");
        let track = add_signal_track(&mut song, signal());
        let first = add_effect(&mut song, track, &plugin("fx"), None).unwrap();
        let second = add_effect(&mut song, track, &plugin("fx"), None).unwrap();
        let front = add_effect(&mut song, track, &plugin("fx"), Some(0)).unwrap();
        let order = |song: &Song| -> Vec<SlotId> {
            song.track(track)
                .unwrap()
                .effects
                .iter()
                .map(|s| s.id)
                .collect()
        };
        assert_eq!(order(&song), vec![front, first, second]);
        assert!(move_effect(&mut song, front, 9));
        assert_eq!(order(&song), vec![first, second, front]);
        assert!(!move_effect(&mut song, front, 2), "already there");
        assert!(set_bypass(&mut song, second, true));
        assert!(!set_bypass(&mut song, second, true));
        assert!(song.slot(second).unwrap().1.bypass);
        assert!(set_label(&mut song, second, "  Pedal\n", "Synth"));
        assert_eq!(song.slot(second).unwrap().1.label.as_deref(), Some("Pedal"));
        assert!(!set_label(&mut song, second, "Pedal", "Synth"));
        assert!(set_label(&mut song, second, &"x".repeat(500), "Synth"));
        song.validate().unwrap();
        assert!(set_label(&mut song, second, " ", "Synth"));
        assert_eq!(song.slot(second).unwrap().1.label, None, "blank clears it");
        assert!(
            !set_label(&mut song, second, "Synth", "Synth"),
            "the plugin's name"
        );
        assert!(remove_slot(&mut song, first));
        assert_eq!(order(&song), vec![second, front]);
        assert_eq!(track_of_slot(&song, front), Some(track));
        song.validate().unwrap();

        // Removing plugins and tracks takes their automation and clips.
        let mut song = Song::new("t");
        let track = add_instrument_track(&mut song, &plugin("synth"));
        let synth = song.track(track).unwrap().instrument().unwrap().id;
        let fx = add_effect(&mut song, track, &plugin("fx"), None).unwrap();
        let pattern = &mut song.track_mut(track).unwrap().patterns[0];
        for slot in [synth, fx] {
            pattern
                .lane_mut(ParamTarget { slot, param_id: 1 })
                .insert(AutomationPoint {
                    tick: 0,
                    value: 0.5,
                    curve: Curve::Step,
                });
        }
        let pattern_id = pattern.id;
        crate::edit::arrangement::place_clip(&mut song, track, pattern_id, 0);

        remove_slot(&mut song, fx);
        let lanes = &song.track(track).unwrap().patterns[0].automation;
        assert_eq!(lanes.len(), 1);
        assert_eq!(lanes[0].target.slot, synth);

        // Another instrument takes its place with no automation; changing back returns the
        // first with its settings and its lanes, but for those of a pattern gone meanwhile.
        let second = add_pattern(&mut song, track, 96).unwrap();
        let points = song.track(track).unwrap().patterns[0].automation[0].clone();
        let pattern = song.track_mut(track).unwrap().pattern_mut(second).unwrap();
        pattern.automation.push(points);
        song.plugin_slot_mut(synth).unwrap().state = Some(vec![1, 2, 3]);
        let before = song.clone();
        let other = instrument(&song, &plugin("other"));
        let new_synth = song.change_source(track, other).unwrap().unwrap();
        assert_ne!(new_synth, synth);
        let changed = song.track(track).unwrap();
        assert!(changed.patterns.iter().all(|p| p.automation.is_empty()));
        assert_eq!(changed.earlier.len(), 1);
        song.validate().unwrap();
        assert_eq!(Song::from_ron(&song.to_ron().unwrap()).unwrap(), song);

        let mut back = song.clone();
        let first = instrument(&back, &plugin("synth"));
        assert_eq!(back.change_source(track, first), Some(Some(synth)));
        assert_eq!(back.track(track).unwrap().earlier.len(), 1, "the other");
        assert!(forget_earlier(&mut back, track));
        assert_eq!(back, before);

        crate::edit::patterns::remove_pattern(&mut song, track, second);
        let first = instrument(&song, &plugin("synth"));
        song.change_source(track, first);
        assert_eq!(song.track(track).unwrap().patterns[0].automation.len(), 1);
        song.change_source(track, Source::None);
        assert_eq!(song.track(track).unwrap().earlier.len(), 2);
        song.validate().unwrap();

        assert!(remove_track(&mut song, track));
        assert!(song.tracks.is_empty() && song.arrangement.is_empty());
    }
}

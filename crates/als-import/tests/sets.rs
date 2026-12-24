//! The Live sets the importer was written against, which are not in the repository: invariants
//! of every imported song. `$TUMERIC_ALS_SETS` names their folder; the test skips without it.

use als_import::als::{self, LiveSet, MidiClip, TrackKind};
use als_import::contract;
use als_import::plugin_state::PluginState;
use als_import::{Options, import};
use song::{Song, Source};
use std::path::{Path, PathBuf};

const SETS_VAR: &str = "TUMERIC_ALS_SETS";
const NAMES: [&str; 7] = [
    "joku melodia",
    "never alone",
    "the cauldron",
    "witch3",
    "witch4",
    "pörinää",
    "Untitled",
];

fn set_path(name: &str) -> Option<PathBuf> {
    let Some(sets) = std::env::var_os(SETS_VAR) else {
        eprintln!("skipping: ${SETS_VAR} is not set");
        return None;
    };
    let path = Path::new(&sets).join(format!("{name}.als"));
    if path.is_file() {
        Some(path)
    } else {
        eprintln!("skipping: {} is not on this machine", path.display());
        None
    }
}

fn parse(name: &str) -> Option<LiveSet> {
    Some(als::parse_file(&set_path(name)?).expect("the set parses"))
}

/// A temporary output folder, emptied first.
fn out_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("als-import-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn in_place() -> Options {
    Options {
        copy_samples: false,
        ..Options::default()
    }
}

/// Notes Live plays for a clip, expanded independently of the importer's clip code: the
/// survey's reference implementation (`alsread.expand_notes`), plus starts before the loop brace.
fn expanded_count(clip: &MidiClip) -> usize {
    if clip.disabled {
        return 0;
    }
    let notes: Vec<_> = clip.notes.iter().filter(|n| n.enabled).collect();
    let (start, end) = (clip.start, clip.end);
    let lp = clip.looping;
    if !lp.on {
        return notes
            .iter()
            .filter(|n| n.time >= lp.start && start + n.time - lp.start < end)
            .count();
    }
    let length = lp.end - lp.start;
    let mut t0 = start - lp.start_relative;
    let mut count = 0;
    // The first pass may start before the loop brace.
    let mut from = lp.start + lp.start_relative.min(0.0);
    while t0 < end {
        for note in &notes {
            if !(from <= note.time && note.time < lp.end) {
                continue;
            }
            let t = t0 + (note.time - lp.start);
            if t >= start && t < end {
                count += 1;
            }
        }
        t0 += length;
        from = lp.start;
    }
    count
}

fn kit_of(track: &song::Track) -> Option<serde_json::Value> {
    let Source::Instrument(slot) = &track.source else {
        return None;
    };
    if slot.plugin_id != contract::SAMPLER {
        return None;
    }
    let state = PluginState::from_bytes(slot.state.as_ref()?).ok()?;
    serde_json::from_str(&state.fields["kit"]).ok()
}

/// Most clips per song once back-to-back clips of one pattern are joined into repeats (the
/// counts a review of the imports measured; Live has 78, 43, 47 and 87).
const MOST_CLIPS: [(&str, usize); 4] = [
    ("the cauldron", 4),
    ("joku melodia", 26),
    ("witch4", 29),
    ("witch3", 75),
];

/// Every set imports into a valid song that plays every note Live plays, in fewer clips, with
/// every plugin state readable and every kit one the Sampler reads under the same field names.
#[test]
fn every_song_validates_and_plays_every_note_live_plays() {
    for name in NAMES {
        let Some(set) = parse(name) else { return };
        let dir = out_dir("all");
        let imported = import(&set.path, &dir, &in_place()).unwrap();
        let song = Song::load(&imported.song_path).unwrap();
        song.validate().unwrap();
        if let Some((_, most)) = MOST_CLIPS.iter().find(|(set, _)| *set == name) {
            let clips = song.arrangement.len();
            assert!(clips <= *most, "{name}: {clips} clips, expected {most}");
        }
        // Live 11 sets read like Live 12 ones. Their return tracks are left out, every send to
        // them being at -inf.
        let live_11 = ["pörinää", "Untitled"].contains(&name);
        assert_eq!(
            (set.major, set.time_signature),
            (if live_11 { 11 } else { 12 }, (4, 4)),
            "{name}"
        );
        let returns: Vec<_> = imported
            .converted
            .report
            .skipped_tracks
            .iter()
            .filter(|(track, _)| track.starts_with("A-") || track.starts_with("B-"))
            .collect();
        assert_eq!(returns.len(), 2, "{name}");
        assert!(
            returns.iter().all(|(_, why)| why.contains("no signal")),
            "{name}"
        );

        let ours_of = |live: &als::Track| {
            let (_, id) = imported
                .converted
                .sources
                .iter()
                .find(|(source, _)| *source == live.name)
                .unwrap_or_else(|| panic!("{name}: {} was not imported", live.name));
            song.track(*id).unwrap()
        };
        for live in set
            .tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Midi && t.has_clips())
        {
            let ours = ours_of(live);
            let expected: usize = live.midi_clips.iter().map(expanded_count).sum();
            let played: usize = song
                .arrangement
                .iter()
                .filter(|clip| clip.track == ours.id)
                .map(|clip| ours.pattern(clip.pattern).unwrap().notes.len() * clip.repeats as usize)
                .sum();
            assert_eq!(played, expected, "{name}: {}", live.name);
        }
        for live in set
            .tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Audio && t.has_clips())
        {
            let ours = ours_of(live);
            let notes: usize = song
                .arrangement
                .iter()
                .filter(|clip| clip.track == ours.id)
                .map(|clip| ours.pattern(clip.pattern).unwrap().notes.len() * clip.repeats as usize)
                .sum();
            assert_eq!(
                notes,
                live.audio_clips.iter().filter(|c| !c.disabled).count(),
                "{name}: {}",
                live.name
            );
        }

        for track in &song.tracks {
            // Every state survives the song file.
            for slot in track
                .slots()
                .filter(|s| s.plugin_id.starts_with("tumeric-quest."))
            {
                let state = PluginState::from_bytes(slot.state.as_ref().unwrap())
                    .unwrap_or_else(|e| panic!("{name}: {} state: {e}", slot.plugin_id));
                assert_eq!(state.version, contract::STATE_VERSION);
            }
            for slot in track.slots() {
                let label = slot.label.as_deref().unwrap_or_default();
                assert!(
                    !label.is_empty(),
                    "{name}: {}: {} has no label",
                    track.name,
                    slot.plugin_id
                );
            }
            if let Some(kit) = kit_of(track) {
                let zones = kit["zones"].as_array().unwrap();
                for zone in zones {
                    // Found samples stay where they are; missing ones are expected in samples/.
                    let file = zone["file"].as_str().unwrap();
                    assert!(
                        Path::new(file).is_absolute() || file.starts_with("samples/"),
                        "{file}"
                    );
                }
                let keys: Vec<u64> = zones
                    .iter()
                    .map(|z| z["key_lo"].as_u64().unwrap())
                    .collect();
                assert!(
                    keys.is_sorted(),
                    "{name}: {}: zones out of key order {keys:?}",
                    track.name
                );
                // The Sampler's own kit model reads it, knowing every field the importer wrote.
                let theirs = sampler_core::Kit::from_json(&kit.to_string())
                    .unwrap_or_else(|e| panic!("{name}: {}: {e}", track.name));
                let theirs: serde_json::Value = serde_json::from_str(&theirs.to_json()).unwrap();
                let theirs = theirs["zones"].as_array().unwrap();
                assert_eq!(theirs.len(), zones.len(), "{name}: {}", track.name);
                for (ours, theirs) in zones.iter().zip(theirs) {
                    for field in ours.as_object().unwrap().keys() {
                        assert!(
                            theirs.get(field).is_some(),
                            "{name}: {}: the Sampler has no field {field}",
                            track.name
                        );
                    }
                }
            }
            for pattern in &track.patterns {
                for lane in &pattern.automation {
                    let (_, slot) = song.slot(lane.target.slot).expect("the lane's slot exists");
                    assert!(
                        track.slots().any(|s| s.id == slot.id),
                        "{name}: a lane on {} targets another track's slot",
                        track.name
                    );
                    let known = [
                        "mix", "res", "lfo_amt", "cutoff", "feedback", "decay", "out", "gain",
                        "pan",
                    ]
                    .iter()
                    .any(|id| {
                        contract::kind(&slot.plugin_id, id).is_some()
                            && song::clap_param_id(id) == lane.target.param_id
                    });
                    assert!(
                        known,
                        "{name}: lane param {} on {}",
                        lane.target.param_id, slot.plugin_id
                    );
                    assert!(lane.points.iter().all(|p| p.tick < pattern.length));
                }
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}

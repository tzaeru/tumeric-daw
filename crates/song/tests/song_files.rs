//! Song files: plugin state stored safely, and the RON format, old and new, as people write
//! it.

use song::*;

const EXAMPLE: &str = include_str!("../../../docs/host-engine/c-major-scale.ron");

fn song_with_state(bytes: Vec<u8>) -> Song {
    let mut song = Song::new("t");
    song.tracks.push(Track::new(
        TrackId(1),
        "t",
        Source::Instrument(PluginSlot {
            state: Some(bytes),
            ..PluginSlot::new(SlotId(1), "x")
        }),
    ));
    song
}

fn slot(song: &Song) -> &PluginSlot {
    song.slot(SlotId(1)).unwrap().1
}

#[test]
fn plugin_state_is_checksummed_damage_is_kept_and_version_one_still_loads() {
    // Saved with its length and the standard CRC-32 beside the base64 data.
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    let bytes: Vec<u8> = (0..=255).collect();
    let song = song_with_state(bytes.clone());
    let text = song.to_ron().unwrap();
    assert!(text.contains("length: 256"), "{text}");
    assert!(
        text.contains(&format!("crc32: {}", crc32(&bytes))),
        "{text}"
    );
    let back = Song::from_ron(&text).unwrap();
    assert_eq!(back, song);
    assert_eq!(slot(&back).state_problem(), None);
    // Every length round-trips, whatever its base64 padding.
    for length in 0..4 {
        let short = song_with_state(bytes[..length].to_vec());
        assert_eq!(Song::from_ron(&short.to_ron().unwrap()).unwrap(), short);
    }

    // A damaged state still loads, flagged.
    let text = song_with_state(b"plugin settings".to_vec())
        .to_ron()
        .unwrap();
    // "cGx1Z2lu..." is the base64 of the state; flip one character.
    let start = text.find("data: \"").unwrap() + 7;
    let end = start + text[start..].find('"').unwrap();
    let encoded = &text[start..end];
    let damaged_data = encoded.replacen('c', "d", 1);
    let damaged = text.replace(encoded, &damaged_data);
    assert_ne!(damaged, text);

    let song = Song::from_ron(&damaged).expect("a damaged state does not stop loading");
    let problem = slot(&song).state_problem().expect("flagged");
    assert!(problem.contains("checksum"), "{problem}");
    assert!(
        song.to_ron().unwrap().contains(&damaged_data),
        "saving keeps the damaged state as it was"
    );

    // So does one whose length differs from the recorded one.
    let long = Song::from_ron(&text.replace("length: 15", "length: 16")).unwrap();
    let problem = slot(&long).state_problem().expect("flagged");
    assert!(problem.contains("bytes long"), "{problem}");

    // Replacing the state clears the flag and saves the new one.
    let mut replaced = song.clone();
    replaced.slot_mut(SlotId(1)).unwrap().state = Some(b"new".to_vec());
    assert_eq!(slot(&replaced).state_problem(), None);
    let reloaded = Song::from_ron(&replaced.to_ron().unwrap()).unwrap();
    assert_eq!(slot(&reloaded).state.as_deref(), Some(&b"new"[..]));

    // Not even base64: still loads, flagged, and written back verbatim.
    let garbage = text.replace(encoded, "not*base64!");
    let song = Song::from_ron(&garbage).unwrap();
    assert!(slot(&song).state_problem().unwrap().contains("base64"));
    assert!(song.to_ron().unwrap().contains("not*base64!"));

    // Version 1 files with plain state still load, and are upgraded.
    let text = r#"(
        format_version: 1, name: "x", bpm: 120.0,
        tracks: [(id: 1, name: "t",
            source: Instrument((id: 1, plugin_id: "x", state: Some("AAEC"))))],
    )"#;
    let song = Song::from_ron(text).unwrap();
    assert_eq!(slot(&song).state.as_deref(), Some(&[0u8, 1, 2][..]));
    assert_eq!(slot(&song).state_problem(), None);
    assert_eq!(song.format_version, FORMAT_VERSION, "upgraded on load");
}

#[test]
fn older_songs_and_the_documented_examples_load_unchanged() {
    // The example predates the master bus, note lanes, sidechains and remembered exports: its
    // lane still means a plugin parameter.
    let song = Song::from_ron(EXAMPLE).unwrap();
    assert_eq!(song.master, Master::default());
    assert!(song.master.is_unused());
    assert!(song.tempo_changes.is_empty());
    let pattern = &song.tracks[0].patterns[0];
    assert!(pattern.note_lanes.is_empty());
    assert_eq!(
        pattern.automation[0].target,
        ParamTarget {
            slot: SlotId(2),
            param_id: 3165055
        }
    );
    // Saved again, it gains none of them, nor slot labels.
    let text = song.to_ron().unwrap();
    for field in [
        "master",
        "note_lanes",
        "sidechain",
        "label",
        "last_export",
        "layer",
        "output",
        "sends",
        "plays",
    ] {
        assert!(!text.contains(field), "{field} in {text}");
    }
    assert_eq!(Song::from_ron(&text).unwrap(), song);

    // The format page shows this example.
    let doc = include_str!("../../../docs/host-engine/song-format.html");
    let open = r#"<pre><code class="language-ron">"#;
    let start = doc.find(open).expect("a RON block") + open.len();
    let end = start + doc[start..].find("</code></pre>").unwrap();
    let shown = Song::from_ron(&unescape_html(&doc[start..end]));
    assert_eq!(shown.expect("the documented example parses"), song);

    // The ducking example's sidechains.
    let text = include_str!("../../../examples/ducking-example.ron");
    let song = Song::from_ron(text).unwrap();
    let kick = song.tracks.iter().find(|t| t.name == "Kick").unwrap().id;
    let listeners = song.listeners(kick);
    assert_eq!(
        listeners.len(),
        2,
        "the bass's ducker and the pad's compressor"
    );
    assert_eq!(song.render_order()[0], kick, "the kick renders first");

    // Every example song loads with its plugin states whole.
    let examples = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples");
    let mut loaded = 0;
    for entry in std::fs::read_dir(examples).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|extension| extension == "ron") {
            let song = Song::from_ron(&std::fs::read_to_string(&path).unwrap())
                .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            for slot in song.all_slots() {
                assert_eq!(slot.state_problem(), None, "{}", path.display());
            }
            loaded += 1;
        }
    }
    assert!(loaded >= 6, "{loaded} example songs");
}

#[test]
fn tempo_changes_labels_the_master_note_lanes_sidechains_and_last_export_round_trip() {
    let mut song = Song::from_ron(EXAMPLE).unwrap();
    song.tempo_changes = [(768, 60.0), (1152, 137.5)]
        .map(|(tick, bpm)| TempoChange { tick, bpm })
        .to_vec();
    song.slot_mut(SlotId(2)).unwrap().label = Some("Reverb “Cathedral”".into());

    // Master slots take ids beside the tracks' and are found as plugin slots, not track slots.
    let id = song.new_slot_id();
    assert_eq!(id, SlotId(3));
    let mut reverb = PluginSlot::new(id, "tumeric.reverb");
    reverb.label = Some("Hall".into());
    reverb.sidechain = Some(Sidechain::post_fader(TrackId(1)));
    song.master.effects.push(reverb);
    song.master.volume_db = -3.0;
    let ducker = PluginSlot {
        sidechain: Some(Sidechain::new(TrackId(1))),
        ..PluginSlot::new(song.new_slot_id(), "tumeric.ducker")
    };
    assert_eq!(ducker.id, SlotId(4), "master slots count");
    song.master.effects.push(ducker);
    assert_eq!(song.plugin_slot(id).unwrap().plugin_id, "tumeric.reverb");
    assert!(song.slot(id).is_none(), "not in a track");
    song.plugin_slot_mut(id).unwrap().bypass = true;
    assert!(song.slot_mut(id).is_none(), "track slots only");
    assert_eq!(song.all_slots().count(), 4);

    let pattern = &mut song.tracks[0].patterns[0];
    pattern.note_lane_mut(NoteTarget::Velocity).points = vec![AutomationPoint {
        tick: 0,
        value: 1.25,
        curve: Curve::Linear,
    }];
    pattern.note_lane_mut(NoteTarget::Timing).points = vec![AutomationPoint {
        tick: 96,
        value: -12.5,
        curve: Curve::Step,
    }];
    song.last_export = Some(LastExport {
        path: "/game/music/scale.mp3".into(),
        format: ExportedFormat::Mp3 { vbr: 2 },
        sample_rate: 44_100,
        looping: ExportedLoop::IntroAndLoop,
        layers: true,
    });
    song.tracks[0].layer = Some("drums_2".into());
    for id in [5, 6] {
        let track = Track::new(TrackId(id), format!("Bus {id}"), Source::None);
        song.tracks.push(track);
    }
    song.tracks[0].output = Some(TrackId(5));
    song.tracks[0].sends.push(AuxSend {
        track: TrackId(6),
        level_db: -6.5,
    });
    song.track_mut(TrackId(6)).unwrap().plays.push(TrackId(1));
    let text = song.to_ron().unwrap();
    for expected in [
        "tempo_changes: [",
        "label: Some(\"Reverb “Cathedral”\")",
        "master: (",
        "target: Velocity",
        "target: Timing",
        "format: Mp3(",
        "looping: IntroAndLoop",
        "layers: true",
        "layer: Some(\"drums_2\")",
        "output: Some(5)",
        "level_db: -6.5",
        "plays: [",
    ] {
        assert!(text.contains(expected), "no {expected} in {text}");
    }
    // A sidechain's tap is written only after the fader.
    assert_eq!(text.matches("sidechain").count(), 2, "{text}");
    assert_eq!(text.matches("tap").count(), 1, "{text}");
    assert_eq!(Song::from_ron(&text).unwrap(), song);

    // As a person would write them, a sidechain as the older bare track id.
    let written = EXAMPLE.replace(
        "    arrangement: [",
        "    master: (effects: [(id: 7, plugin_id: \"tumeric.test.echo\", sidechain: Some(1))], volume_db: -6.0),\n    arrangement: [",
    );
    let written = written.replace(
        "                    automation: [",
        "                    note_lanes: [(target: Timing, points: [(tick: 0, value: 8.0)])],\n                    automation: [",
    );
    let song = Song::from_ron(&written).unwrap();
    assert_eq!(song.master.effects[0].id, SlotId(7));
    assert_eq!(
        song.master.effects[0].sidechain,
        Some(Sidechain::new(TrackId(1)))
    );
    assert_eq!(song.master.volume_db, -6.0);
    let lane = song.tracks[0].patterns[0]
        .note_lane(NoteTarget::Timing)
        .unwrap();
    assert_eq!(lane.points[0].value, 8.0);
}

/// Undoes the escaping text inside a `<pre>` block may need.
fn unescape_html(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

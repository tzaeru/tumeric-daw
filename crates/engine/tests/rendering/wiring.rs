//! Cables between tracks: sound into a shared bus and by sends, in step whatever the plugins
//! on the way take; one track's notes on others' instruments; and what mutes, solos and
//! layers let through.

use crate::common::*;
use engine::offline::render_song;
use host::fixture::LATE_ID;
use song::*;

fn tone(id: u32, hz: f32) -> Track {
    signal_track(id, SignalKind::Sine { hz }, 0.25, SignalGate::Always)
}

fn bus(id: u32) -> Track {
    Track::new(TrackId(id), format!("bus {id}"), Source::None)
}

/// The levels of `tones` in the left channel, after the first tenth of a second.
fn levels(song: &Song, tones: [f32; 3]) -> [f32; 3] {
    let mut session = session();
    let report = session.handle().sync(song).unwrap();
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    session.render(14_400);
    let spectrum = analysis::spectrum(&session.output().left[4_800..], RATE as f32);
    tones.map(|hz| spectrum.magnitude_at(hz))
}

#[test]
fn tracks_share_the_effects_of_a_bus_and_sends_add_copies() {
    const TONES: [f32; 3] = [500.0, 1000.0, 2000.0];
    let assert_levels = |song: &Song, wanted: [f32; 3], what: &str| {
        for (level, wanted) in levels(song, TONES).into_iter().zip(wanted) {
            assert_near(level, wanted, 0.01, what);
        }
    };
    // Two tones go into a bus that halves them; the third goes straight to the master, with a
    // copy at -6 dB for the bus. The bus comes first in the song: it still renders last.
    let mut shared = bus(1);
    shared.effects.push(gain_slot(10));
    shared.volume_db = -6.0206;
    let mut tones = [2, 3, 4].map(|id| tone(id, TONES[id as usize - 2]));
    tones[0].output = Some(TrackId(1));
    tones[1].output = Some(TrackId(1));
    tones[2].sends.push(AuxSend {
        track: TrackId(1),
        level_db: -6.0206,
    });
    let mut song = song_with([vec![shared], tones.to_vec()].concat(), 0);
    song.validate().unwrap();
    let bus_gain = levels(&song, TONES)[0] / 0.25;
    assert!(
        bus_gain > 0.05 && bus_gain < 0.9,
        "the bus's own: {bus_gain}"
    );
    let straight = 0.25;
    let (wet, sent) = (straight * bus_gain, straight * bus_gain * 0.5);
    assert_levels(&song, [wet, wet, straight + sent], "all of it");

    // A soloed track is heard through its bus, alone; a soloed bus with all that feeds it.
    song.tracks[1].solo = true;
    assert_levels(&song, [wet, 0.0, 0.0], "one tone soloed");
    song.tracks[1].solo = false;
    song.tracks[0].solo = true;
    assert_levels(&song, [wet, wet, sent], "the bus soloed");
    song.tracks[0].solo = false;
    song.tracks[3].mute = true;
    assert_levels(&song, [wet, wet, 0.0], "the sending track muted");
    song.tracks[3].mute = false;

    // Layers take their sound through the bus, which is in none itself.
    song.tracks[1].layer = Some("low".into());
    assert_eq!(song.layers(), ["main", "low"]);
    assert_levels(&song.only_layer("low"), [wet, 0.0, 0.0], "the low layer");
    let main = [0.0, wet, straight + sent];
    assert_levels(&song.only_layer("main"), main, "the main layer");

    // Loops are refused.
    assert!(!song.can_feed(TrackId(1), TrackId(2)));
    song.tracks[0].output = Some(TrackId(2));
    assert!(song.validate().is_err());
    song.unplug(TrackId(2));
    song.validate().unwrap();
}

#[test]
fn sounds_that_meet_in_a_bus_are_in_step() {
    let late = |id: u32, samples: f64| PluginSlot {
        state: Some(state_with(LATE_ID, "Delay", samples)),
        ..PluginSlot::new(SlotId(id), LATE_ID)
    };
    // The same note four times: on time, through a slow effect, on the bus itself, and past it.
    let note_track = |id: u32| with_pattern(instrument_track(id, id), 96, vec![note(4, 48, 69)]);
    let mut own = note_track(3);
    own.effects.push(late(13, 50.0));
    let mut slow = note_track(2);
    slow.effects.push(late(12, 300.0));
    let (mut on_time, past) = (note_track(1), note_track(4));
    on_time.output = Some(TrackId(3));
    slow.output = Some(TrackId(3));
    let song = song_with(vec![on_time, slow, own, past.clone()], 0);
    let together = render_song(&song, &render_options()).unwrap();
    let one = render_song(&song_with(vec![past], 0), &render_options()).unwrap();
    // In step, they are one note, four times as loud.
    let error = (one.left.iter().zip(&together.left))
        .map(|(one, four)| (4.0 * one - four).abs())
        .fold(0.0, f32::max);
    assert!(peak(&one.left) > 0.05 && error < 1e-4, "off by {error}");
}

#[test]
fn notes_play_the_instruments_of_other_tracks() {
    // Two tracks of notes for one instrument, which has none of its own.
    let part = |id: u32, notes: Vec<Note>| {
        let mut track = with_pattern(bus(id), 384, notes);
        track.plays.push(TrackId(3));
        track
    };
    let low = part(1, vec![note(0, 384, 57)]);
    let high = part(2, vec![note(0, 384, 81)]);
    let mut song = song_with(vec![low, high, instrument_track(3, 3)], 0);
    song.validate().unwrap();
    let played = |song: &Song| {
        let heard = render_song(song, &render_options()).unwrap();
        let spectrum = analysis::spectrum(&heard.left[4_800..24_000], RATE as f32);
        [220.0, 880.0].map(|hz| spectrum.magnitude_at(hz) > 0.02)
    };
    assert_eq!(played(&song), [true, true]);
    song.tracks[0].solo = true;
    assert_eq!(played(&song), [true, false], "one part soloed");
    song.tracks[0].solo = false;
    song.tracks[2].solo = true;
    assert_eq!(played(&song), [true, true], "the instrument soloed");
    song.tracks[0].mute = true;
    assert_eq!(played(&song), [false, true], "one part muted");
    song.tracks[2].solo = false;
    song.tracks[0].mute = false;
    song.tracks[2].layer = Some("lead".into());
    assert_eq!(song.layers(), ["lead"]);
    assert_eq!(played(&song.only_layer("lead")), [true, true]);

    // Keys played live go along, and end when the cable is pulled while they are held.
    let mut session = session();
    session.handle().sync(&song).unwrap();
    session.handle().note_on(TrackId(1), 69, 1.0).unwrap();
    session.render(4_800);
    assert!(peak(&session.output().left) > 0.02);
    song.tracks[0].plays.clear();
    session.handle().sync(&song).unwrap();
    session.render(48_000);
    assert!(peak(&session.output().left[48_000..]) < 1e-4);
}

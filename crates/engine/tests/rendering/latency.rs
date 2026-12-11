//! Plugin delay compensation: tracks whose plugins take different times reach the mix
//! together, sidechains hear their key in step with the sound they shape, renders start on
//! the music's first frame, and the plan follows bypasses.

use crate::common::*;
use engine::offline::{LoopExport, render_export, render_song};
use host::fixture::{KEY_ID, LATE_ID};
use song::*;

/// Where the note of every track starts: tick 4.
const NOTE_AT: usize = 4 * SAMPLES_PER_TICK;

/// The fixture effect that is `samples` late and says so.
fn late_slot(id: u32, samples: usize) -> PluginSlot {
    PluginSlot {
        state: Some(state_with(LATE_ID, "Delay", samples as f64)),
        ..PluginSlot::new(SlotId(id), LATE_ID)
    }
}

/// The fixture effect that adds what its sidechain hears on `track` to its input.
fn key_slot(id: u32, track: u32) -> PluginSlot {
    PluginSlot {
        sidechain: Some(Sidechain::new(TrackId(track))),
        ..PluginSlot::new(SlotId(id), KEY_ID)
    }
}

fn silent_track(id: u32) -> Track {
    Track::new(TrackId(id), format!("listener {id}"), Source::None)
}

/// A sine with one note at [`NOTE_AT`].
fn note_track(id: u32, slot: u32) -> Track {
    with_pattern(instrument_track(id, slot), 96, vec![note(4, 48, 69)])
}

/// The first frame that is not silent.
fn onset(signal: &[f32]) -> usize {
    signal.iter().position(|s| s.abs() > 1e-4).expect("a sound")
}

/// `song` with only `track` heard.
fn solo(song: &Song, track: u32) -> Song {
    let mut song = song.clone();
    for other in &mut song.tracks {
        other.solo = other.id == TrackId(track);
    }
    song
}

#[test]
fn tracks_reach_the_mix_together_and_renders_start_on_the_first_frame() {
    // The same note on three tracks: on time, 100 and 700 samples late.
    let mut slow = note_track(2, 2);
    slow.effects.push(late_slot(12, 100));
    let mut slowest = note_track(3, 3);
    slowest.effects.push(late_slot(13, 300));
    slowest.effects.push(late_slot(14, 400));
    let mut song = song_with(vec![note_track(1, 1), slow, slowest], 0);
    song.loop_region = Some(LoopRegion { start: 0, end: 96 });

    // The sine starts at zero, so its first audible frame is the one after the note's.
    for track in 1..=3 {
        let heard = render_song(&solo(&song, track), &render_options()).unwrap();
        assert_eq!(onset(&heard.left), NOTE_AT + 1, "track {track} in a song");
        let options = render_options();
        let looped = render_export(&solo(&song, track), &options, LoopExport::Loop).unwrap();
        assert_eq!(
            onset(&looped.audio.left),
            NOTE_AT + 1,
            "track {track} looped"
        );
    }

    // Played live, everything is as late as the slowest chain, and the handle says so.
    let mut session = session();
    session.handle().sync(&song).unwrap();
    assert_eq!(session.handle().output_latency(), 700);
    assert_eq!(session.handle().track_latency(TrackId(2)), 100);
    session.handle().play().unwrap();
    session.render(4_800);
    assert_eq!(onset(&session.output().left), NOTE_AT + 700 + 1);

    // A bypassed plugin passes its input on at once, so it counts for nothing.
    song.tracks[2].effects[1].bypass = true;
    session.handle().sync(&song).unwrap();
    assert_eq!(session.handle().output_latency(), 300);
    let heard = render_song(&solo(&song, 1), &render_options()).unwrap();
    assert_eq!(onset(&heard.left), NOTE_AT + 1, "after the bypass");
}

#[test]
fn sidechains_hear_their_key_in_step_with_their_input() {
    // The key: a note, 100 samples late.
    let mut key = note_track(1, 1);
    key.effects.push(late_slot(11, 100));
    // Its input is 300 late when the key is 100 late: the key waits.
    let mut after_a_slow_effect = silent_track(2);
    after_a_slow_effect.effects.push(late_slot(12, 300));
    after_a_slow_effect.effects.push(key_slot(13, 1));
    // Its input is on time when the key is 100 late: the input waits.
    let mut first_in_its_chain = silent_track(3);
    first_in_its_chain.effects.push(key_slot(14, 1));
    let mut song = song_with(vec![key, after_a_slow_effect, first_in_its_chain], 0);

    // Each listener passes the key on alone: it must land where the key track's own sound
    // does.
    for track in 1..=3 {
        let heard = render_song(&solo(&song, track), &render_options()).unwrap();
        assert_eq!(
            onset(&heard.left),
            NOTE_AT + 1,
            "the key through track {track}"
        );
    }

    // On the master bus, with every track muted: its input is as late as the latest track.
    for track in &mut song.tracks {
        track.mute = true;
    }
    song.master.effects.push(key_slot(20, 1));
    let heard = render_song(&song, &render_options()).unwrap();
    assert_eq!(
        onset(&heard.left),
        NOTE_AT + 1,
        "the key through the master"
    );
}

//! Musical time measured on rendered audio: tempo changes, loops, and edits while playing.

use crate::common::*;
use engine::offline::render_song;
use song::*;

/// A note on every beat for twelve beats: four beats at 120 bpm, then at 90 bpm from beat 6
/// and at 150 bpm from beat 10. Beats last 24 000, 32 000 and 19 200 samples at 48 kHz.
fn stepped_song() -> Song {
    let notes = (0..4).map(|beat| note(beat * 96, 48, 69)).collect();
    let mut song = song_with(vec![with_pattern(instrument_track(1, 1), 384, notes)], 0);
    song.arrangement[0].repeats = 3;
    song.tempo_changes = [(576, 90.0), (960, 150.0)]
        .map(|(tick, bpm)| TempoChange { tick, bpm })
        .to_vec();
    song
}

/// Where each beat's note starts, worked out by hand.
const BEAT_SAMPLES: [usize; 12] = [
    0, 24_000, 48_000, 72_000, 96_000, 120_000, 144_000, 176_000, 208_000, 240_000, 272_000,
    291_200,
];

/// Samples where a note starts. The fixture sine starts at phase 0, so a note's first sample
/// is silent and the next is not, after a stretch of silence.
fn onsets(signal: &[f32]) -> Vec<usize> {
    (1..signal.len())
        .filter(|&i| signal[i] != 0.0 && signal[i.saturating_sub(50)..i].iter().all(|s| *s == 0.0))
        .map(|i| i - 1)
        .collect()
}

#[test]
fn notes_start_on_the_samples_of_the_tempo_map_also_in_a_loop() {
    let song = stepped_song();
    let out = render_song(&song, &render_options()).unwrap();
    assert_eq!(onsets(&out.left), BEAT_SAMPLES);
    // The song ends on beat 12, 19 200 samples after the last note started, then the tail.
    let end = 291_200 + 19_200;
    assert!(
        (end..end + 6_000).contains(&out.frames()),
        "ends after the last clip at the last tempo: {} frames",
        out.frames()
    );
    assert_near(
        pitch(&out.left[176_001..176_001 + 10_000]),
        440.0,
        1.0,
        "pitch unchanged",
    );

    // A loop from beat 4 to 10: two beats at 120 bpm, four at 90, ending on the change to 150.
    // Every pass repeats the first pass's onsets.
    let mut looping = stepped_song();
    looping.loop_region = Some(LoopRegion {
        start: 384,
        end: 960,
    });
    let mut session = session();
    session.handle().sync(&looping).unwrap();
    session.handle().play().unwrap();
    let pass = 272_000 - 96_000;
    session.render(272_000 + 2 * pass);
    let found = onsets(&session.output().left);
    let looped: Vec<usize> = (0..2)
        .flat_map(|n| BEAT_SAMPLES[4..10].iter().map(move |s| s + pass * (n + 1)))
        .collect();
    assert_eq!(found[..10], BEAT_SAMPLES[..10]);
    assert_eq!(found[10..], looped);
}

#[test]
fn edits_while_playing_keep_notes_sounding_and_the_playhead_in_the_loop() {
    let track = with_pattern(instrument_track(1, 1), 384, vec![note(0, 384, 69)]);
    let mut song = song_with(vec![track], 0);
    let mut session = session();
    session.handle().sync(&song).unwrap();
    session.handle().play().unwrap();
    session.render(4800);
    song.tracks[0].volume_db = -6.0206;
    song.tracks[0].name = "renamed".into();
    session.handle().sync(&song).unwrap();
    session.render(4800);
    let out = &session.output().left;
    assert_near(peak(&out[..4800]), 0.5, 0.01, "before");
    assert_near(
        peak(&out[4800..4900]),
        0.25,
        0.01,
        "still sounding, at half level",
    );

    // Nor does dragging the tempo up, a block at a time.
    for step in 1..=10 {
        song.bpm = 120.0 + step as f64;
        session.handle().sync(&song).unwrap();
        let before = session.frames();
        session.render(1024);
        let block = &session.output().left[before..];
        assert!(
            peak(block) > 0.2,
            "the note still sounds after tempo step {step}"
        );
    }

    // Two and a half passes of a one-beat loop end half way through its beat.
    let notes = vec![note(0, 48, 69)];
    let mut song = song_with(vec![with_pattern(instrument_track(1, 1), 384, notes)], 0);
    song.arrangement[0].repeats = 4;
    song.loop_region = Some(LoopRegion { start: 0, end: 96 });
    let mut session = crate::common::session();
    session.handle().sync(&song).unwrap();
    session.handle().play().unwrap();
    session.render(5 * 48 * SAMPLES_PER_TICK);
    let playhead = session.handle().playhead();
    assert!(playhead.playing);
    assert_eq!(playhead.sample, (48 * SAMPLES_PER_TICK) as u64);
    assert_eq!(
        playhead.position,
        BarPosition {
            bar: 0,
            beat: 0,
            tick: 48
        }
    );

    // Shrinking the loop behind the playhead wraps into it.
    song.loop_region = Some(LoopRegion {
        start: 0,
        end: 1536,
    });
    session.handle().sync(&song).unwrap();
    session.handle().seek(1000).unwrap();
    session.render(4800);
    song.loop_region = Some(LoopRegion { start: 0, end: 384 });
    session.handle().sync(&song).unwrap();
    session.render(4800);
    let tick = session.handle().playhead().tick;
    assert!(tick < 384.0, "wrapped into the new loop, at tick {tick}");
    // A loop moved entirely before the playhead wraps too.
    song.loop_region = Some(LoopRegion {
        start: 384,
        end: 768,
    });
    session.handle().sync(&song).unwrap();
    session.handle().seek(1200).unwrap();
    session.render(4800);
    let tick = session.handle().playhead().tick;
    assert!(
        (384.0..768.0).contains(&tick),
        "inside the moved loop: {tick}"
    );
}

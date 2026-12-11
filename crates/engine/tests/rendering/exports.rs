//! Seamless loop exports: they keep their length and their joins, with and without an intro.

use crate::common::*;
use engine::offline::{Export, LoopExport, render_export, render_song};
use host::fixture::ECHO_ID;
use song::*;

/// The loop of an export, played twice: what the game hears around a wrap.
fn loop_twice(export: &Export) -> Vec<f32> {
    let points = export.looping.expect("a loop");
    let body = &export.audio.left[points.start as usize..points.end as usize];
    body.iter().chain(body).copied().collect()
}

/// The largest step of the continuous sine in [`song`].
const TONE_STEP: f32 = 0.2 * std::f32::consts::TAU * 440.0 / 48_000.0;

/// A continuous 440 Hz sine that never repeats on the loop's length, and a note through an
/// echo near the loop end. 137 bpm, so the loop is not a whole number of samples.
fn song() -> Song {
    let tone = signal_track(1, SignalKind::Sine { hz: 440.0 }, 0.2, SignalGate::Always);
    let mut synth = with_pattern(instrument_track(2, 2), 384, vec![note(336, 24, 81)]);
    synth.effects.push(PluginSlot::new(SlotId(3), ECHO_ID));
    let mut song = song_with(vec![tone, synth], 0);
    song.bpm = 137.0;
    song
}

#[test]
fn a_loop_lasts_its_rounded_duration_joins_itself_and_follows_its_intro() {
    let mut song = song();
    song.tracks.truncate(1);
    song.arrangement.clear();
    song.loop_region = Some(LoopRegion { start: 0, end: 384 });
    let export = render_export(&song, &render_options(), LoopExport::Loop).unwrap();
    let points = export.looping.unwrap();
    let timing = song.timing();
    let duration = timing.ticks_to_samples(384.0, RATE);
    assert!(duration.fract() > 0.1, "not whole: {duration}");
    assert_eq!(points.start, 0);
    assert_eq!(points.frames() as f64, duration.round());
    // One frame more: the loop end's copy of the loop's first frame.
    assert_eq!(export.audio.frames(), points.end as usize + 1);
    assert_eq!(export.audio.left[points.end as usize], export.audio.left[0]);

    // The free-running sine never repeats exactly, so the crossfade makes the join.
    let twice = loop_twice(&export);
    let length = points.frames() as usize;
    let normal = analysis::largest_step(&twice[..length]);
    assert!(normal <= TONE_STEP * 1.01, "{normal}");
    let join = (twice[length] - twice[length - 1]).abs();
    assert!(
        join <= normal * 1.01,
        "a step of {join} at the join, {normal} elsewhere"
    );

    // Two bars at 120 bpm: the first is an intro played once, the second loops.
    let mut song = self::song();
    song.bpm = 120.0;
    song.arrangement[0].repeats = 2;
    song.loop_region = Some(LoopRegion {
        start: 384,
        end: 768,
    });
    let export = render_export(&song, &render_options(), LoopExport::IntroAndLoop).unwrap();
    let points = export.looping.unwrap();
    assert_eq!((points.start, points.end), (96_000, 192_000));
    assert_eq!(export.audio.frames(), 192_001);

    // The intro is the song as it plays from the start, up to the last 20 ms.
    let plain = render_song(&song, &render_options()).unwrap();
    let fade = 960;
    let intro = points.start as usize - fade;
    assert_eq!(&export.audio.left[..intro], &plain.left[..intro]);
    // Only the tone sounds where the intro meets the loop and where the loop wraps: no step
    // larger than the tone's own.
    let left = &export.audio.left;
    let start = points.start as usize;
    assert!((left[start] - left[start - 1]).abs() <= TONE_STEP * 1.01);
    let twice = loop_twice(&export);
    let length = points.frames() as usize;
    assert!((twice[length] - twice[length - 1]).abs() <= TONE_STEP * 1.01);
}

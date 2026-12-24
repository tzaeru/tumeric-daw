//! What moves by itself: the notes on the filter, the motions, and Mutate.

use crate::common::*;
use acid_core::mutate::throw;
use acid_core::{FollowPatch, MotionPatch, Patch, Shape};
use analysis::{rms, spectrum};

/// Where the resonance stands.
fn brightness(signal: &[f32]) -> f32 {
    spectrum(signal, SR).peak_hz(300.0)
}

/// A motion belongs to the song's position: over eight bars it opens the filter, wherever
/// playback starts, and a bar sounds the same when the song comes back to it. The follow
/// settings move the filter by the key and the velocity.
#[test]
fn motions_keep_to_the_song_and_the_filter_follows_the_notes() {
    let mut patch = Patch::default();
    patch.filter.env_mod = 0.0;
    patch.filter.resonance = 1.0;
    patch.motions[0] = MotionPatch {
        shape: Shape::Up,
        cutoff_octaves: 3.0,
        ..MotionPatch::still(32.0)
    };
    let at = |beats: f64| brightness(&sixteenths(&patch, 40, beats, 1)[0]);
    let (first, middle, last) = (at(0.0), at(16.0), at(31.0));
    println!("{first} {middle} {last}");
    assert!(middle > 1.3 * first && last > 1.3 * middle);
    assert_eq!(first, at(32.0), "the next round is the same");
    let played = sixteenths(&patch, 40, 0.0, 65);
    let there = brightness(&played[64]);
    assert!((there / middle - 1.0).abs() < 0.1, "{there} {middle}");

    let note = |follow: FollowPatch, key: u8, velocity: f32| {
        let mut patch = Patch {
            follow,
            accent_velocity: 1.0,
            ..Patch::default()
        };
        patch.filter.env_mod = 0.0;
        let mut synth = synth_with(&patch);
        synth.note_on(key, velocity);
        let sound = render(&mut synth, 0.4);
        spectrum(&sound[4_800..], SR)
    };
    let still = FollowPatch::default();
    let velocity = FollowPatch {
        velocity_octaves: 3.0,
        ..still
    };
    assert!(note(velocity, 40, 0.95).centroid(1e4) > 1.2 * note(velocity, 40, 0.4).centroid(1e4));
    // Resonance by the key: against the same note without it, the band at the cutoff stands out
    // more on a high note and less on a low one.
    let resonance = FollowPatch {
        resonance: 0.3,
        ..still
    };
    for (key, up) in [(60, true), (36, false)] {
        let ring = |follow| note(follow, key, 0.8).energy_between(440.0, 560.0);
        assert_eq!(ring(resonance) > ring(still), up, "key {key}");
    }
}

/// Mutate throws the same dice on every pass of its loop and others with another seed; what it
/// throws is heard as accents, octaves and slides into the next note.
#[test]
fn mutate_repeats_its_loop_and_is_heard() {
    let mut patch = Patch::default();
    patch.mutate.accent = 0.4;
    patch.mutate.slide = 0.3;
    patch.mutate.octave = 0.3;
    patch.mutate.bars = 2;
    let throws = |patch: &Patch, from: usize| -> Vec<_> {
        (from..from + 32)
            .map(|step| throw(&patch.mutate, step as f64 / 4.0 + 0.02))
            .collect()
    };
    let first = throws(&patch, 0);
    assert_eq!(first, throws(&patch, 32));
    let mut other = patch;
    other.mutate.seed = 2;
    assert_ne!(first, throws(&other, 0));
    let chance = (0..1_000).map(|seed| {
        other.mutate.seed = seed;
        throws(&other, 0).iter().filter(|m| m.accent).count()
    });
    let chance = chance.sum::<usize>() as f32 / 32_000.0;
    assert!((chance - 0.4).abs() < 0.02, "{chance}");

    let sound = sixteenths(&patch, 40, 0.0, 32);
    let mut plain = patch;
    plain.mutate.accent = 0.0;
    plain.mutate.slide = 0.0;
    plain.mutate.octave = 0.0;
    let plain = sixteenths(&plain, 40, 0.0, 32);
    for (step, mutation) in first.iter().enumerate() {
        // The key is up in the step's second half: only a slide still sounds there.
        let tail = rms(&sound[step][4_320..]) / rms(&sound[step][..2_400]);
        assert_eq!(tail > 0.1, mutation.slide, "step {step}: tail {tail}");
        if *mutation == Default::default() && step > 0 && first[step - 1] == Default::default() {
            let ratio = rms(&sound[step]) / rms(&plain[step]);
            assert!((0.6..1.7).contains(&ratio), "step {step}: {ratio}");
        }
    }
}

//! What makes it a 303: the ladder's squelch, slides, accents, and a drive that keeps the bass.

use crate::common::*;
use acid_core::filter::{Coefficients, DiodeLadder, response_db};
use acid_core::{Patch, Waveform};
use analysis::{estimate_pitch, key_hz, peak, rms, spectrum, to_db};

/// The ladder measured with a quiet impulse is the curve the editor draws; at full resonance it
/// rings at the cutoff for long, but dies out: the original does not whistle by itself.
#[test]
fn the_ladder_follows_its_curve_and_stops_just_short_of_whistling() {
    let rate = 4.0 * SR;
    for (cutoff, resonance) in [(300.0, 0.0), (1_000.0, 0.5), (2_400.0, 0.9)] {
        let coefficients = Coefficients::new(cutoff, resonance, rate);
        let mut ladder = DiodeLadder::default();
        // Centred in the window, where the analysis' Hann window is flat.
        let len = rate as usize;
        let mut signal = vec![0.0; len];
        for (i, sample) in signal.iter_mut().enumerate().skip(len / 2) {
            let input = if i == len / 2 { 1e-3 } else { 0.0 };
            *sample = ladder.process(&coefficients, input);
        }
        let spectrum = spectrum(&signal, rate);
        // An impulse's magnitudes come out at 4 / len times the response.
        let scale = 1e-3 * 4.0 / len as f32;
        for hz in [100.0, 250.0, 1_000.0, 3_000.0] {
            let measured = to_db(spectrum.magnitudes[spectrum.bin_of(hz)] / scale);
            let drawn = response_db(cutoff, resonance, hz);
            assert!(
                (measured - drawn).abs() < 0.6,
                "{cutoff} {resonance} at {hz} Hz: {measured} dB, drawn {drawn}"
            );
        }
    }
    for cutoff in [600.0, 1_500.0, 4_000.0] {
        let coefficients = Coefficients::new(cutoff, 1.0, rate);
        let mut ladder = DiodeLadder::default();
        let mut ring = Vec::new();
        for i in 0..rate as usize {
            let input = if i == 0 { 1.0 } else { 0.0 };
            ring.push(ladder.process(&coefficients, input));
        }
        let early = &ring[..(rate * 20.0 / cutoff) as usize];
        let pitch =
            estimate_pitch(&early[early.len() / 4..], rate, cutoff / 2.0, cutoff * 2.0).unwrap();
        assert!(
            (pitch / cutoff).log2().abs() < 0.2,
            "{cutoff}: rings at {pitch}"
        );
        let (start, end) = (
            peak(&early[early.len() / 2..]),
            peak(&ring[ring.len() / 2..]),
        );
        assert!(
            start > 1e-4 && end < start * 0.1,
            "{cutoff}: {start} then {end}"
        );
    }
}

/// Notes are in tune on both waves; a note over a held one slides there in the time set and
/// starts no envelope, one after a gap jumps.
#[test]
fn notes_are_in_tune_and_only_overlapping_ones_slide() {
    for waveform in [Waveform::Saw, Waveform::Square] {
        let mut patch = Patch {
            waveform,
            slide_seconds: 0.2,
            ..Patch::default()
        };
        patch.filter.resonance = 0.0;
        patch.filter.env_mod = 0.0;
        let cents = |signal: &[f32], key: f32| {
            let hz = estimate_pitch(signal, SR, 50.0, 1_000.0).unwrap();
            1200.0 * (hz / key_hz(key)).log2()
        };
        let mut synth = synth_with(&patch);
        synth.note_on(45, 0.8);
        assert!(cents(&render(&mut synth, 0.3)[4_800..], 45.0).abs() < 5.0);
        synth.note_on(57, 0.8);
        let sliding = render(&mut synth, 0.06);
        let on_the_way = cents(&sliding[960..], 45.0);
        assert!((200.0..1_100.0).contains(&on_the_way), "{on_the_way}");
        synth.note_off(45);
        render(&mut synth, 0.2);
        assert!(cents(&render(&mut synth, 0.2), 57.0).abs() < 5.0);
        synth.note_off(57);
        render(&mut synth, 0.05);
        synth.note_on(45, 0.8);
        assert!(cents(&render(&mut synth, 0.1)[960..], 45.0).abs() < 15.0);
    }
}

/// An accented note is louder and brighter, and accents in a row climb.
#[test]
fn accents_are_louder_and_brighter_and_climb_in_a_row() {
    let mut patch = Patch {
        accent: 1.0,
        ..Patch::default()
    };
    patch.filter.cutoff_hz = 250.0;
    patch.filter.env_mod = 0.2;
    let hits = |velocity: f32| -> Vec<(f32, f32)> {
        let mut synth = synth_with(&patch);
        (0..3)
            .map(|_| {
                synth.note_on(40, velocity);
                let mut hit = render(&mut synth, 0.08);
                synth.note_off(40);
                hit.extend(render(&mut synth, 0.02));
                let bright = spectrum(&hit, SR).energy_between(1_000.0, 8_000.0).sqrt();
                (rms(&hit), bright)
            })
            .collect()
    };
    let (plain, accented) = (hits(0.8), hits(1.0));
    println!("plain {plain:?} accented {accented:?}");
    assert!(accented[0].0 > 1.25 * plain[0].0);
    assert!(accented[0].1 > 2.0 * plain[0].1);
    assert!(accented[2].1 > 1.1 * accented[0].1);
}

/// The drive fills in harmonics above the split and leaves the fundamental of a low note where
/// it was, at a level near the clean one's.
#[test]
fn drive_adds_harmonics_and_keeps_the_bass() {
    let sound = |amount: f32| {
        let mut patch = Patch::default();
        patch.filter.env_mod = 0.0;
        patch.drive.amount = amount;
        let mut synth = synth_with(&patch);
        synth.note_on(33, 0.8);
        render(&mut synth, 1.2)[9_600..].to_vec()
    };
    let (clean, driven) = (sound(0.0), sound(0.8));
    let (a, b) = (spectrum(&clean, SR), spectrum(&driven, SR));
    let fundamental = to_db(b.magnitude_at(55.0) / a.magnitude_at(55.0));
    let above = to_db(b.energy_between(1_500.0, 6_000.0) / a.energy_between(1_500.0, 6_000.0));
    let level = to_db(rms(&driven) / rms(&clean));
    println!(
        "fundamental {fundamental} dB, above {} dB, level {level} dB",
        above / 2.0
    );
    assert!(fundamental.abs() < 3.0);
    assert!(above / 2.0 > 12.0);
    assert!(level.abs() < 6.0);
}

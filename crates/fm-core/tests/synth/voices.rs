//! Voice handling, shared by every synth built on `fm_core::parts`: allocation and stealing,
//! mono, legato, glide and the pedal.

use crate::common::*;
use analysis::key_hz;
use fm_core::{MAX_VOICES, Patch, Synth, VoiceMode, Waveform};

const A3: u8 = 57; // 220 Hz

/// Instantaneous frequency from rising zero crossings: (time of the crossing, Hz of the period
/// that ends there).
fn frequency_track(signal: &[f32], sample_rate: f32) -> Vec<(f32, f32)> {
    let mut crossings = Vec::new();
    for i in 1..signal.len() {
        let (a, b) = (signal[i - 1], signal[i]);
        if a < 0.0 && b >= 0.0 {
            crossings.push((i - 1) as f32 + a / (a - b));
        }
    }
    crossings
        .windows(2)
        .map(|pair| (pair[1] / sample_rate, sample_rate / (pair[1] - pair[0])))
        .collect()
}

/// The tracked frequency nearest `seconds`.
fn hz_at(track: &[(f32, f32)], seconds: f32) -> f32 {
    track
        .iter()
        .min_by(|a, b| (a.0 - seconds).abs().total_cmp(&(b.0 - seconds).abs()))
        .unwrap()
        .1
}

/// A bare sine with a slow-ish attack, decay to a low sustain, so retriggers show.
fn mono_patch(mode: VoiceMode, glide: f32) -> Patch {
    let mut patch = sine_patch();
    patch.voice.mode = mode;
    patch.voice.glide = glide;
    patch.chains[0].carrier.envelope.attack = 0.01;
    patch.chains[0].carrier.envelope.decay = 0.2;
    patch.chains[0].carrier.envelope.sustain = 0.3;
    patch
}

#[test]
fn mono_legato_glide_and_the_pedal_follow_the_held_keys() {
    // Glide takes its set time, in semitones, on one voice.
    let mut synth = synth_with(&mono_patch(VoiceMode::Mono, 0.2), SR);
    synth.note_on(A3, 1.0);
    let mut take = render(&mut synth, 0.5);
    synth.note_on(69, 1.0);
    render_more(&mut synth, &mut take, 0.5);
    let track = frequency_track(&take.mono(), SR);
    assert_close(hz_at(&track, 0.45), 220.0, 0.5, "before");
    assert_close(
        hz_at(&track, 0.6),
        key_hz(63.0),
        4.0,
        "half way, in semitones",
    );
    assert_close(hz_at(&track, 0.75), 440.0, 0.5, "arrived");
    assert_eq!(synth.active_voices(), 1);

    // Legato keeps the envelopes; mono restarts them.
    let level_after_second_note = |mode| {
        let mut synth = synth_with(&mono_patch(mode, 0.0), SR);
        synth.note_on(A3, 1.0);
        let mut take = render(&mut synth, 0.6);
        synth.note_on(64, 1.0);
        render_more(&mut synth, &mut take, 0.2);
        let levels = envelope(&take.mono(), SR, 0.005);
        (levels[110], levels[122]) // before, and 10 ms after the second note
    };
    let (before, after) = level_after_second_note(VoiceMode::Legato);
    assert_close(before, 0.3, 0.01, "legato: sustaining");
    assert_close(after, 0.3, 0.01, "legato: no new attack");
    let (_, after) = level_after_second_note(VoiceMode::Mono);
    assert!(after > 0.8, "mono: a new attack, level {after}");

    // Mono plays the newest held key and returns to the others on release.
    let mut synth = synth_with(&mono_patch(VoiceMode::Legato, 0.0), SR);
    synth.note_on(A3, 1.0);
    synth.note_on(64, 1.0);
    synth.note_on(60, 1.0);
    let mut take = render(&mut synth, 0.3);
    synth.note_off(60);
    render_more(&mut synth, &mut take, 0.3);
    synth.note_off(64);
    render_more(&mut synth, &mut take, 0.3);
    let track = frequency_track(&take.mono(), SR);
    assert_close(hz_at(&track, 0.2), key_hz(60.0), 0.5, "the newest key");
    assert_close(
        hz_at(&track, 0.5),
        key_hz(64.0),
        0.5,
        "back to the next held key",
    );
    assert_close(hz_at(&track, 0.8), 220.0, 0.5, "back to the first");
    synth.note_off(A3);
    render(&mut synth, 0.2);
    assert_eq!(synth.active_voices(), 0);

    // The sustain pedal holds released notes, in poly and mono.
    for mode in [VoiceMode::Poly, VoiceMode::Mono] {
        let mut synth = synth_with(&mono_patch(mode, 0.0), SR);
        synth.sustain_pedal(true);
        synth.note_on(A3, 1.0);
        render(&mut synth, 0.1);
        synth.note_off(A3);
        let held = render(&mut synth, 0.3).mono();
        assert!(
            analysis::peak(&held[9_000..]) > 0.25,
            "{mode:?}: still sounding"
        );
        synth.sustain_pedal(false);
        render(&mut synth, 0.2);
        assert_eq!(
            synth.active_voices(),
            0,
            "{mode:?}: released with the pedal"
        );
    }
}

fn sounding(synth: &mut Synth, keys: &[u8]) -> Vec<bool> {
    let signal = render(synth, 1.2).mono();
    let spectrum = steady_spectrum(&signal, SR);
    keys.iter()
        .map(|&key| spectrum.magnitude_at(key_hz(key.into())) > 0.5)
        .collect()
}

#[test]
fn voices_are_reused_per_key_stolen_released_first_then_oldest_and_end_in_silence() {
    // Repeating a key reuses its voice.
    let mut synth = synth_with(&sine_patch(), SR);
    synth.note_on(60, 1.0);
    render(&mut synth, 0.05);
    synth.note_off(60);
    synth.note_on(60, 1.0);
    synth.note_on(60, 1.0);
    assert_eq!(synth.active_voices(), 1);
    synth.note_off(60);
    render(&mut synth, 0.5);
    assert_eq!(synth.active_voices(), 0);

    // Twenty-four notes on the init patch: sixteen voices, finite and bounded throughout.
    let mut synth = synth_with(&Patch::default(), SR);
    let keys: Vec<u8> = (40..64).collect();
    let mut take = render(&mut synth, 0.0);
    for &key in &keys {
        synth.note_on(key, 1.0);
        render_more(&mut synth, &mut take, 0.01);
    }
    assert_eq!(synth.active_voices(), MAX_VOICES);
    render_more(&mut synth, &mut take, 0.2);
    assert!(analysis::all_finite(&take.left) && analysis::all_finite(&take.right));
    assert!(analysis::peak(&take.left) < MAX_VOICES as f32);

    // The newest sixteen sound, each at its own pitch.
    let mut synth = synth_with(&sine_patch(), SR);
    for &key in &keys {
        synth.note_on(key, 1.0);
    }
    let present = sounding(&mut synth, &keys);
    let (stolen, kept) = present.split_at(keys.len() - MAX_VOICES);
    assert!(
        stolen.iter().all(|p| !p),
        "the oldest notes were stolen: {present:?}"
    );
    assert!(
        kept.iter().all(|p| *p),
        "the newest sixteen sound: {present:?}"
    );

    // With all voices busy, a released note gives up its voice before any held one.
    let mut patch = sine_patch();
    patch.chains[0].carrier.envelope.release = 5.0;
    let mut synth = synth_with(&patch, SR);
    let held: Vec<u8> = (50..66).collect();
    for &key in &held {
        synth.note_on(key, 1.0);
    }
    render(&mut synth, 0.05);
    synth.note_off(55);
    render(&mut synth, 0.05);
    synth.note_on(80, 1.0);
    let mut expected = held.clone();
    expected.retain(|&key| key != 55);
    expected.push(80);
    let present = sounding(&mut synth, &expected);
    assert!(present.iter().all(|p| *p), "{present:?}");
    assert!(
        !sounding(&mut synth, &[55])[0],
        "the released note gave up its voice"
    );

    // Released, every voice ends and the output is exact zeros, even through boosted EQs.
    let mut patch = Patch::default();
    patch.chains[1].enabled = true;
    patch.chains[1].carrier.waveform = Waveform::Noise;
    patch.mixer.channels[0].eq.low_db = 12.0;
    patch.mixer.channels[0].eq.mid_db = 12.0;
    patch.mixer.channels[0].eq.mid_hz = 100.0;
    patch.mixer.channels[1].eq.high_db = -12.0;
    let mut synth = synth_with(&patch, SR);
    for key in [36, 60, 64, 67, 96] {
        synth.note_on(key, 0.8);
    }
    let mut take = render(&mut synth, 0.5);
    assert!(analysis::rms(&take.left) > 0.01, "it played");
    synth.release_all();
    render_more(&mut synth, &mut take, 2.0);
    assert_eq!(synth.active_voices(), 0);
    let last_second = take.left.len() - SR as usize;
    assert!(take.left[last_second..].iter().all(|s| *s == 0.0));
    assert!(take.right[last_second..].iter().all(|s| *s == 0.0));
}

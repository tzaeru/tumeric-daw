//! Tumeric Voice, measured: a voice that stays on one pitch is put on the notes of a melody on
//! the sidechain and on the notes of a key, and the sidechain's sound speaks with its vowel.

use std::f32::consts::TAU;

use analysis::{estimate_pitch, rms, spectrum, to_db};
use fx_core::effect::StereoEffect;
use fx_core::svf::{Svf, SvfCoefficients};
use fx_core::voice::{Scale, TuneTo, Voice, VoiceSettings, hz_key, key_hz};

use crate::signals::*;

/// The resonances of a rough "ah" and their weights.
const AH: [(f32, f32); 3] = [(700.0, 1.0), (1_200.0, 0.6), (2_600.0, 0.35)];
const NOTE_SECONDS: f32 = 0.4;

/// A sung "ah" on `key`: one pulse per cycle ringing through the [`AH`] resonances.
fn sung(key: f32, seconds: f32) -> Vec<f32> {
    let frames = (seconds * RATE) as usize;
    let step = key_hz(key) / RATE;
    let mut phase = 0.0;
    let mut pulses = vec![0.0f32; frames];
    for i in 1..frames {
        phase += step;
        if phase >= 1.0 {
            phase -= 1.0;
            let ago = phase / step;
            pulses[i - 1] += ago;
            pulses[i] += 1.0 - ago;
        }
    }
    let mut voice = vec![0.0f32; frames];
    for (hz, weight) in AH {
        let coefficients = SvfCoefficients::new(hz, hz / 250.0, RATE);
        let mut filter = Svf::default();
        for (out, &pulse) in voice.iter_mut().zip(&pulses) {
            *out += weight * coefficients.k * filter.process(pulse, &coefficients).band;
        }
    }
    let loudest = voice.iter().fold(1e-9f32, |peak, x| peak.max(x.abs()));
    voice.iter().map(|x| 0.5 * x / loudest).collect()
}

/// A sawtooth playing `keys` one after another, [`NOTE_SECONDS`] each.
fn saw_melody(keys: &[f32]) -> Vec<f32> {
    let note = (NOTE_SECONDS * RATE) as usize;
    let mut melody = Vec::with_capacity(keys.len() * note);
    for &key in keys {
        let hz = key_hz(key);
        let harmonics = (6_000.0 / hz) as usize;
        melody.extend((0..note).map(|i| {
            let t = i as f32 / RATE;
            let saw: f32 = (1..=harmonics)
                .map(|h| (TAU * hz * h as f32 * t).sin() / h as f32)
                .sum();
            0.2 * saw
        }));
    }
    melody
}

/// Every moment lands on the note at once: the hard sound of pop vocal tuning.
fn hard(tune_to: TuneTo) -> VoiceSettings {
    VoiceSettings {
        tune_to,
        notes: 1,
        amount: 1.0,
        reach: 12.0,
        attack_ms: 0.0,
        smooth_ms: 0.0,
        ..VoiceSettings::default()
    }
}

/// `voice` through Tumeric Voice with `key` on its sidechain: the left output, with the
/// latency taken off its front.
fn through(settings: &VoiceSettings, voice: &[f32], key: &[f32]) -> Vec<f32> {
    let mut effect = Voice::new(RATE);
    let latency = effect.latency_samples() as usize;
    let mut input = voice.to_vec();
    input.resize(voice.len() + latency, 0.0);
    let mut key = key.to_vec();
    key.resize(input.len(), 0.0);
    let [left, _] = run_keyed(&mut effect, settings, &input, &key);
    left[latency..].to_vec()
}

/// The key number `signal` is on over the second half of note `index`.
fn key_of_note(signal: &[f32], index: usize) -> f32 {
    let note = (NOTE_SECONDS * RATE) as usize;
    let steady = &signal[index * note + note / 2..(index + 1) * note];
    hz_key(estimate_pitch(steady, RATE, 70.0, 700.0).expect("a pitch"))
}

/// How bright the second half of note `index` is: the centre of its spectrum up to 4 kHz.
fn brightness(signal: &[f32], index: usize) -> f32 {
    let note = (NOTE_SECONDS * RATE) as usize;
    spectrum(&signal[index * note + note / 2..(index + 1) * note], RATE).centroid(4_000.0)
}

#[test]
fn a_voice_on_one_pitch_sings_the_sidechains_melody_or_a_key_and_speaks_as_the_sidechain() {
    // A melody that leaves the voice's own pitch by more than half an octave at its top: the
    // voice goes with the melody's line there instead of dropping to the nearer octave. The
    // sidechain plays it an octave higher; the voice sings it in its own octave.
    const OWN_KEY: f32 = 54.3;
    let line = [55.0, 57.0, 59.0, 60.0, 62.0, 60.0, 59.0, 57.0, 55.0, 52.0];
    let voice = sung(OWN_KEY, line.len() as f32 * NOTE_SECONDS);
    let guide = saw_melody(&line.map(|key| key + 12.0));
    let melody = through(&hard(TuneTo::Sidechain), &voice, &guide);
    for (index, &key) in line.iter().enumerate() {
        let sung = key_of_note(&melody, index);
        assert!((sung - key).abs() < 0.1, "note {index}: {sung}, not {key}");
    }
    // The vowel stays where it was while the pitch goes up almost a fifth and a half.
    let top = 4;
    let moved = brightness(&melody, top) / brightness(&voice, top);
    assert!((0.85..1.15).contains(&moved), "the vowel moved by {moved}");

    // Without a sidechain: the nearest semitone, and the nearest note of a key.
    let between = sung(55.4, 2.0 * NOTE_SECONDS);
    let semitone = key_of_note(&through(&hard(TuneTo::Semitones), &between, &[]), 1);
    assert!((semitone - 55.0).abs() < 0.1, "{semitone}");
    let in_d_pentatonic = VoiceSettings {
        key: 2,
        scale: Scale::MajorPentatonic,
        ..hard(TuneTo::Scale)
    };
    let scale = key_of_note(&through(&in_d_pentatonic, &between, &[]), 1);
    assert!((scale - 54.0).abs() < 0.1, "G is not in the scale: {scale}");

    // As a vocoder the output is the sidechain's note, with the voice's vowel and loudness.
    let vocoder = VoiceSettings {
        amount: 0.0,
        vocode: 1.0,
        ..VoiceSettings::default()
    };
    let carrier = saw_melody(&[45.0, 45.0]);
    let said = sung(OWN_KEY, 2.0 * NOTE_SECONDS);
    let spoken = through(&vocoder, &said, &carrier);
    let pitch = key_of_note(&spoken, 1);
    assert!(
        (pitch - 45.0).abs() < 0.1,
        "the carrier's note is 45: {pitch}"
    );
    let note = (NOTE_SECONDS * RATE) as usize;
    // An "ah" is far brighter than a low sawtooth, and so is the sawtooth saying it.
    let bright = |signal: &[f32]| spectrum(&signal[note..], RATE).centroid(4_000.0);
    let (carried, heard) = (
        bright(&carrier) / bright(&said),
        bright(&spoken) / bright(&said),
    );
    assert!(
        carried < 0.5 && (0.8..1.25).contains(&heard),
        "{carried}, {heard}"
    );
    let level = to_db(rms(&spoken[note..]) / rms(&said[note..]));
    assert!(level.abs() < 6.0, "{level} dB from the voice");
    // With nothing on the sidechain a vocoder has nothing to speak with.
    let silent = through(&vocoder, &said, &[]);
    assert!(rms(&silent[note..]) < 1e-4, "{}", rms(&silent[note..]));
}

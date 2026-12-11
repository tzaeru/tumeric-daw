//! Decoding the supported formats.

use std::path::{Path, PathBuf};

use sampler_core::{Frames, decode_file};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn channel(frames: &Frames, index: usize) -> Vec<f32> {
    (0..frames.len() as i64)
        .map(|i| frames.at(i)[index])
        .collect()
}

fn pitch(samples: &[f32], rate: u32) -> f32 {
    analysis::estimate_pitch(samples, rate as f32, 100.0, 1000.0).expect("a clear pitch")
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sampler-core-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// WAV, AIFF and FLAC files from other tools, and Ogg Vorbis and MP3 from our encoders, each at
/// its own rate and pitch. Mono stays mono (half the memory), and the compressed formats are
/// gapless: the encoder's delay and padding are trimmed.
#[test]
fn every_format_decodes_at_its_own_rate_and_pitch() {
    // (file, rate, left pitch, right pitch); a tenth of a second each.
    for (name, rate, left_hz, right_hz) in [
        ("tone.wav", 22_050, 440.0, 440.0),
        ("tone.aiff", 22_050, 440.0, 440.0),
        ("stereo.flac", 16_000, 440.0, 660.0),
    ] {
        let data = decode_file(&fixture(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(data.sample_rate, rate, "{name}");
        assert!(
            (data.seconds() - 0.1).abs() < 0.01,
            "{name}: {} s",
            data.seconds()
        );
        assert_eq!(
            matches!(data.frames, Frames::Mono(_)),
            left_hz == right_hz,
            "{name}: mono stays mono"
        );
        let left = channel(&data.frames, 0);
        let right = channel(&data.frames, 1);
        assert!((pitch(&left, rate) - left_hz).abs() < 3.0, "{name} left");
        assert!((pitch(&right, rate) - right_hz).abs() < 3.0, "{name} right");
        let level = analysis::rms(&left);
        assert!(level > 0.05 && level < 1.0, "{name}: level {level}");
        assert!(!data.peaks.buckets.is_empty());
    }

    use audio_encode::{Stereo, encode_mp3, encode_vorbis};
    // A second and a half: 440 Hz on the left, 660 Hz on the right.
    let (rate, frames) = (44_100, 66_150);
    let left = analysis::sine(440.0, 0.5, frames, rate as f32);
    let right = analysis::sine(660.0, 0.25, frames, rate as f32);
    let audio = Stereo::new(&left, &right);
    let (none, never) = ((Stereo::EMPTY, Stereo::EMPTY), &|| false);
    let files = [
        (
            "tone.ogg",
            encode_vorbis(rate, audio, 6.0, &[], never).unwrap(),
        ),
        ("tone.mp3", encode_mp3(rate, audio, 2, none, never).unwrap()),
    ];
    let dir = temp_dir("compressed");
    for (name, bytes) in files {
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        assert!(sampler_core::is_audio_file(&path));
        let data = decode_file(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(data.sample_rate, rate, "{name}");
        assert_eq!(data.frames.len(), frames, "{name}: gapless");
        let middle = 4_410..frames - 4_410;
        let decoded_left = &channel(&data.frames, 0)[middle.clone()];
        let decoded_right = &channel(&data.frames, 1)[middle.clone()];
        assert!(
            (pitch(decoded_left, rate) - 440.0).abs() < 1.0,
            "{name} left"
        );
        assert!(
            (pitch(decoded_right, rate) - 660.0).abs() < 1.0,
            "{name} right"
        );
        for (decoded, original) in [(decoded_left, &left), (decoded_right, &right)] {
            let change = analysis::rms(decoded) / analysis::rms(&original[middle.clone()]);
            assert!(analysis::to_db(change).abs() < 0.2, "{name}: level");
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

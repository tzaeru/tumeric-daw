//! Runs the `mm-render` binary against the test-plugins fixture and checks the files it writes.

use host::fixture::test_plugins;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn mm_render(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mm-render"))
        .args(args)
        .output()
        .unwrap()
}

fn succeed(args: &[&str]) -> String {
    let output = mm_render(args);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "mm-render {args:?} failed:\n{stderr}"
    );
    String::from_utf8(output.stdout).unwrap()
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mm-render-tests-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(name)
}

/// Left channel and sample rate of a WAV written by mm-render.
fn read_left(path: &Path) -> (Vec<f32>, f32) {
    let mut reader = hound::WavReader::open(path).unwrap();
    let rate = reader.spec().sample_rate as f32;
    assert_eq!(reader.spec().channels, 2);
    let samples: Vec<f32> = reader.samples::<f32>().map(Result::unwrap).collect();
    (samples.iter().step_by(2).copied().collect(), rate)
}

/// The fixture has two effects, so effect renders name one.
const GAIN: &str = host::fixture::GAIN_ID;

fn bundle() -> String {
    test_plugins().display().to_string()
}

#[test]
fn note_and_effect_render_a_plugin_with_parameters_set_by_text() {
    let wav = scratch("note.wav");
    let summary = succeed(&[
        "note",
        &bundle(),
        "--key",
        "57",
        "--velocity",
        "1",
        "--seconds",
        "0.5",
        "--set",
        "level=0.25",
        "--set",
        "Transpose=+12 st",
        "-o",
        wav.to_str().unwrap(),
    ]);
    assert!(summary.contains("pitch 440.0 Hz"), "{summary}");
    let (left, rate) = read_left(&wav);
    let held = (0.5 * rate) as usize;
    assert!((analysis::peak(&left[..held]) - 0.25).abs() < 0.01);
    assert!(
        left[held..].iter().all(|s| *s == 0.0),
        "the note ends on time"
    );
    assert!(left.len() > held, "a short silent tail is kept");

    // An effect processes each kind of test input.
    let wav = scratch("effect.wav");
    let path = wav.to_str().unwrap();
    succeed(&[
        "effect",
        &bundle(),
        "--plugin-id",
        GAIN,
        "--input",
        "sine:1000",
        "--amplitude",
        "0.4",
        "--seconds",
        "0.25",
        "--set",
        "gain=0.5",
        "--no-tail",
        "-o",
        path,
    ]);
    let (left, rate) = read_left(&wav);
    assert_eq!(left.len(), (0.25 * rate) as usize);
    assert!((analysis::peak(&left) - 0.8).abs() < 0.01, "2x gain");
    let spectrum = analysis::spectrum(&left, rate);
    assert!((spectrum.peak_hz(20.0) - 1000.0).abs() < 5.0);

    for input in ["sweep:100:5000", "noise", "impulse:8"] {
        succeed(&[
            "effect",
            &bundle(),
            "--plugin-id",
            GAIN,
            "--input",
            input,
            "--seconds",
            "0.25",
            "-o",
            path,
        ]);
        let (left, _) = read_left(&wav);
        assert!(analysis::peak(&left) > 0.1, "{input} produced sound");
    }
    let wav_input = scratch("input.wav");
    succeed(&[
        "note",
        &bundle(),
        "--seconds",
        "0.2",
        "--no-tail",
        "-o",
        wav_input.to_str().unwrap(),
    ]);
    succeed(&[
        "effect",
        &bundle(),
        "--plugin-id",
        GAIN,
        "--input",
        wav_input.to_str().unwrap(),
        "--seconds",
        "0.4",
        "-o",
        path,
    ]);
    let (left, rate) = read_left(&wav);
    let pitch =
        analysis::estimate_pitch(&left[..(0.2 * rate) as usize], rate, 50.0, 2000.0).unwrap();
    assert!(
        (pitch - 440.0).abs() < 1.0,
        "the WAV input loops through the effect"
    );
}

#[test]
fn render_writes_wav_ogg_and_mp3_with_their_loops_set_up_for_godot() {
    let example = host::fixture::workspace_root().join("docs/host-engine/c-major-scale.ron");
    let plugin_dir = test_plugins().parent().unwrap().display().to_string();
    let song = example.to_str().unwrap();
    let render = |output: &Path, extra: &[&str]| {
        let mut args = vec!["render", song, "-o", output.to_str().unwrap()];
        args.extend_from_slice(&["--plugin-path", &plugin_dir]);
        args.extend_from_slice(extra);
        succeed(&args)
    };

    // The example loops over its two bars: eight seconds. A WAV holds the loop in its smpl
    // chunk, plus the copy of the first frame.
    let looped = scratch("looped.wav");
    let summary = render(&looped, &["--loop", "loop", "--pcm16"]);
    assert!(summary.contains("loop 0..384000 samples"), "{summary}");
    let points = engine::wav::read_loop_points(&looped).unwrap().unwrap();
    assert_eq!((points.start, points.end), (0, 384_000));
    let reader = hound::WavReader::open(&looped).unwrap();
    assert_eq!(reader.spec().bits_per_sample, 16);
    assert_eq!(reader.duration(), 384_001);

    // The extension picks the format; a compressed loop ends at its end and loops from 0 s
    // in Godot.
    let ogg = scratch("looped.ogg");
    let summary = render(&ogg, &["--loop", "loop"]);
    assert!(
        summary.contains("loop 0..384000 samples; in Godot, Loop on and Offset 0.000 s"),
        "{summary}"
    );
    let decoded = sampler_core::decode_file(&ogg).unwrap();
    assert_eq!(decoded.frames.len(), 384_000);

    // --format overrides the name, and --quality sets the VBR level.
    let mp3 = scratch("plain.data");
    render(&mp3, &["--format", "mp3", "--quality", "0"]);
    let best = std::fs::metadata(&mp3).unwrap().len();
    render(&mp3, &["--format", "mp3", "--quality", "9"]);
    let smallest = std::fs::metadata(&mp3).unwrap().len();
    assert!(best > smallest * 3 / 2, "V0 {best} bytes, V9 {smallest}");
    let wav = scratch("plain.wav");
    render(&wav, &["--sample-rate", "44100"]);
    let (left, rate) = read_left(&wav);
    assert_eq!(rate, 44_100.0);
    let pitch = analysis::estimate_pitch(&left[1000..20_000], rate, 50.0, 2000.0).unwrap();
    assert!((pitch - 261.63).abs() < 1.0, "starts on middle C: {pitch}");
    render(&wav, &[]);
    let (left, _) = read_left(&wav);
    let decoded = sampler_core::decode_file(&mp3).unwrap();
    assert_eq!(decoded.frames.len(), left.len(), "gapless");
}

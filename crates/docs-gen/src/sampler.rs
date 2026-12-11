//! Tumeric Sampler: the editor with a small kit, the playback modes and loops, tempo following,
//! the envelope, the loop seam and the band-limited copies, all measured on the real
//! `sampler-core`.
//!
//! The editor reads its samples from disk, so the screenshot's kit plays test signals written to
//! `tumeric-sampler-docs` in the temporary folder: a falling sweep, noise bursts, a pulse of
//! decaying pings and a chord.

use std::f64::consts::TAU;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use analysis::{noise, spectrum};
use sampler::editor::{self, EditorState};
use sampler::{SamplerParams, Shared};
use sampler_core::{
    Kit, LoadedKit, LoadedZone, Loop, LoopRegion, Mode, Region, SampleData, Sampler, Zone,
};

use crate::chart::{Anchor, Axis, Frame, RAMP, Svg, envelope_chart, seconds_ticks};
use crate::instrument::{self, Note};
use crate::output::Output;
use crate::signals::{SR, levels, peak_hold};

const FILE_RATE: u32 = 48_000;
const BLOCK: usize = 256;

pub fn generate(out: &Output) -> io::Result<()> {
    out.svg("sampler-modes.svg", modes())?;
    out.svg("sampler-tempo.svg", tempo_following())?;
    out.svg("sampler-envelope.svg", envelope())?;
    out.svg("sampler-seam.svg", seam())?;
    out.svg("sampler-copies.svg", band_limited_copies())?;
    screenshot(out)
}

// Test signals.

/// A sine at `hz` and peak `amplitude` whose level falls by e every `decay` seconds, computed
/// in f64.
fn decaying_sine(hz: f64, amplitude: f64, decay: f64, seconds: f64) -> Vec<f32> {
    let frames = (seconds * FILE_RATE as f64) as usize;
    (0..frames)
        .map(|i| {
            let t = i as f64 / FILE_RATE as f64;
            (amplitude * (-t / decay).exp() * (TAU * hz * t).sin()) as f32
        })
        .collect()
}

/// A sine falling exponentially from `from` to `to` Hz, fading out over `seconds`.
fn sweep(from: f64, to: f64, seconds: f64) -> Vec<f32> {
    let frames = (seconds * FILE_RATE as f64) as usize;
    let mut phase = 0.0f64;
    (0..frames)
        .map(|i| {
            let t = i as f64 / FILE_RATE as f64;
            let hz = to + (from - to) * (-t / 0.05).exp();
            phase += TAU * hz / FILE_RATE as f64;
            (0.9 * (-t / 0.15).exp() * phase.sin()) as f32
        })
        .collect()
}

/// A short ping (a decaying 1 kHz sine) on every beat at `bpm`, `beats` of them.
fn pings(bpm: f64, beats: usize, seconds: f64) -> Vec<f32> {
    let frames = (seconds * FILE_RATE as f64) as usize;
    let mut out = vec![0.0f32; frames];
    let ping = decaying_sine(1_000.0, 0.8, 0.03, 0.25);
    for beat in 0..beats {
        let start = (beat as f64 * 60.0 / bpm * FILE_RATE as f64) as usize;
        for (o, p) in out[start.min(frames)..].iter_mut().zip(&ping) {
            *o += p;
        }
    }
    out
}

/// Noise bursts that fall by e every `decay` seconds, from a fixed seed so every run draws the
/// same pictures.
fn burst(decay: f64, seconds: f64) -> Vec<f32> {
    let frames = (seconds * FILE_RATE as f64) as usize;
    noise(0.7, frames, 0x2545_f491)
        .into_iter()
        .enumerate()
        .map(|(i, n)| n * (-(i as f64) / FILE_RATE as f64 / decay).exp() as f32)
        .collect()
}

/// C major (C4, E4, G4) with a short fade-in and a slow decay.
fn chord(seconds: f64) -> Vec<f32> {
    let parts: Vec<Vec<f32>> = [261.63, 329.63, 392.0]
        .iter()
        .map(|&hz| decaying_sine(hz, 0.3, 2.5, seconds))
        .collect();
    let fade = 0.02 * FILE_RATE as f64;
    (0..parts[0].len())
        .map(|i| {
            let sum: f32 = parts.iter().map(|p| p[i]).sum();
            sum * (i as f64 / fade).min(1.0) as f32
        })
        .collect()
}

fn mono(samples: &[f32]) -> Arc<SampleData> {
    Arc::new(SampleData::mono(FILE_RATE, samples))
}

// Playing.

/// A kit whose zones read the given samples, with the band-limited copies they need.
fn kit(zones: Vec<Zone>, files: &[(&str, Arc<SampleData>)]) -> Arc<LoadedKit> {
    let mut loaded = LoadedKit::from_samples(&Kit { zones }, files);
    loaded.generation = 1;
    Arc::new(loaded)
}

/// One zone over `sample` with the given region, as the loader would build it but without its
/// band-limited copies (unless `sample` already has them) and with `region` as given.
fn bare_kit(zone: Zone, sample: Arc<SampleData>, region: Region) -> Arc<LoadedKit> {
    Arc::new(LoadedKit {
        generation: 1,
        zones: vec![LoadedZone {
            zone,
            sample: Ok(0),
            region,
        }],
        samples: vec![sample],
    })
}

/// The left channel of `seconds` of the sampler playing `notes` at the song tempo `tempo`.
fn play(kit: Arc<LoadedKit>, tempo: Option<f64>, notes: &[Note], seconds: f32) -> Vec<f32> {
    let mut sampler = Sampler::new(SR);
    drop(sampler.replace_kit(kit));
    sampler.set_tempo(tempo);
    let [left, _] = instrument::play(&mut sampler, notes, seconds, Some(BLOCK));
    left
}

fn frame_of(seconds: f64) -> usize {
    (seconds * SR as f64).round() as usize
}

fn zone_on(key: u8) -> Zone {
    Zone {
        key_lo: key,
        key_hi: key,
        root: key,
        ..Zone::default()
    }
}

// Charts.

/// One decaying tone in four ways: one-shot and gate, without and with a loop.
fn modes() -> Svg {
    const SECONDS: f32 = 3.2;
    const LOOP: (f64, f64) = (0.4, 0.6);
    let tone = mono(&decaying_sine(440.0, 1.0, 0.6, 2.0));
    let files = [("tone", tone)];
    let looped = Some(LoopRegion {
        start: LOOP.0,
        end: LOOP.1,
    });
    let rows: [(&str, Zone, f32); 4] = [
        (
            "One-shot, key held 0.3 s: the whole sample",
            zone_on(60),
            0.3,
        ),
        (
            "Gate, key held 0.3 s, release 0.15 s",
            Zone {
                mode: Mode::Gate,
                release: 0.15,
                ..zone_on(60)
            },
            0.3,
        ),
        (
            "Gate with a loop at 0.4–0.6 s, held 1.5 s, release 0.4 s: it fades out looping",
            Zone {
                mode: Mode::Gate,
                release: 0.4,
                loop_region: looped,
                ..zone_on(60)
            },
            1.5,
        ),
        (
            "One-shot with the same loop, held 1.5 s: it leaves the loop and plays on to the end",
            Zone {
                loop_region: looped,
                ..zone_on(60)
            },
            1.5,
        ),
    ];

    let row = 104.0;
    let mut svg = Svg::new(
        720.0,
        60.0 + 4.0 * row,
        "Measured level of a decaying 440 Hz sample, key held for the shaded time: one-shot plays \
         it to the end, gate stops with the release, a loop holds the sound while the key is \
         down; gate keeps looping through its release, one-shot plays on to the end",
    );
    for (index, (title, zone, held)) in rows.into_iter().enumerate() {
        let output = play(
            kit(
                vec![Zone {
                    file: "tone".into(),
                    ..zone
                }],
                &files,
            ),
            None,
            &[(60, 1.0, 0.0, held)],
            SECONDS,
        );
        let frame = Frame::new(56.0, 36.0 + index as f32 * row, 648.0, 60.0);
        let mut x = Axis::linear(0.0, SECONDS).ticks(seconds_ticks(3.0, 0.5));
        if index == 3 {
            x = x.title("seconds");
        }
        let y = Axis::linear(0.0, 1.0).ticks([(0.0, "0"), (1.0, "1")]);
        let mut plot = svg.plot(frame, x, y);
        plot.title_left(title);
        plot.bands(&[0.0, held]);
        plot.line(levels(&output, 0.005), "output");
    }
    svg
}

/// A pulse recorded at 100 BPM, played by a zone that follows the song at three tempos.
fn tempo_following() -> Svg {
    const SAMPLE_BPM: f64 = 100.0;
    const BEATS: usize = 4;
    const SECONDS: f32 = 3.2;
    let pulse = mono(&pings(SAMPLE_BPM, BEATS, 2.6));
    let files = [("pulse", pulse)];
    let zone = Zone {
        file: "pulse".into(),
        sample_bpm: Some(SAMPLE_BPM),
        ..zone_on(60)
    };
    let rows = [
        (100.0, "Song at 100 BPM, the sample's own tempo"),
        (80.0, "Song at 80 BPM: 1.25 times as long"),
        (125.0, "Song at 125 BPM: 0.8 times as long"),
    ];

    let row = 100.0;
    let mut svg = Svg::new(
        720.0,
        64.0 + 3.0 * row,
        "Measured level of four pings recorded at 100 BPM, in a zone whose sample BPM is 100, \
         with the song at 100, 80 and 125 BPM: every ping starts on its beat of the song, at \
         full level and its own pitch",
    );
    for (index, (bpm, title)) in rows.into_iter().enumerate() {
        let output = play(
            kit(vec![zone.clone()], &files),
            Some(bpm),
            &[(60, 1.0, 0.0, f32::INFINITY)],
            SECONDS,
        );
        let frame = Frame::new(56.0, 36.0 + index as f32 * row, 648.0, 56.0);
        let mut x = Axis::linear(0.0, SECONDS).ticks(seconds_ticks(3.0, 0.5));
        if index == 2 {
            x = x.title("seconds; the thin lines are the song's beats");
        }
        let y = Axis::linear(0.0, 1.0).ticks([(0.0, "0"), (1.0, "1")]);
        let mut plot = svg.plot(frame, x, y);
        plot.title_left(title);
        for beat in 0..=BEATS {
            plot.vline((beat as f64 * 60.0 / bpm) as f32, "ref thin");
        }
        plot.line(levels(&output, 0.002), RAMP[index + 1]);
    }
    svg
}

/// A gate zone's envelope on a steady tone, on linear and decibel scales.
fn envelope() -> Svg {
    const ATTACK: f32 = 0.05;
    const DECAY: f32 = 0.3;
    const SUSTAIN: f32 = 0.4;
    const HELD: f32 = 0.7;
    const RELEASE: f32 = 0.4;
    const SECONDS: f32 = 1.25;
    // 4 kHz, so a millisecond holds four cycles and its peak is the envelope.
    let tone = mono(&decaying_sine(4_000.0, 1.0, f64::INFINITY, 2.0));
    let zone = Zone {
        file: "tone".into(),
        mode: Mode::Gate,
        attack: ATTACK,
        decay: DECAY,
        sustain: SUSTAIN,
        release: RELEASE,
        ..zone_on(60)
    };
    let output = play(
        kit(vec![zone], &[("tone", tone)]),
        None,
        &[(60, 1.0, 0.0, HELD)],
        SECONDS,
    );
    let stages = [
        (0.0, ATTACK, "attack 50 ms"),
        (ATTACK, ATTACK + DECAY, "decay 300 ms"),
        (ATTACK + DECAY, HELD, "sustain 40 %"),
        (HELD, HELD + RELEASE, "release 400 ms"),
    ];
    envelope_chart(
        "A measured gate envelope: a straight attack, a decay that closes in on the sustain \
         level exponentially, 60 dB of the way in its set time, and a release that falls \
         exponentially until the voice ends at −60 dB",
        &levels(&output, 0.001),
        &stages,
        &[(0.0, "0"), (0.4, "0.4"), (1.0, "1")],
        &[0.0, -8.0, -30.0, -60.0],
        |plot| {
            plot.hline(-60.0, "ref thin");
            let (at, text) = ((HELD + RELEASE, -60.0), "the voice ends at −60 dB");
            plot.label(at, (-8.0, 16.0), text, "muted small", Anchor::End);
        },
    )
}

/// A loop that does not hold a whole number of cycles, around its seam: wrapping straight back
/// jumps; the crossfade hides it.
fn seam() -> Svg {
    const HZ: f64 = 400.0;
    // 101.25 cycles: the loop ends on a peak and starts on a zero crossing.
    const LOOP: (f64, f64) = (0.1, 0.353125);
    let tone = mono(&decaying_sine(HZ, 0.5, f64::INFINITY, 0.5));
    let zone = Zone {
        file: "tone".into(),
        mode: Mode::Gate,
        loop_region: Some(LoopRegion {
            start: LOOP.0,
            end: LOOP.1,
        }),
        ..zone_on(60)
    };
    let with_fade = Region::of(&zone, &tone);
    let looped = with_fade.looped.expect("the loop is long enough");
    let without = Region {
        looped: Some(Loop {
            crossfade: 0,
            ..looped
        }),
        ..with_fade
    };
    let crossfade_ms = looped.crossfade as f32 / FILE_RATE as f32 * 1000.0;
    let wrap = LOOP.1 as f32;
    let cases = [
        (
            "Wrapping straight back: a jump",
            bare_kit(zone.clone(), tone.clone(), without),
        ),
        ("With the seam crossfade", bare_kit(zone, tone, with_fade)),
    ];

    let mut svg = Svg::new(
        720.0,
        372.0,
        "A 400 Hz loop of 101.25 cycles around the moment it wraps: straight back, the wave \
         jumps from a peak to zero; with the 10 ms crossfade the sound that leads into the \
         loop start fades in on the way to the loop end, so the wave arrives at the start \
         without a jump",
    );
    for (index, (title, kit)) in cases.into_iter().enumerate() {
        let output = play(kit, None, &[(60, 1.0, 0.0, f32::INFINITY)], 0.4);
        let (from, to) = (wrap - 0.014, wrap + 0.006);
        let points: Vec<(f32, f32)> = (frame_of(from as f64)..frame_of(to as f64))
            .map(|i| ((i as f32 / SR - wrap) * 1000.0, output[i]))
            .collect();
        let frame = Frame::new(56.0, 40.0 + index as f32 * 160.0, 648.0, 104.0);
        let mut x = Axis::linear(-14.0, 6.0)
            .ticks((-14..=6).step_by(2).map(|ms| (ms as f32, ms.to_string())));
        if index == 1 {
            x = x.title("milliseconds from the wrap");
        }
        let y = Axis::linear(-0.6, 0.6).ticks([(-0.5, "−0.5"), (0.0, "0"), (0.5, "0.5")]);
        let mut plot = svg.plot(frame, x, y);
        plot.title_left(title);
        if index == 1 {
            plot.bands(&[-crossfade_ms, 0.0]);
        }
        plot.vline(0.0, "axis");
        plot.line(points, "output");
    }
    svg
}

/// A sample with partials at 1.5 and 9 kHz played two octaves up, from the file alone and from
/// its band-limited copies.
fn band_limited_copies() -> Svg {
    // Three seconds, so two octaves up it still plays for most of a second.
    let frames = 3 * FILE_RATE as usize;
    let partials: Vec<f32> = (0..frames)
        .map(|i| {
            let t = i as f64 / FILE_RATE as f64;
            (0.25 * (TAU * 1_500.0 * t).sin() + 0.25 * (TAU * 9_000.0 * t).sin()) as f32
        })
        .collect();
    let zone = Zone {
        file: "partials".into(),
        key_lo: 0,
        key_hi: 127,
        ..zone_on(60)
    };
    let plain = mono(&partials);
    let with_copies = mono(&partials);
    with_copies.build_levels();
    let region = Region::of(&zone, &plain);
    let cases = [
        (
            "Read from the file alone",
            bare_kit(zone.clone(), plain, region),
        ),
        (
            "Read from the band-limited copy",
            bare_kit(zone, with_copies, region),
        ),
    ];

    let mut svg = Svg::new(
        720.0,
        388.0,
        "Spectra of a sample with partials at 1.5 and 9 kHz played two octaves up at 48 kHz: \
         read from the file, the 9 kHz partial, now at 36 kHz, folds back to 12 kHz; read from \
         the quarter-rate copy it is gone, and the 1.5 kHz partial plays at 6 kHz either way",
    );
    for (index, (title, kit)) in cases.into_iter().enumerate() {
        let output = play(kit, None, &[(84, 1.0, 0.0, f32::INFINITY)], 0.6);
        let measured = spectrum(&output[frame_of(0.05)..frame_of(0.55)], SR);
        let points = peak_hold(&measured, 360, 0.25, -100.0);
        let frame = Frame::new(56.0, 44.0 + index as f32 * 160.0, 648.0, 104.0);
        let mut x = Axis::linear(0.0, SR / 2.0)
            .ticks((0..=6).map(|k| (k as f32 * 4_000.0, format!("{}k", k * 4))));
        if index == 1 {
            x = x.title("frequency (Hz)");
        }
        let y = Axis::linear(-100.0, 6.0).ticks([(0.0, "0 dB"), (-40.0, "−40"), (-80.0, "−80")]);
        let mut plot = svg.plot(frame, x, y);
        plot.title_left(title);
        plot.vline(6_000.0, "ref thin");
        plot.vline(12_000.0, "ref thin");
        plot.line(points, "output thin");
        if index == 0 {
            plot.label(
                (12_000.0, 0.0),
                (6.0, 12.0),
                "alias of 36 kHz",
                "muted small",
                Anchor::Start,
            );
        }
        plot.label(
            (6_000.0, 0.0),
            (6.0, 12.0),
            "1.5 kHz × 4",
            "muted small",
            Anchor::Start,
        );
    }
    svg
}

// The editor.

/// Where the screenshot's test signals are written.
fn fixture_dir() -> PathBuf {
    std::env::temp_dir().join("tumeric-sampler-docs")
}

fn write_wav(path: &Path, samples: &[f32]) -> io::Result<()> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: FILE_RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec).map_err(io::Error::other)?;
    for &s in samples {
        let value = (s.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16;
        writer.write_sample(value).map_err(io::Error::other)?;
    }
    writer.finalize().map_err(io::Error::other)
}

/// A small kit over the test signals: one-shots, a choke pair, a missing file, a looping zone
/// that follows the song tempo (selected) and a chord over an octave.
fn screenshot(out: &Output) -> io::Result<()> {
    let dir = fixture_dir();
    std::fs::create_dir_all(&dir)?;
    let file = |name: &str| dir.join(name).to_string_lossy().into_owned();
    write_wav(&dir.join("sweep.wav"), &sweep(160.0, 45.0, 0.6))?;
    write_wav(&dir.join("noise.wav"), &burst(0.08, 0.5))?;
    write_wav(&dir.join("pulse.wav"), &pings(100.0, 5, 3.0))?;
    write_wav(&dir.join("chord.wav"), &chord(3.0))?;
    let missing = dir.join("snare.wav");
    if missing.exists() {
        std::fs::remove_file(&missing)?;
    }

    let params = SamplerParams::default();
    params.edit_kit(|kit| {
        kit.zones = vec![
            Zone {
                name: "Sweep".into(),
                file: file("sweep.wav"),
                ..zone_on(36)
            },
            Zone {
                name: "Snare".into(),
                file: file("snare.wav"),
                ..zone_on(38)
            },
            Zone {
                name: "Short noise".into(),
                file: file("noise.wav"),
                end: Some(0.06),
                choke: 1,
                ..zone_on(42)
            },
            Zone {
                name: "Long noise".into(),
                file: file("noise.wav"),
                choke: 1,
                ..zone_on(46)
            },
            Zone {
                name: "Pulse loop".into(),
                file: file("pulse.wav"),
                end: Some(2.4),
                loop_region: Some(LoopRegion {
                    start: 0.6,
                    end: 1.8,
                }),
                mode: Mode::Gate,
                release: 0.01,
                velocity: 0.0,
                sample_bpm: Some(100.0),
                ..zone_on(60)
            },
            Zone {
                name: "Chord".into(),
                file: file("chord.wav"),
                key_lo: 72,
                key_hi: 84,
                root: 72,
                mode: Mode::Gate,
                attack: 0.01,
                release: 0.6,
                loop_region: Some(LoopRegion {
                    start: 1.0,
                    end: 2.0,
                }),
                ..Zone::default()
            },
        ];
    });
    let shared = Shared::default();
    drop(shared.load(&params));
    let mut state = EditorState::default();
    state.selected = 4;
    out.screenshot("sampler-editor.png", editor::SIZE, |ctx, setter| {
        editor::draw(ctx, &params, &shared, setter, &mut state);
    })
}

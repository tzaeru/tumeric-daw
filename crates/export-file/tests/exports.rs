//! Exports written as Ogg Vorbis and MP3 and decoded back (gapless, as Godot decodes them):
//! the song's pitches, levels, length and stereo, and loops whose seam has no click at both
//! export rates.

use engine::offline::{Export, LoopExport, RenderOptions, Rendered, render_export};
use export_file::{ExportFormat, Written, write_export};
use song::*;
use std::path::PathBuf;

const RATES: [f64; 2] = [48_000.0, 44_100.0];

const OGG: ExportFormat = ExportFormat::Vorbis { quality: 6 };
const MP3: ExportFormat = ExportFormat::Mp3 { vbr: 2 };

/// A test-signal track sounding for `ticks`, placed at the song's start.
fn tone(id: u32, kind: SignalKind, amplitude: f32, ticks: Tick) -> Track {
    let signal = TestSignal {
        kind,
        amplitude,
        gate: SignalGate::Always,
    };
    let mut track = Track::new(
        TrackId(id),
        format!("tone {id}"),
        Source::TestSignal(signal),
    );
    track.patterns.push(Pattern::new(PatternId(1), "p", ticks));
    track
}

/// A song of `tracks`, each track's pattern at the start.
fn song_of(tracks: Vec<Track>) -> Song {
    let mut song = Song::new("tones");
    for track in &tracks {
        song.arrangement.push(Clip {
            track: track.id,
            pattern: PatternId(1),
            start: 0,
            repeats: 1,
        });
    }
    song.tracks = tracks;
    song
}

fn render(song: &Song, rate: f64, mode: LoopExport) -> Export {
    render_export(song, &RenderOptions::new(rate), mode).unwrap()
}

fn temp(name: &str, format: ExportFormat) -> PathBuf {
    std::env::temp_dir().join(format!(
        "export-file-{name}-{}.{}",
        std::process::id(),
        format.extension()
    ))
}

/// Writes `export` as `format`, and decodes the file back with symphonia (gapless, as Godot
/// decodes it). Also returns the file's bytes.
fn round_trip(export: &Export, name: &str, format: ExportFormat) -> (Written, Rendered, Vec<u8>) {
    let path = temp(name, format);
    let written = write_export(export.clone(), &path, format, None).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let data = sampler_core::decode_file(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    let frames = (0..data.frames.len() as i64).map(|i| data.frames.at(i));
    let (left, right) = frames.map(|[l, r]| (l, r)).unzip();
    let decoded = Rendered {
        sample_rate: data.sample_rate as f64,
        left,
        right,
    };
    (written, decoded, bytes)
}

/// The error around the wraps of the decoded loop played three times, and around the same
/// wrap coded in the middle of a file (the loop four times over, written as `format` without
/// a loop), against the render, in dBFS: the worst 64-frame window of each. The second is the
/// codec's own error on that music; anything more at the wraps comes from the file's edges.
fn seam_and_mid_file_error(
    rendered: &Export,
    written: &Written,
    decoded: &Rendered,
    format: ExportFormat,
) -> (f32, f32) {
    let ideal = rendered.looping.unwrap();
    let range = ideal.start as usize..ideal.end as usize;
    let ideal = &rendered.audio.left[range.clone()];
    let points = written.looping.unwrap();
    let body = &decoded.left[points.start as usize..points.end as usize];
    let length = body.len();
    assert_eq!(length, ideal.len());
    let reach = 512.min(length / 2);
    let worst = |played: &[f32], around: usize| {
        (around - reach..around + reach)
            .step_by(32)
            .map(|at| {
                let diff: Vec<f32> = (at..at + 64)
                    .map(|i| played[i] - ideal[i % length])
                    .collect();
                analysis::to_db(analysis::rms(&diff))
            })
            .fold(f32::MIN, f32::max)
    };
    let looped: Vec<f32> = body.iter().cycle().take(3 * length).copied().collect();
    let seam = worst(&looped, length).max(worst(&looped, 2 * length));

    let four_times = |channel: &[f32]| channel[range.clone()].repeat(4);
    let plain = Export {
        audio: Rendered {
            sample_rate: rendered.audio.sample_rate,
            left: four_times(&rendered.audio.left),
            right: four_times(&rendered.audio.right),
        },
        looping: None,
    };
    let (_, mid_file, _) = round_trip(&plain, "four-times", format);
    (seam, worst(&mid_file.left, 2 * length))
}

fn pitch(signal: &[f32], rate: f64) -> f32 {
    analysis::estimate_pitch(signal, rate as f32, 50.0, 4_000.0).expect("a pitched signal")
}

/// 440 Hz on the left at -14 dBFS, 660 Hz on the right at -20 dBFS, for a bar (2 s).
fn stereo_song() -> Song {
    let panned = |id, hz, amplitude, pan| {
        let mut track = tone(id, SignalKind::Sine { hz }, amplitude, 384);
        track.pan = pan;
        track
    };
    song_of(vec![
        panned(1, 440.0, 0.2, -1.0),
        panned(2, 660.0, 0.1, 1.0),
    ])
}

#[test]
fn ogg_and_mp3_exports_decode_to_the_songs_pitches_levels_and_length() {
    for rate in RATES {
        let export = render(&stereo_song(), rate, LoopExport::Off);
        for format in [OGG, MP3] {
            let what = format!("{format:?} at {rate} Hz");
            let (written, decoded, _) = round_trip(&export, "song", format);
            assert_eq!(written.audio, export.audio, "{what}: written as rendered");
            assert_eq!((written.looping, written.godot), (None, None));
            assert_eq!(decoded.sample_rate, rate);
            assert_eq!(decoded.frames(), export.audio.frames(), "{what}: gapless");
            let middle = (rate * 0.1) as usize..(rate * 1.9) as usize;
            for (channel, decoded, rendered, hz) in [
                ("left", &decoded.left, &export.audio.left, 440.0),
                ("right", &decoded.right, &export.audio.right, 660.0),
            ] {
                let decoded = &decoded[middle.clone()];
                let found = pitch(decoded, rate);
                assert!((found - hz).abs() < 1.0, "{what} {channel}: {found} Hz");
                let change = analysis::rms(decoded) / analysis::rms(&rendered[middle.clone()]);
                let change = analysis::to_db(change);
                assert!(change.abs() < 0.2, "{what} {channel}: {change:+.2} dB");
            }
            // Each tone stays on its side.
            let left = analysis::spectrum(&decoded.left[middle.clone()], rate as f32);
            let leak = left.energy_between(650.0, 670.0) / left.energy_between(430.0, 450.0);
            assert!(
                analysis::to_db(leak.sqrt()) < -40.0,
                "{what}: 660 Hz on the left"
            );
        }
    }
}

/// A continuous 440 Hz sine and a sine an octave up, an octave apart in level, at 137 bpm,
/// so that the loop is not a whole number of samples and never repeats exactly: the
/// crossfade makes the join. Loops bar 2 after an intro of bar 1.
fn loop_song() -> Song {
    let mut song = song_of(vec![
        tone(1, SignalKind::Sine { hz: 440.0 }, 0.2, 768),
        tone(2, SignalKind::Sine { hz: 880.0 }, 0.1, 768),
    ]);
    song.bpm = 137.0;
    song.loop_region = Some(LoopRegion {
        start: 384,
        end: 768,
    });
    song
}

#[test]
fn compressed_loops_wrap_without_a_click() {
    let song = loop_song();
    for rate in RATES {
        for mode in [LoopExport::Loop, LoopExport::IntroAndLoop] {
            let export = render(&song, rate, mode);
            // Vorbis codes the file's last milliseconds against silence: on these pure tones,
            // 4 to 7 dB above its error on the same wrap in the middle of a file (Godot plays
            // the same). MP3 gets the loop's ends as context, and is as good there.
            for (format, margin) in [(OGG, 8.0), (MP3, 3.0)] {
                let what = format!("{format:?} {mode:?} at {rate} Hz");
                let (written, decoded, _) = round_trip(&export, "loop", format);
                let points = written.looping.unwrap();
                assert_eq!(
                    decoded.frames(),
                    points.end as usize,
                    "{what}: ends at its loop"
                );
                assert_eq!(points.frames(), export.looping.unwrap().frames());
                let (seam, mid_file) = seam_and_mid_file_error(&export, &written, &decoded, format);
                assert!(
                    seam < mid_file + margin,
                    "{what}: {seam:.1} dBFS at the seam, {mid_file:.1} mid-file"
                );
            }
        }
    }

    // Four ticks at 120 bpm: 1000 frames, under the 1152 of MP3 context, which repeats the
    // loop to fill it.
    let mut song = song_of(vec![
        tone(1, SignalKind::Sine { hz: 440.0 }, 0.2, 4),
        tone(2, SignalKind::Sine { hz: 880.0 }, 0.1, 4),
    ]);
    song.loop_region = Some(LoopRegion { start: 0, end: 4 });
    let export = render(&song, 48_000.0, LoopExport::Loop);
    assert_eq!(export.looping.unwrap().frames(), 1000);
    for (format, margin) in [(OGG, 8.0), (MP3, 3.0)] {
        let (written, decoded, bytes) = round_trip(&export, "short", format);
        if format == OGG {
            // Its one page of audio ends at sample 1000. Symphonia does not trim a stream
            // whose first audio page is its last (Godot does), so only its start is compared.
            assert_eq!(last_granule(&bytes), 1000);
        } else {
            assert_eq!(decoded.frames(), 1000, "{format:?}: gapless");
        }
        let (seam, mid_file) = seam_and_mid_file_error(&export, &written, &decoded, format);
        assert!(
            seam < mid_file + margin,
            "{format:?}: {seam:.1} dBFS at the seam, {mid_file:.1} mid-file"
        )
    }
}

/// The sample position of an Ogg stream's last page: where decoders end it.
fn last_granule(ogg: &[u8]) -> i64 {
    let last = ogg.windows(4).rposition(|w| w == b"OggS").unwrap();
    i64::from_le_bytes(ogg[last + 6..last + 14].try_into().unwrap())
}

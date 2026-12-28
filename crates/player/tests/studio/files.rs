//! Songs and files: showing a song leaves it untouched, unsaved changes can be saved before the
//! song goes, and exports write their loops and stop when cancelled.

use crate::common::*;
use eframe::egui::{Key, Modifiers, vec2};
use egui_kittest::kittest::Queryable;
use engine::offline::{LoopExport, RenderProgress};
use export_file::GodotLoop;
use player::edit::{notes, tracks};
use player::export::{ExportFormat, ExportSettings, WavFormat, export};
use player::views::{self, BottomTab};
use song::{Note, Song};
use std::sync::Arc;

const RATE: u32 = 48_000;
const SCALE: [u8; 8] = [60, 62, 64, 65, 67, 69, 71, 72];

fn sweep() -> song::TestSignal {
    song::TestSignal {
        kind: song::SignalKind::Sweep {
            start_hz: 0.5,
            end_hz: 30_000.0,
            seconds: 600.0,
        },
        amplitude: 2.0,
        gate: song::SignalGate::Always,
    }
}

#[test]
fn showing_a_song_never_changes_it() {
    // Values a song may hold that the fields' own ranges do not reach.
    let mut song = sine_song();
    song.bpm = 500.0;
    song.beats_per_bar = 32;
    let track = tracks::add_signal_track(&mut song, sweep());
    let bar = song.timing().ticks_per_bar();
    let pattern = song.track(track).unwrap().patterns[0].id;
    song.track_mut(track).unwrap().patterns[0].length = 300 * bar;
    song.validate().unwrap();
    let before = song.clone();

    let mut harness = harness(song, |ui, studio| {
        views::transport::transport_bar(ui, studio);
        ui.columns(2, |columns| {
            views::tracks::show(&mut columns[0], studio);
            views::piano_roll::show(&mut columns[1], studio);
        });
    });
    harness.state_mut().studio.select_pattern(track, pattern);
    harness.run_steps(4);
    let studio = &harness.state().studio;
    assert_eq!(studio.song(), &before);
    assert!(!studio.session.is_dirty());
    assert!(!studio.session.can_undo());
}

/// However little room is left, down to none, every view draws its song.
#[test]
fn a_song_shows_in_a_window_of_any_size() {
    let mut song = scale_song();
    for _ in 0..12 {
        tracks::add_signal_track(&mut song, sweep());
    }
    let before = song.clone();
    for tab in [BottomTab::Pattern, BottomTab::Wiring, BottomTab::Bench] {
        let mut harness = harness(song.clone(), window);
        harness.state_mut().studio.views.bottom = tab;
        for zoom in [1.0, 2.0] {
            harness.ctx.set_zoom_factor(zoom);
            for (width, height) in (0..=20).flat_map(|i| {
                let height = 1000.0 - 50.0 * i as f32;
                [(1600.0, height), (300.0, height)]
            }) {
                harness.set_size(vec2(width, height));
                harness.run_steps(2);
            }
        }
        assert_eq!(harness.state().studio.song(), &before);
    }
}

#[test]
fn a_new_song_first_saves_the_unsaved_one() {
    let mut harness = harness(scale_song(), window);
    harness.state_mut().studio.edit(|song| song.bpm = 99.0);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::N);
    harness.run_steps(3);

    // The question keeps the shortcuts from the song under it.
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run_steps(2);
    assert_eq!(harness.state().studio.song().bpm, 99.0);

    // Never saved before, it asks where; cancelling that keeps the song and drops the question.
    harness.get_by_label("Save").click();
    harness.run_steps(3);
    harness.get_by_label("Save song as");
    harness.get_by_label("Cancel").click();
    harness.run_steps(3);
    let studio = &harness.state().studio;
    assert_eq!(studio.song().bpm, 99.0);
    assert!(studio.session.is_dirty() && studio.views.dialogs.question().is_none());

    // Typed over the proposed name, the path is saved to and the new song opens.
    let path = std::env::temp_dir().join(format!("player-unsaved-{}.ron", std::process::id()));
    harness.key_press_modifiers(Modifiers::COMMAND, Key::N);
    harness.run_steps(3);
    harness.get_by_label("Save").click();
    harness.run_steps(3);
    let field = harness.get_by(|node| node.is_focused());
    field.type_text(&path.display().to_string());
    harness.run_steps(2);
    harness.key_press(Key::Enter);
    harness.run_steps(3);
    let studio = &harness.state().studio;
    assert_eq!(studio.song().bpm, 120.0, "the new song");
    assert_eq!(studio.session.path, None);
    assert_eq!(engine::song_files::load(&path).unwrap().bpm, 99.0);
    std::fs::remove_file(&path).unwrap();
}

fn scale_song() -> Song {
    let mut song = sine_song();
    let pattern = &mut song.tracks[0].patterns[0];
    for (i, key) in SCALE.iter().enumerate() {
        notes::add_note(
            pattern,
            Note {
                start: i as u64 * 48,
                length: 40,
                key: *key,
                velocity: 0.8,
            },
        );
    }
    song
}

#[test]
fn exports_write_their_loop_points_for_godot_and_stop_when_cancelled() {
    let song = scale_song();
    let dirs = vec![fixture_dir()];
    let path = std::env::temp_dir().join(format!("player-loop-{}.wav", std::process::id()));
    let settings = ExportSettings {
        looping: LoopExport::Loop,
        format: ExportFormat::Wav(WavFormat::Pcm16),
        ..ExportSettings::default()
    };
    let progress = Arc::new(RenderProgress::default());
    let summary = export(
        &song,
        &path,
        &settings,
        dirs.clone(),
        Some(progress.clone()),
    )
    .unwrap();
    // No loop region: the song's one bar.
    let points = summary.looping.expect("loop points");
    assert_eq!((points.start, points.end), (0, 96_000));
    assert_eq!(engine::wav::read_loop_points(&path).unwrap(), Some(points));
    let mut reader = hound::WavReader::open(&path).unwrap();
    assert_eq!(reader.duration(), 96_001);
    assert_eq!(reader.spec().bits_per_sample, 16);
    assert_eq!(summary.over_full_scale, 0);
    // Nothing rings past the bar, so the second pass repeats the first, of at most sixteen:
    // the 30 s tail cap's fifteen two-second passes and one more.
    assert_eq!(progress.loop_pass(), Some((2, 16)));
    assert_eq!(summary.godot, Some(GodotLoop::DetectFromWav));
    // The scale's first note, C4, in the middle of its eighth.
    let left: Vec<f32> = reader
        .samples::<i16>()
        .step_by(2)
        .map(|s| s.unwrap() as f32 / 32768.0)
        .collect();
    let pitch = analysis::estimate_pitch(&left[1_500..7_500], RATE as f32, 100.0, 1000.0);
    let cents = 1200.0 * (pitch.expect("a pitch") / analysis::key_hz(60.0)).log2();
    assert!(cents.abs() < 10.0, "{cents:+.1} cents");
    std::fs::remove_file(&path).unwrap();

    // As Ogg Vorbis the file ends at the loop's end, and Godot loops it from 0 s.
    let ogg = path.with_extension("ogg");
    let settings = ExportSettings {
        format: ExportFormat::Vorbis { quality: 6 },
        ..settings
    };
    let summary = export(&song, &ogg, &settings, dirs.clone(), None).unwrap();
    assert_eq!(summary.looping.map(|l| (l.start, l.end)), Some((0, 96_000)));
    assert_eq!(
        summary.godot,
        Some(GodotLoop::Offset {
            millis: 0,
            frame: 0
        })
    );
    let decoded = sampler_core::decode_file(&ogg).unwrap();
    assert_eq!(decoded.frames.len(), 96_000);
    std::fs::remove_file(&ogg).unwrap();

    // A cancelled export stops without writing its file.
    let cancelled = Arc::new(RenderProgress::default());
    cancelled.cancel();
    let error = export(&song, &path, &settings, dirs, Some(cancelled)).unwrap_err();
    assert!(format!("{error:#}").contains("cancelled"), "{error:#}");
    assert!(!path.exists());
}

//! Host and engine: the documented example song on a timeline, as the sequencer plays it.

use std::io;
use std::path::Path;

use song::Song;
use song::sequence::{EventKind, collect_samples, collect_ticks};

use crate::chart::{Anchor, Axis, Frame, Svg};
use crate::output::Output;

/// The engine's default automation step, `EngineConfig::ramp_interval`.
const RAMP_INTERVAL: u32 = 64;
const SAMPLE_RATE: f64 = 48_000.0;

pub fn generate(out: &Output) -> io::Result<()> {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/host-engine/c-major-scale.ron");
    let song = Song::load(&path).map_err(io::Error::other)?;
    out.svg("song-timeline.svg", timeline(&song))
}

/// Notes and automation of every clip repetition, from `song::sequence`.
fn timeline(song: &Song) -> Svg {
    let length = song.length();
    let ticks_per_bar = song.timing().ticks_per_bar();
    let events = collect_ticks(song, 0..length + 1);

    // Pair each note-on with the next note-off of its key and track.
    let mut notes: Vec<(f32, f32, f32)> = Vec::new();
    for (index, event) in events.iter().enumerate() {
        if let EventKind::NoteOn { key, .. } = event.kind {
            let off = events[index..].iter().find(|e| {
                e.track == event.track
                    && matches!(e.kind, EventKind::NoteOff { key: k } if k == key)
            });
            if let Some(off) = off {
                notes.push((event.time as f32, off.time as f32, key as f32));
            }
        }
    }

    // Automation as the engine receives it: points, repetition restarts and ramp steps,
    // placed in samples along the tempo map and drawn back at their ticks.
    let timing = song.timing();
    let end_sample = timing.tick_to_sample(length, SAMPLE_RATE);
    let values: Vec<(f32, f32)> = collect_samples(song, SAMPLE_RATE, 0..end_sample, RAMP_INTERVAL)
        .into_iter()
        .filter_map(|event| match event.kind {
            EventKind::Param { value, .. } => {
                let tick = timing.samples_to_ticks(event.time as f64, SAMPLE_RATE);
                Some((tick as f32, value as f32))
            }
            _ => None,
        })
        .collect();
    let mut held = Vec::new();
    for (index, &(tick, value)) in values.iter().enumerate() {
        held.push((tick, value));
        let next = values.get(index + 1).map_or(length as f32, |&(t, _)| t);
        held.push((next, value));
    }

    let mut svg = Svg::new(
        720.0,
        368.0,
        "The example song on a timeline: a pattern of eight notes played twice, and its gain \
         automation stepping, ramping and starting over with each repetition",
    );
    let bars = (0..=length / ticks_per_bar).map(|bar| (bar * ticks_per_bar) as f32);
    let x_axis = |title: bool| {
        let axis =
            Axis::linear(0.0, length as f32).ticks(bars.clone().map(|t| (t, format!("{t:.0}"))));
        if title {
            axis.title("tick (96 per beat, 384 per bar)")
        } else {
            axis
        }
    };
    let repetitions: Vec<f32> = song
        .arrangement
        .iter()
        .flat_map(|clip| {
            let pattern = song.clip_length(clip).unwrap_or(0) / clip.repeats.max(1) as u64;
            (0..=clip.repeats).map(move |r| (clip.start + r as u64 * pattern) as f32)
        })
        .collect();

    let frame = Frame::new(56.0, 60.0, 648.0, 150.0);
    let y = Axis::linear(58.0, 74.0)
        .ticks([(60.0, "C4 60"), (67.0, "G4 67"), (72.0, "C5 72")])
        .title("key");
    let mut plot = svg.plot(frame, x_axis(false), y);
    plot.bands(&repetitions);
    plot.title("Track 1, pattern 1 in a clip with repeats: 2");
    for (start, end, key) in &notes {
        plot.span(*start, *end, *key, 7.0, "output");
    }
    if let Some(region) = song.loop_region {
        plot.label(
            (region.start as f32, 74.0),
            (4.0, 14.0),
            &format!("loop region {}–{}", region.start, region.end),
            "muted small",
            Anchor::Start,
        );
    }

    let frame = Frame::new(56.0, 248.0, 648.0, 76.0);
    let y = Axis::linear(0.1, 0.27)
        .ticks([(0.125, "0.125"), (0.25, "0.25")])
        .title("Test Gain's Gain (CLAP value)");
    let mut plot = svg.plot(frame, x_axis(true), y);
    plot.bands(&repetitions);
    plot.line(held, "output");
    svg
}

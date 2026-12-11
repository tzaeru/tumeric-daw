//! Bit SFX: Normalize, Rate and Bittify on real signals, measured Tone responses, the editor.

use std::io;

use analysis::{sine, spectrum, to_db};
use bit_core::{BitSfx, LATENCY, NormalizeMode, Settings};
use bit_sfx::{BitSfxParams, editor};

use crate::chart::{Anchor, Axis, Frame, RAMP, Svg, db_ticks};
use crate::output::Output;
use crate::signals::{SR, frequency_response, indexed, log_frequencies};

pub fn generate(out: &Output) -> io::Result<()> {
    out.svg("bit-sfx-spec-example.svg", spec_example())?;
    out.svg("bit-sfx-normalize.svg", normalize_modes())?;
    out.svg("bit-sfx-rate.svg", rate_reduction())?;
    out.svg("bit-sfx-bittify.svg", bittify_staircases())?;
    out.svg("bit-sfx-tone-low-pass.svg", tone(Filter::LowPass))?;
    out.svg("bit-sfx-tone-high-pass.svg", tone(Filter::HighPass))?;
    let params = BitSfxParams::default();
    out.screenshot("bit-sfx-editor.png", editor::SIZE, |ctx, setter| {
        editor::draw(ctx, &params, setter);
    })
}

/// Runs `input` through a fresh processor and returns the output aligned with it: sample `i` of
/// the result answers input sample `i`.
fn run(settings: &Settings, input: &[f32]) -> Vec<f32> {
    let mut processor = BitSfx::new(SR);
    let mut buffer: Vec<f32> = input.iter().copied().chain([0.0; LATENCY]).collect();
    processor.process(&mut [&mut buffer], settings);
    buffer.split_off(LATENCY)
}

fn normalize(mode: NormalizeMode, breadth: f32, strength: f32) -> Settings {
    let mut settings = Settings::default();
    settings.normalize.enabled = true;
    settings.normalize.mode = mode;
    settings.normalize.breadth = breadth;
    settings.normalize.strength = strength;
    settings
}

/// The spec's `[2, 5, 6, 5, 2]` through Peak-keep at breadth 5, at full and half strength.
fn spec_example() -> Svg {
    let input = [2.0, 5.0, 6.0, 5.0, 2.0];
    let panels = [
        ("Input", input.to_vec()),
        (
            "Peak-keep, strength 100%",
            run(&normalize(NormalizeMode::PeakKeep, 5.0, 1.0), &input),
        ),
        (
            "Peak-keep, strength 50%",
            run(&normalize(NormalizeMode::PeakKeep, 5.0, 0.5), &input),
        ),
    ];

    let (width, height) = (720.0, 196.0);
    let mut svg = Svg::new(
        width,
        height,
        "Peak-keep turns [2, 5, 6, 5, 2] into [2, 2, 6, 2, 2]; at 50% strength [2, 3.5, 6, 3.5, 2]",
    );
    let panel_width = 184.0;
    let gap = (width - 32.0 - 3.0 * panel_width) / 2.0;
    for (index, (title, values)) in panels.iter().enumerate() {
        let left = 16.0 + index as f32 * (panel_width + gap);
        let frame = Frame::new(left, 44.0, panel_width, 120.0);
        let mut plot = svg.plot(frame, Axis::linear(0.3, 5.7), Axis::linear(0.0, 7.0));
        plot.title_left(title);
        plot.hline(0.0, "axis");
        let class = if index == 0 { "input" } else { "output" };
        let points: Vec<(f32, f32)> = values
            .iter()
            .enumerate()
            .map(|(i, &v)| (i as f32 + 1.0, v))
            .collect();
        plot.stems(&points, class, 5.0);
        for &(x, y) in &points {
            plot.label((x, y), (0.0, -12.0), &format_value(y), "", Anchor::Middle);
        }
        if index > 0 {
            let x = left - gap / 2.0;
            svg.text(x, frame.y + 72.0, "→", "muted big", Anchor::Middle);
        }
    }
    svg
}

fn format_value(value: f32) -> String {
    if value == value.trunc() {
        format!("{value:.0}")
    } else {
        format!("{value:.1}")
    }
}

/// Peak-keep and Hold on the same sine, with the windows shaded.
fn normalize_modes() -> Svg {
    const BREADTH: usize = 8;
    const FRAMES: usize = 96;
    let input = sine(1_000.0, 0.8, FRAMES, SR);
    let modes = [
        ("Peak-keep, breadth 8", NormalizeMode::PeakKeep),
        ("Hold, breadth 8", NormalizeMode::Hold),
    ];

    let mut svg = Svg::new(
        720.0,
        454.0,
        "A 1 kHz sine through Normalize at breadth 8: Peak-keep keeps one peak per window and \
         flattens the rest to the quietest sample; Hold repeats each window's first sample",
    );
    svg.legend(56.0, 24.0, &[("input", "Input"), ("output", "Output")]);
    let edges: Vec<f32> = (0..=FRAMES / BREADTH)
        .map(|k| (k * BREADTH) as f32 - 0.5)
        .collect();
    for (index, (title, mode)) in modes.into_iter().enumerate() {
        let output = run(&normalize(mode, BREADTH as f32, 1.0), &input);
        let frame = Frame::new(56.0, 64.0 + index as f32 * 196.0, 648.0, 140.0);
        let ticks = (0..=FRAMES).step_by(16).map(|i| (i as f32, i.to_string()));
        let mut x = Axis::linear(-0.5, FRAMES as f32 - 0.5).ticks(ticks);
        if index == 1 {
            x = x.title("sample");
        }
        let y = Axis::linear(-1.0, 1.0).ticks([(-1.0, "−1"), (0.0, "0"), (1.0, "1")]);
        let mut plot = svg.plot(frame, x, y);
        plot.bands(&edges);
        plot.title_left(title);
        plot.line(indexed(&input), "input thin");
        plot.line(indexed(&output), "output");
        plot.dots(indexed(&output), "output", 2.5);
    }
    svg
}

/// Bittify's transfer curve at a few settings, measured on a slow ramp past full scale.
fn bittify_staircases() -> Svg {
    const RANGE: f32 = 1.2;
    const STEPS: usize = 20_000;
    let ramp: Vec<f32> = (0..=STEPS)
        .map(|i| -RANGE + 2.0 * RANGE * i as f32 / STEPS as f32)
        .collect();
    let depths = [
        (1.0, "1 bit"),
        (2.0, "2 bits"),
        (2.5, "2.5 bits"),
        (4.0, "4 bits"),
    ];

    let mut svg = Svg::new(
        720.0,
        258.0,
        "Bittify's input-to-output staircase at 1, 2, 2.5 and 4 bits",
    );
    let size = 140.0;
    let gap = (720.0 - 2.0 * 40.0 - 4.0 * size) / 3.0;
    for (index, (bits, title)) in depths.into_iter().enumerate() {
        let mut settings = Settings::default();
        settings.bittify.enabled = true;
        settings.bittify.bits = bits;
        let output = run(&settings, &ramp);

        let frame = Frame::new(40.0 + index as f32 * (size + gap), 52.0, size, size * 1.2);
        let ticks = [(-1.0, "−1"), (0.0, "0"), (1.0, "1")];
        let x = Axis::linear(-RANGE, RANGE).ticks(ticks).title("input");
        let y = Axis::linear(-1.35, 1.35).ticks(ticks);
        let mut plot = svg.plot(frame, x, y);
        plot.title(title);
        if index == 0 {
            plot.label(
                (-RANGE, 1.35),
                (0.0, -8.0),
                "output",
                "muted small",
                Anchor::Start,
            );
        }
        plot.line([(-RANGE, -RANGE), (RANGE, RANGE)], "ref thin");
        plot.line(staircase(&ramp, &output), "output");
    }
    svg
}

/// The corners of a step function sampled at `x`: one point either side of every jump.
fn staircase(x: &[f32], y: &[f32]) -> Vec<(f32, f32)> {
    let mut points = vec![(x[0], y[0])];
    for i in 1..x.len() {
        if y[i] != y[i - 1] {
            points.push((x[i], y[i - 1]));
            points.push((x[i], y[i]));
        }
    }
    points.push((x[x.len() - 1], y[y.len() - 1]));
    points
}

#[derive(Clone, Copy, PartialEq)]
enum Filter {
    LowPass,
    HighPass,
}

/// Measured Tone responses at four cutoffs, the other filter at its most open setting.
fn tone(filter: Filter) -> Svg {
    let (cutoffs, labels, title, other) = match filter {
        Filter::LowPass => (
            [200.0, 1_000.0, 5_000.0, 20_000.0],
            ["200 Hz", "1 kHz", "5 kHz", "20 kHz"],
            "Low-pass (12 dB/octave), high-pass at 5 Hz",
            5.0,
        ),
        Filter::HighPass => (
            [10.0, 100.0, 500.0, 2_000.0],
            ["10 Hz", "100 Hz", "500 Hz", "2 kHz"],
            "High-pass (6 dB/octave), low-pass at 20 kHz",
            20_000.0,
        ),
    };
    let settings_for = |cutoff: f32| {
        let mut settings = Settings::default();
        settings.tone.enabled = true;
        (settings.tone.low_pass_hz, settings.tone.high_pass_hz) = match filter {
            Filter::LowPass => (cutoff, other),
            Filter::HighPass => (other, cutoff),
        };
        settings
    };
    let frequencies = log_frequencies(10.0, 23_500.0, 10.0);

    let mut svg = Svg::new(
        720.0,
        340.0,
        &format!("Measured Tone response at 48 kHz: {}", title.to_lowercase()),
    );
    let legend: Vec<(&str, &str)> = RAMP.iter().copied().zip(labels).collect();
    svg.legend(56.0, 24.0, &legend);
    let frame = Frame::new(56.0, 62.0, 648.0, 226.0);
    let x = Axis::log(10.0, 24_000.0)
        .ticks([
            (10.0, "10"),
            (20.0, "20"),
            (50.0, "50"),
            (100.0, "100"),
            (200.0, "200"),
            (500.0, "500"),
            (1_000.0, "1k"),
            (2_000.0, "2k"),
            (5_000.0, "5k"),
            (10_000.0, "10k"),
            (20_000.0, "20k"),
        ])
        .title("frequency (Hz)");
    let y = Axis::linear(-48.0, 3.0)
        .ticks(db_ticks(&[0.0, -12.0, -24.0, -36.0, -48.0]))
        .title("gain (dB)");
    let mut plot = svg.plot(frame, x, y);
    plot.title(title);
    plot.hline(-3.0, "ref thin");
    // Where no curve passes just below the line: the far left for low-passes, the upper mids for
    // high-passes.
    let note_at = match filter {
        Filter::LowPass => 10.0,
        Filter::HighPass => 5_500.0,
    };
    plot.label(
        (note_at, -3.0),
        (4.0, 14.0),
        "−3 dB",
        "muted small",
        Anchor::Start,
    );
    for ((&cutoff, label), class) in cutoffs.iter().zip(labels).zip(RAMP) {
        let mut process = |signal: &mut [f32]| {
            let mut processor = BitSfx::new(SR);
            processor.process(&mut [signal], &settings_for(cutoff));
        };
        let response = frequency_response(&frequencies, &mut process);
        plot.line(response, class);
        let at_cutoff = frequency_response(&[cutoff], &mut process)[0];
        plot.dots([at_cutoff], class, 4.5);
        let (offset, anchor) = match filter {
            Filter::LowPass => ((-8.0, 18.0), Anchor::End),
            Filter::HighPass => ((8.0, 18.0), Anchor::Start),
        };
        plot.label(at_cutoff, offset, label, "small", anchor);
    }
    svg
}

/// A 1 kHz sine held at 8 kHz: the staircase, and the images the hold folds around every
/// multiple of the rate.
fn rate_reduction() -> Svg {
    const RATE: f32 = 8_000.0;
    let mut settings = Settings::default();
    settings.rate.enabled = true;
    settings.rate.rate_hz = RATE;
    let input = sine(1_000.0, 0.8, SR as usize, SR);
    let output = run(&settings, &input);

    let mut svg = Svg::new(
        720.0,
        440.0,
        "A 1 kHz sine at 48 kHz through Rate at 8 kHz: each value is held for six samples, and \
         the spectrum gains images of the tone around 8, 16 and 24 kHz",
    );
    svg.legend(56.0, 24.0, &[("input", "Input"), ("output", "Output")]);

    const FRAMES: usize = 96;
    let frame = Frame::new(56.0, 64.0, 648.0, 120.0);
    let ticks = (0..=FRAMES).step_by(16).map(|i| (i as f32, i.to_string()));
    let x = Axis::linear(-0.5, FRAMES as f32 - 0.5)
        .ticks(ticks)
        .title("sample");
    let y = Axis::linear(-1.0, 1.0).ticks([(-1.0, "−1"), (0.0, "0"), (1.0, "1")]);
    let mut plot = svg.plot(frame, x, y);
    plot.title_left("Rate 8 kHz: a new sample every 6");
    plot.line(indexed(&input[..FRAMES]), "input thin");
    let steps: Vec<f32> = (0..FRAMES).map(|i| i as f32).collect();
    plot.line(staircase(&steps, &output[..FRAMES]), "output");

    // Strongest bin in each 50 Hz column, so the lines show at any width.
    let spectrum = spectrum(&output, SR);
    let reference = spectrum.magnitude_at(1_000.0);
    let columns = (spectrum.magnitudes.len() / 50).max(1);
    let points: Vec<(f32, f32)> = spectrum
        .magnitudes
        .chunks(50)
        .take(columns)
        .enumerate()
        .map(|(column, bins)| {
            let peak = bins.iter().copied().fold(0.0, f32::max);
            let hz = (column * 50 + 25) as f32 * spectrum.bin_hz;
            (hz, to_db(peak / reference).max(-80.0))
        })
        .collect();
    let frame = Frame::new(56.0, 248.0, 648.0, 140.0);
    let x = Axis::linear(0.0, 24_000.0)
        .ticks((0..=6).map(|k| {
            let hz = k as f32 * 4_000.0;
            (hz, format!("{}k", k * 4))
        }))
        .title("frequency (Hz)");
    let y = Axis::linear(-80.0, 6.0)
        .ticks(db_ticks(&[0.0, -20.0, -40.0, -60.0, -80.0]))
        .title("level against the tone (dB)");
    let mut plot = svg.plot(frame, x, y);
    plot.title("Images at 8k ± 1k, 16k ± 1k, 24k − 1k");
    for multiple in [8_000.0, 16_000.0] {
        plot.vline(multiple, "ref thin");
    }
    plot.line(points, "output");
    svg
}

//! Tumeric Acid: the ladder's curve as Resonance goes up, notes brightening by themselves over
//! a song's bars, accents in a row, and the editor. The sounds play through `acid_core::Synth`.

use std::io;

use acid_synth::acid_core::filter::response_db;
use acid_synth::acid_core::{Patch, Synth};
use acid_synth::{AcidParams, editor, presets};
use analysis::spectrum;

use crate::chart::{Axis, Frame, Svg, db_ticks};
use crate::instrument::{self, mix};
use crate::output::{Output, factory_preset};
use crate::signals::{SR, log_sweep};

pub fn generate(out: &Output) -> io::Result<()> {
    out.svg("acid-filter.svg", filter())?;
    out.svg("acid-motion.svg", motion()?)?;
    out.svg("acid-accents.svg", accents())?;
    let params = factory_preset(presets::factory(), SCREENSHOT_PRESET, |preset| {
        AcidParams::with_defaults(&presets::patch(preset))
    })?;
    out.screenshot("acid-synth-editor.png", editor::SIZE, |ctx, setter| {
        editor::draw(ctx, &params, setter);
    })
}

/// Both motions, Follow and Drive at work.
const SCREENSHOT_PRESET: &str = "Psy Lead";

/// The ladder at 800 Hz with Resonance at 0, 60 and 100 %.
fn filter() -> Svg {
    let mut svg = Svg::new(
        720.0,
        250.0,
        "The filter's response at 800 Hz for three resonances",
    );
    svg.legend(
        56.0,
        22.0,
        &[("r0", "Resonance 0 %"), ("r1", "60 %"), ("r3", "100 %")],
    );
    let frame = Frame::new(56.0, 42.0, 620.0, 160.0);
    let x = Axis::log(20.0, 20_000.0)
        .ticks([(100.0, "100 Hz"), (1_000.0, "1 kHz"), (10_000.0, "10 kHz")])
        .title("frequency");
    let y = Axis::linear(-60.0, 20.0).ticks(db_ticks(&[-60.0, -40.0, -20.0, 0.0, 20.0]));
    let mut plot = svg.plot(frame, x, y);
    for (resonance, class) in [(0.0, "r0"), (0.6, "r1"), (1.0, "r3")] {
        let curve = log_sweep(300).map(|hz| (hz, response_db(800.0, resonance, hz).max(-60.0)));
        plot.line(curve, class);
    }
    svg
}

/// How bright each beat's first note is over 64 bars: the same key all the way, no automation.
fn motion() -> io::Result<Svg> {
    let mut svg = Svg::new(
        720.0,
        250.0,
        "The brightness of a repeated note over 64 bars with the presets Long Climb and Psy Lead",
    );
    svg.legend(
        56.0,
        22.0,
        &[("output", "Long Climb"), ("input", "Psy Lead")],
    );
    let frame = Frame::new(56.0, 42.0, 620.0, 160.0);
    let x = Axis::linear(0.0, 64.0)
        .ticks([
            (0.0, "1"),
            (16.0, "17"),
            (32.0, "33"),
            (48.0, "49"),
            (64.0, "65"),
        ])
        .title("bar");
    let y = Axis::log(300.0, 5_000.0).ticks([
        (500.0, "500 Hz"),
        (1_000.0, "1 kHz"),
        (2_000.0, "2 kHz"),
        (4_000.0, "4 kHz"),
    ]);
    let mut plot = svg.plot(frame, x, y);
    for (name, class) in [("Psy Lead", "input"), ("Long Climb", "output")] {
        let mut patch = Patch::default();
        factory_preset(presets::factory(), name, |preset| {
            patch = presets::patch(preset);
            AcidParams::default()
        })?;
        let points: Vec<(f32, f32)> = (0..=255)
            .map(|beat| {
                let mut synth = Synth::new(SR);
                synth.set_patch(&patch);
                synth.set_transport(145.0, Some(beat as f64));
                let stereo = instrument::play(&mut synth, &[(45, 0.8, 0.0, 0.1)], 0.1, None);
                let spectrum = spectrum(&mix(stereo, 0.5), SR);
                (beat as f32 / 4.0, spectrum_centre(&spectrum))
            })
            .collect();
        plot.line(points, class);
    }
    Ok(svg)
}

/// The centre of what is above the note's lowest harmonics, in Hz.
fn spectrum_centre(spectrum: &analysis::Spectrum) -> f32 {
    let bins = spectrum.bin_of(300.0)..spectrum.bin_of(12_000.0);
    let (weighted, total) = bins.fold((0.0, 0.0), |(weighted, total), bin| {
        let power = spectrum.magnitudes[bin].powi(2);
        (weighted + power * bin as f32, total + power)
    });
    weighted / total * spectrum.bin_hz
}

/// Eight 16ths on one key, the middle four accented.
fn accents() -> Svg {
    let mut svg = Svg::new(
        720.0,
        220.0,
        "Eight notes of which the third to the sixth are accented: louder and spikier",
    );
    let mut patch = Patch {
        accent: 1.0,
        ..Patch::default()
    };
    patch.filter.cutoff_hz = 300.0;
    let step = 60.0 / 145.0 / 4.0;
    let notes: Vec<_> = (0..8)
        .map(|i| {
            let velocity = if (2..6).contains(&i) { 1.0 } else { 0.7 };
            (40, velocity, i as f32 * step, 0.6 * step)
        })
        .collect();
    let mut synth = Synth::new(SR);
    synth.set_patch(&patch);
    let signal = mix(instrument::play(&mut synth, &notes, 8.0 * step, None), 0.5);
    let frame = Frame::new(56.0, 24.0, 620.0, 150.0);
    let x = Axis::linear(0.0, 8.0)
        .ticks([
            (0.5, "1"),
            (1.5, "2"),
            (2.5, "3 accent"),
            (3.5, "4 accent"),
            (4.5, "5 accent"),
            (5.5, "6 accent"),
            (6.5, "7"),
            (7.5, "8"),
        ])
        .title("16ths");
    let y = Axis::linear(-1.0, 1.0).ticks([(-1.0, "-1"), (0.0, "0"), (1.0, "1")]);
    let mut plot = svg.plot(frame, x, y);
    let points = signal
        .iter()
        .enumerate()
        .step_by(4)
        .map(|(i, &sample)| (i as f32 / SR / step, sample));
    plot.line(points, "output");
    svg
}

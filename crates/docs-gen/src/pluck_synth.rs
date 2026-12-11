//! Tumeric Pluck: the strokes' waveforms and spectra, tuning and decay across the keyboard,
//! damping and stiffness measured against their design, the release, courses, tremolo picking,
//! the bodies, the sympathetic strings, and the editor. Everything plays through
//! `pluck_core::Synth`.

use std::io;

use analysis::{key_hz, peak, to_db};
use pluck_synth::pluck_core::body::response_db;
use pluck_synth::pluck_core::dispersion::partial_ratio;
use pluck_synth::pluck_core::loss::damping_hz;
use pluck_synth::pluck_core::{Body, Excitation, Patch, SympatheticSet, Synth};
use pluck_synth::{PluckParams, editor, presets};

use crate::chart::{Anchor, Axis, Frame, Key, RAMP, Svg, db_ticks, harmonic_ticks};
use crate::instrument::{self, mix};
use crate::output::{Output, factory_preset};
use crate::signals::{SR, harmonic_levels, magnitude_at, slope, window};

pub fn generate(out: &Output) -> io::Result<()> {
    out.svg("pluck-waveforms.svg", waveforms())?;
    out.svg("pluck-position.svg", position())?;
    out.svg("pluck-hardness.svg", hardness())?;
    out.svg("pluck-tuning.svg", tuning())?;
    out.svg("pluck-decay.svg", decay())?;
    out.svg("pluck-damping.svg", damping())?;
    out.svg("pluck-stiffness.svg", stiffness())?;
    out.svg("pluck-release.svg", release())?;
    out.svg("pluck-courses.svg", courses())?;
    out.svg("pluck-tremolo.svg", tremolo())?;
    out.svg("pluck-body.svg", bodies())?;
    out.svg("pluck-sympathetic.svg", sympathetic())?;
    let params = factory_preset(presets::factory(), SCREENSHOT_PRESET, |preset| {
        PluckParams::with_defaults(&presets::patch(preset))
    })?;
    out.screenshot("pluck-synth-editor.png", editor::SIZE, |ctx, setter| {
        editor::draw(ctx, &params, setter);
    })
}

/// Shows the most at work: a strike, triple courses, stiffness, the box body and the open
/// strings.
const SCREENSHOT_PRESET: &str = "Hammered Dulcimer";

/// The init patch, velocity ignored, no body or open strings.
fn plain() -> Patch {
    let mut patch = Patch::default();
    patch.excitation.velocity = 0.0;
    patch
}

/// Plays `key` from the start, lets go after `hold` seconds and returns `seconds` of the mono
/// output.
fn play(patch: &Patch, key: u8, hold: f32, seconds: f32) -> Vec<f32> {
    play_with(Synth::new(SR), patch, key, hold, seconds)
}

fn play_with(mut synth: Synth, patch: &Patch, key: u8, hold: f32, seconds: f32) -> Vec<f32> {
    synth.set_patch(patch);
    let stereo = instrument::play(&mut synth, &[(key, 1.0, 0.0, hold)], seconds, Some(64));
    mix(stereo, 0.5)
}

/// The strongest component within `cents` of `around`, refined by golden-section search.
fn precise_hz(signal: &[f32], around: f64, cents: f64) -> f64 {
    let ratio = (cents / 1200.0).exp2();
    let (low, high) = (around / ratio, around * ratio);
    let steps = 30;
    let best = (0..=steps)
        .map(|i| low * (high / low).powf(i as f64 / steps as f64))
        .max_by(|a, b| magnitude_at(signal, *a).total_cmp(&magnitude_at(signal, *b)))
        .unwrap_or(around);
    let span = (high / low).powf(1.0 / steps as f64);
    let (mut a, mut b) = (best / span, best * span);
    for _ in 0..30 {
        let c = b - 0.618 * (b - a);
        let d = a + 0.618 * (b - a);
        if magnitude_at(signal, c) > magnitude_at(signal, d) {
            b = d;
        } else {
            a = c;
        }
    }
    0.5 * (a + b)
}

/// T60 of the component at `hz` from the slope of its level from `from` to `to` seconds.
fn t60(signal: &[f32], hz: f64, from: f32, to: f32) -> f32 {
    let length = (8.0 / hz as f32).max(0.05);
    let mut points = Vec::new();
    let mut t = from;
    while t + length <= to {
        let level = to_db(magnitude_at(window(signal, t, length), hz) as f32);
        points.push((t, level));
        t += 0.01;
    }
    -60.0 / slope(&points)
}

fn cents(measured: f64, expected: f64) -> f32 {
    (1200.0 * (measured / expected).log2()) as f32
}

fn key_ticks() -> [(f32, &'static str); 7] {
    [
        (28.0, "E1"),
        (40.0, "E2"),
        (52.0, "E3"),
        (64.0, "E4"),
        (76.0, "E5"),
        (88.0, "E6"),
        (100.0, "E7"),
    ]
}

/// The first periods of a soft pluck, a plectrum and a strike on A2, as the bridge feels them.
fn waveforms() -> Svg {
    let mut svg = Svg::new(
        720.0,
        250.0,
        "The first three periods of a soft pluck, a plectrum and a hammer on A2",
    );
    svg.text(
        16.0,
        22.0,
        "the first three periods on A2 (110 Hz) from the stroke, position 15 %: the force on the bridge",
        "muted small",
        Anchor::Start,
    );
    let cases = [
        ("Soft finger, Hardness 0", Excitation::Pluck, 0.0, 0.001),
        ("Plectrum, Hardness 100 %", Excitation::Pluck, 1.0, 0.001),
        ("Hammer, 0.5 ms", Excitation::Strike, 0.5, 0.0005),
    ];
    let width = 210.0;
    for (index, (title, mode, hardness, strike_width)) in cases.into_iter().enumerate() {
        let mut patch = plain();
        patch.excitation.mode = mode;
        patch.excitation.hardness = hardness;
        patch.excitation.strike_width = strike_width;
        patch.string.decay = 4.0;
        let signal = play(&patch, 45, 0.1, 0.1);
        let period = SR / 110.0;
        let part = &signal[..(3.0 * period) as usize];
        let top = peak(part).max(1e-6);
        let points: Vec<(f32, f32)> = part
            .iter()
            .enumerate()
            .map(|(i, &s)| (i as f32 / period, s / top))
            .collect();
        let frame = Frame::new(28.0 + index as f32 * (width + 28.0), 60.0, width, 140.0);
        let x = Axis::linear(0.0, 3.0)
            .ticks([(0.0, "0"), (1.0, "1"), (2.0, "2"), (3.0, "3")])
            .title("periods");
        let y = Axis::linear(-1.1, 1.1).ticks([(0.0, "")]);
        let mut plot = svg.plot(frame, x, y);
        plot.title_left(title);
        plot.line(points, "output");
    }
    svg
}

/// Harmonic levels early in a note, in dB re the strongest, 1..=`count`.
fn early_harmonics(signal: &[f32], f0: f32, count: usize) -> Vec<(f32, f32)> {
    harmonic_levels(window(signal, 0.02, 0.4), f0, count)
}

/// Plucked at 1/5 and at 1/3 of the string: the comb removes every harmonic with a node there.
fn position() -> Svg {
    let mut svg = Svg::new(
        720.0,
        250.0,
        "Harmonics of plucks at a fifth and a third of the string, measured against the theory",
    );
    svg.legend(
        56.0,
        22.0,
        &[("output", "measured"), ("input", "|sin(πnβ)| / n")],
    );
    let width = 300.0;
    for (index, (title, beta)) in [("Position 20 %", 0.2f32), ("Position 33 %", 1.0 / 3.0)]
        .into_iter()
        .enumerate()
    {
        let mut patch = plain();
        patch.excitation.position = beta;
        patch.excitation.hardness = 1.0;
        patch.string.damping = 0.1;
        patch.string.decay = 4.0;
        let measured = early_harmonics(&play(&patch, 45, 1.0, 1.0), 110.0, 16);
        let theory: Vec<f32> = (1..=16)
            .map(|n| (std::f32::consts::PI * n as f32 * beta).sin().abs() / n as f32)
            .collect();
        let top = theory.iter().copied().fold(0.0, f32::max);
        let theory: Vec<(f32, f32)> = theory
            .iter()
            .enumerate()
            .map(|(i, &level)| ((i + 1) as f32, to_db(level / top).max(-60.0)))
            .collect();
        let frame = Frame::new(56.0 + index as f32 * (width + 48.0), 62.0, width, 130.0);
        let x = Axis::linear(0.4, 16.6)
            .ticks(harmonic_ticks(16, 5))
            .title("harmonic");
        let y = Axis::linear(-60.0, 0.0).ticks(db_ticks(&[-60.0, -40.0, -20.0, 0.0]));
        let mut plot = svg.plot(frame, x, y);
        plot.title_left(title);
        plot.stems_from(-60.0, &measured, "output");
        plot.marks(&theory, "input", 6.0);
        plot.dots(measured.iter().copied(), "output", 2.5);
    }
    svg
}

/// A stroke to chart: its label, mode, hardness and hammer width.
type Stroke = (&'static str, Excitation, f32, f32);

/// The harmonics' envelope for three hardnesses and three hammer widths.
fn hardness() -> Svg {
    let mut svg = Svg::new(
        720.0,
        270.0,
        "Harmonic levels of plucks of three hardnesses and strikes of three hammer widths",
    );
    let width = 300.0;
    let panels: [(&str, [Stroke; 3]); 2] = [
        (
            "Pluck: Hardness",
            [
                ("0 %", Excitation::Pluck, 0.0, 0.001),
                ("50 %", Excitation::Pluck, 0.5, 0.001),
                ("100 %", Excitation::Pluck, 1.0, 0.001),
            ],
        ),
        (
            "Strike: hammer width",
            [
                ("3 ms", Excitation::Strike, 0.0, 0.003),
                ("1 ms", Excitation::Strike, 0.0, 0.001),
                ("0.2 ms", Excitation::Strike, 0.0, 0.0002),
            ],
        ),
    ];
    for (index, (title, cases)) in panels.into_iter().enumerate() {
        let left = 56.0 + index as f32 * (width + 48.0);
        let labels: Vec<(&str, &str)> = cases
            .iter()
            .zip(RAMP)
            .map(|(case, class)| (class, case.0))
            .collect();
        svg.legend(left, 22.0, &labels);
        let frame = Frame::new(left, 62.0, width, 140.0);
        let x = Axis::linear(0.4, 32.6)
            .ticks(harmonic_ticks(32, 8))
            .title("harmonic of A2 (110 Hz)");
        let y = Axis::linear(-60.0, 0.0).ticks(db_ticks(&[-60.0, -40.0, -20.0, 0.0]));
        let mut plot = svg.plot(frame, x, y);
        plot.title_left(title);
        for ((_, mode, hardness, strike_width), class) in cases.into_iter().zip(RAMP) {
            let mut patch = plain();
            patch.excitation.mode = mode;
            patch.excitation.hardness = hardness;
            patch.excitation.strike_width = strike_width;
            // The comb's notches would hide the envelope: pluck right by the bridge.
            patch.excitation.position = 0.02;
            patch.string.damping = 0.0;
            patch.string.decay = 8.0;
            let levels = early_harmonics(&play(&patch, 45, 0.6, 0.6), 110.0, 32);
            plot.line(levels, class);
        }
    }
    svg
}

/// Measured tuning error over the keyboard, for one, two and three strings.
fn tuning() -> Svg {
    let mut svg = Svg::new(
        720.0,
        250.0,
        "Measured tuning error of every third key from E1 to E7, for one to three strings",
    );
    let classes = [RAMP[0], RAMP[1], RAMP[3]];
    svg.legend(
        56.0,
        22.0,
        &[
            (classes[0], "single"),
            (classes[1], "double"),
            (classes[2], "triple"),
            ("ref", "±2 cents"),
        ],
    );
    let frame = Frame::new(56.0, 58.0, 648.0, 140.0);
    let x = Axis::linear(26.0, 102.0)
        .ticks(key_ticks())
        .title("key, Detune 0, Damping 40 %, at 48 kHz");
    let y = Axis::linear(-2.5, 2.5)
        .ticks([
            (-2.0, "−2"),
            (-1.0, "−1"),
            (0.0, "0"),
            (1.0, "+1"),
            (2.0, "+2"),
        ])
        .title("cents from equal temperament");
    let mut plot = svg.plot(frame, x, y);
    plot.hline(2.0, "ref");
    plot.hline(-2.0, "ref");
    for (courses, class) in (1..=3).zip(classes) {
        let mut patch = plain();
        patch.string.courses = courses;
        patch.string.decay = 4.0;
        let points: Vec<(f32, f32)> = (28..=100)
            .step_by(3)
            .map(|key| {
                let signal = play(&patch, key, 1.2, 1.2);
                let expected = key_hz(key as f32) as f64;
                let measured = precise_hz(window(&signal, 0.1, 1.0), expected, 30.0);
                (key as f32, cents(measured, expected))
            })
            .collect();
        plot.line(points.iter().copied(), class);
        plot.dots(points, class, 2.5);
    }
    svg
}

/// The fundamental's measured T60 over the keyboard for three Decay settings.
fn decay() -> Svg {
    let mut svg = Svg::new(
        720.0,
        260.0,
        "Measured decay time of the fundamental over the keyboard for three Decay settings",
    );
    let settings = [0.5f32, 2.0, 8.0];
    let classes = [RAMP[0], RAMP[1], RAMP[3]];
    let labels: Vec<String> = settings.iter().map(|s| format!("Decay {s} s")).collect();
    let legend: Vec<(&str, &str)> = classes
        .iter()
        .zip(&labels)
        .map(|(class, label)| (*class, label.as_str()))
        .collect();
    svg.legend(56.0, 22.0, &legend);
    let frame = Frame::new(56.0, 58.0, 648.0, 150.0);
    let x = Axis::linear(26.0, 102.0)
        .ticks(key_ticks())
        .title("key, Damping 60 %");
    let y = Axis::log(0.25, 16.0)
        .ticks([
            (0.25, "0.25"),
            (0.5, "0.5"),
            (1.0, "1"),
            (2.0, "2"),
            (4.0, "4"),
            (8.0, "8"),
            (16.0, "16"),
        ])
        .title("T60 of the fundamental (s)");
    let mut plot = svg.plot(frame, x, y);
    for (setting, class) in settings.into_iter().zip(classes) {
        plot.line([(26.0, setting), (102.0, setting)], "ref");
        let mut patch = plain();
        patch.string.decay = setting;
        patch.string.damping = 0.6;
        let seconds = (0.6 * setting).clamp(0.4, 3.0);
        let points: Vec<(f32, f32)> = (28..=100)
            .step_by(6)
            .map(|key| {
                let signal = play(&patch, key, seconds + 0.1, seconds + 0.1);
                (
                    key as f32,
                    t60(&signal, key_hz(key as f32) as f64, 0.05, seconds),
                )
            })
            .collect();
        plot.dots(points, class, 3.0);
    }
    svg
}

/// Each partial's T60 on A2 against its frequency, measured, and the loss filter's design.
fn damping() -> Svg {
    let mut svg = Svg::new(
        720.0,
        280.0,
        "Measured decay time of each partial of A2 for four Damping settings, against the design",
    );
    let settings = [0.0f32, 0.4, 0.7, 1.0];
    let labels: Vec<String> = settings
        .iter()
        .map(|d| format!("Damping {:.0} %", d * 100.0))
        .collect();
    let mut legend: Vec<(Key, &str)> = RAMP
        .iter()
        .zip(&labels)
        .map(|(class, label)| (Key::Line(class), label.as_str()))
        .collect();
    legend.push((Key::Ring("ref"), "measured"));
    svg.legend_keys(56.0, 22.0, &legend);
    let frame = Frame::new(56.0, 58.0, 648.0, 170.0);
    let x = Axis::log(100.0, 4000.0)
        .ticks([
            (110.0, "110"),
            (220.0, "220"),
            (440.0, "440"),
            (880.0, "880"),
            (1760.0, "1760"),
            (3520.0, "3520"),
        ])
        .title("partial frequency (Hz), A2 with Decay 3 s");
    let y = Axis::log(0.02, 4.0)
        .ticks([
            (0.02, "0.02"),
            (0.1, "0.1"),
            (0.5, "0.5"),
            (1.0, "1"),
            (3.0, "3"),
        ])
        .title("T60 (s)");
    let mut plot = svg.plot(frame, x, y);
    let f0 = 110.0f32;
    for (damping, class) in settings.into_iter().zip(RAMP) {
        let rate = 20.0f32;
        let fd = damping_hz(damping);
        let design: Vec<(f32, f32)> = (0..=60)
            .map(|i| {
                let f = f0 * 36f32.powf(i as f32 / 60.0);
                (f, 60.0 / (rate * (1.0 + (f * f - f0 * f0) / (fd * fd))))
            })
            .collect();
        plot.line(design, class);
        let mut patch = plain();
        patch.string.decay = 3.0;
        patch.string.damping = damping;
        patch.excitation.hardness = 1.0;
        patch.excitation.position = 0.02;
        let signal = play(&patch, 45, 2.0, 2.0);
        let measured: Vec<(f32, f32)> = [1usize, 2, 4, 8, 16, 32]
            .into_iter()
            .filter_map(|n| {
                let hz = n as f32 * f0;
                // Measured while the partial is well above the floor.
                let expected = 60.0 / (rate * (1.0 + (hz * hz - f0 * f0) / (fd * fd)));
                let to = (0.05 + 0.5 * expected).min(1.9);
                (to > 0.12).then(|| (hz, t60(&signal, hz as f64, 0.03, to)))
            })
            .collect();
        plot.rings(&measured, class, 3.5);
    }
    svg
}

/// How far each partial sits from the harmonic, measured on A3, for three values of B.
fn stiffness() -> Svg {
    let mut svg = Svg::new(
        720.0,
        270.0,
        "Measured stretch of the partials of A3 for three stiffness settings, against the formula",
    );
    let settings = [1e-4f32, 5e-4, 1.5e-3];
    let labels: Vec<String> = settings.iter().map(|b| format!("B = {b}")).collect();
    let mut legend: Vec<(Key, &str)> = [RAMP[0], RAMP[1], RAMP[3]]
        .iter()
        .zip(&labels)
        .map(|(class, label)| (Key::Line(class), label.as_str()))
        .collect();
    legend.push((Key::Ring("ref"), "measured"));
    svg.legend_keys(56.0, 22.0, &legend);
    let frame = Frame::new(56.0, 58.0, 648.0, 160.0);
    let x = Axis::linear(0.5, 12.5)
        .ticks(harmonic_ticks(12, 2))
        .title("partial of A3 (220 Hz)");
    let y = Axis::linear(-5.0, 160.0)
        .ticks([
            (0.0, "0"),
            (40.0, "40"),
            (80.0, "80"),
            (120.0, "120"),
            (160.0, "160"),
        ])
        .title("cents above n × the fundamental");
    let mut plot = svg.plot(frame, x, y);
    for (b, class) in settings.into_iter().zip([RAMP[0], RAMP[1], RAMP[3]]) {
        let formula: Vec<(f32, f32)> = (0..=110)
            .map(|i| {
                let n = 1.0 + i as f64 / 10.0;
                (n as f32, cents(partial_ratio(n, b as f64), n))
            })
            .collect();
        plot.line(formula, class);
        let mut patch = plain();
        patch.string.stiffness = b;
        patch.string.damping = 0.2;
        patch.string.decay = 4.0;
        patch.excitation.hardness = 1.0;
        patch.excitation.position = 0.07;
        let signal = play(&patch, 57, 1.0, 1.0);
        let part = window(&signal, 0.05, 0.9);
        let f0 = precise_hz(part, 220.0, 10.0);
        let measured: Vec<(f32, f32)> = (1..=12)
            .map(|n| {
                let around = f0 * partial_ratio(n as f64, b as f64);
                let hz = precise_hz(part, around, 20.0);
                (n as f32, cents(hz, n as f64 * f0))
            })
            .collect();
        plot.rings(&measured, class, 3.5);
    }
    svg
}

/// Level in dB every 5 ms over windows of `length` seconds.
fn level_track(signal: &[f32], length: f32) -> Vec<(f32, f32)> {
    let size = (length * SR) as usize;
    let hop = (0.005 * SR) as usize;
    (0..)
        .map(|i| i * hop)
        .take_while(|start| start + size <= signal.len())
        .map(|start| {
            let level = peak(&signal[start..start + size]);
            ((start + size / 2) as f32 / SR, to_db(level).max(-90.0))
        })
        .collect()
}

/// The level around note-off for two damper times and Let ring.
fn release() -> Svg {
    let mut svg = Svg::new(
        720.0,
        260.0,
        "Level of a note on A3 around its note-off with two release times and with Let ring",
    );
    let cases = [
        ("Release 50 ms", false, 0.05),
        ("Release 300 ms", false, 0.3),
        ("Let ring (Decay 2 s)", true, 0.3),
    ];
    let classes = [RAMP[3], RAMP[1], "input"];
    let legend: Vec<(&str, &str)> = classes
        .iter()
        .zip(&cases)
        .map(|(class, case)| (*class, case.0))
        .collect();
    svg.legend(56.0, 22.0, &legend);
    let frame = Frame::new(56.0, 58.0, 648.0, 150.0);
    let x = Axis::linear(0.0, 1.5)
        .ticks([(0.0, "0"), (0.5, "0.5"), (1.0, "1.0"), (1.5, "1.5")])
        .title("seconds; the key goes up at 0.5 s");
    let y = Axis::linear(-90.0, 0.0)
        .ticks(db_ticks(&[-90.0, -60.0, -30.0, 0.0]))
        .title("peak level (dBFS)");
    let mut plot = svg.plot(frame, x, y);
    plot.vline(0.5, "axis");
    for ((_, let_ring, time), class) in cases.into_iter().zip(classes) {
        let mut patch = plain();
        patch.release.let_ring = let_ring;
        patch.release.time = time;
        let signal = play(&patch, 57, 0.5, 1.5);
        plot.line(level_track(&signal, 0.01), class);
    }
    svg
}

/// The fundamental's level over time on one, two and three strings 4 cents apart.
fn courses() -> Svg {
    let mut svg = Svg::new(
        720.0,
        250.0,
        "Level of the fundamental of A4 over time on one, two and three strings four cents apart",
    );
    let classes = [RAMP[0], RAMP[1], RAMP[3]];
    svg.legend(
        56.0,
        22.0,
        &[
            (classes[0], "single"),
            (classes[1], "double"),
            (classes[2], "triple"),
        ],
    );
    let frame = Frame::new(56.0, 58.0, 648.0, 140.0);
    let x = Axis::linear(0.0, 3.0)
        .ticks([(0.0, "0"), (1.0, "1"), (2.0, "2"), (3.0, "3")])
        .title("seconds; Decay 4 s, Detune 4 cents");
    let y = Axis::linear(-60.0, 0.0)
        .ticks(db_ticks(&[-60.0, -40.0, -20.0, 0.0]))
        .title("level of 440 Hz re its start (dB)");
    let mut plot = svg.plot(frame, x, y);
    for (courses, class) in (1..=3).zip(classes) {
        let mut patch = plain();
        patch.string.courses = courses;
        patch.string.detune = 4.0;
        patch.string.decay = 4.0;
        let signal = play(&patch, 69, 3.0, 3.0);
        let levels: Vec<(f32, f32)> = (0..120)
            .map(|i| {
                let t = i as f32 * 0.025;
                (
                    t + 0.025,
                    magnitude_at(window(&signal, t, 0.05), 440.0) as f32,
                )
            })
            .collect();
        let start = levels[0].1.max(1e-9);
        plot.line(
            levels
                .iter()
                .map(|&(t, level)| (t, to_db(level / start).max(-60.0))),
            class,
        );
    }
    svg
}

/// A held note picked in sixteenths and thirty-seconds at 120 BPM.
fn tremolo() -> Svg {
    let mut svg = Svg::new(
        720.0,
        280.0,
        "Waveform of a held note picked in tremolo, synced to 120 BPM, plain and humanized",
    );
    let cases = [
        ("1/16 at 120 BPM, Humanize 0", 0.25f32, 0.0f32),
        ("1/32 at 120 BPM, Humanize 100 %", 0.125, 1.0),
    ];
    for (index, (title, beats, humanize)) in cases.into_iter().enumerate() {
        let mut patch = plain();
        patch.excitation.hardness = 0.9;
        patch.string.decay = 1.5;
        patch.tremolo.enabled = true;
        patch.tremolo.sync = true;
        patch.tremolo.beats = beats;
        patch.tremolo.humanize = humanize;
        let mut synth = Synth::new(SR);
        synth.set_tempo(120.0);
        let signal = play_with(synth, &patch, 64, 1.0, 1.0);
        let top = peak(&signal).max(1e-6);
        // The waveform's peaks every millisecond, both ways.
        let points: Vec<(f32, f32)> = signal
            .chunks(48)
            .enumerate()
            .flat_map(|(i, chunk)| {
                let t = i as f32 * 0.001;
                let high = chunk.iter().copied().fold(f32::MIN, f32::max) / top;
                let low = chunk.iter().copied().fold(f32::MAX, f32::min) / top;
                [(t, high), (t + 0.0005, low)]
            })
            .collect();
        let frame = Frame::new(56.0, 46.0 + index as f32 * 115.0, 648.0, 70.0);
        let mut x = Axis::linear(0.0, 1.0).ticks((0..=8).map(|i| {
            let t = i as f32 * 0.125;
            (t, format!("{t:.3}"))
        }));
        if index == 1 {
            x = x.title("seconds; the grid is a sixteenth (125 ms)");
        }
        let y = Axis::linear(-1.05, 1.05).ticks([(0.0, "")]);
        let mut plot = svg.plot(frame, x, y);
        plot.title_left(title);
        plot.line(points, "output");
    }
    svg
}

/// The four bodies' responses.
fn bodies() -> Svg {
    let mut svg = Svg::new(
        720.0,
        270.0,
        "Frequency response of the four bodies, 40 Hz to 8 kHz",
    );
    let names = ["Lute", "Harp", "Box", "Bass"];
    let classes = [RAMP[1], "input", RAMP[0], RAMP[3]];
    let legend: Vec<(&str, &str)> = classes.iter().copied().zip(names).collect();
    svg.legend(56.0, 22.0, &legend);
    let frame = Frame::new(56.0, 58.0, 648.0, 160.0);
    let x = Axis::log(40.0, 8000.0)
        .ticks([
            (50.0, "50"),
            (100.0, "100"),
            (200.0, "200"),
            (500.0, "500"),
            (1000.0, "1k"),
            (2000.0, "2k"),
            (5000.0, "5k"),
        ])
        .title("frequency (Hz)");
    let y = Axis::linear(-12.0, 12.0)
        .ticks(db_ticks(&[-12.0, -6.0, 0.0, 6.0, 12.0]))
        .title("gain at Amount 100 % (dB)");
    let mut plot = svg.plot(frame, x, y);
    plot.hline(0.0, "axis");
    for (body, class) in [Body::Lute, Body::Harp, Body::Box, Body::Bass]
        .into_iter()
        .zip(classes)
    {
        let points = (0..=300).map(|i| {
            let hz = 40.0 * 200f32.powf(i as f32 / 300.0);
            (hz, response_db(body, hz).clamp(-12.0, 12.0))
        });
        plot.line(points, class);
    }
    svg
}

/// What rings after a damped G2, with the open strings and without.
fn sympathetic() -> Svg {
    let mut svg = Svg::new(
        720.0,
        270.0,
        "Spectrum of what rings on after a damped G2, with sympathetic strings tuned in fifths from G and without",
    );
    svg.legend(
        56.0,
        22.0,
        &[("output", "Amount 100 %"), ("input", "Amount 0")],
    );
    let frame = Frame::new(56.0, 58.0, 648.0, 160.0);
    let x = Axis::log(80.0, 1400.0)
        .ticks([
            (98.0, "G2"),
            (196.0, "G3"),
            (294.0, "D4"),
            (392.0, "G4"),
            (587.0, "D5"),
            (784.0, "G5"),
            (1175.0, "D6"),
        ])
        .title("frequency; G2 is held for 0.5 s and damped in 30 ms, measured 0.2 – 0.8 s later");
    let y = Axis::linear(-120.0, -20.0)
        .ticks(db_ticks(&[-120.0, -90.0, -60.0, -30.0]))
        .title("level (dBFS)");
    let mut plot = svg.plot(frame, x, y);
    for (amount, class) in [(0.0f32, "input"), (1.0, "output")] {
        let mut patch = plain();
        patch.string.decay = 3.0;
        patch.release.time = 0.03;
        patch.sympathetic.amount = amount;
        patch.sympathetic.root = 7;
        patch.sympathetic.set = SympatheticSet::Fifths;
        let signal = play(&patch, 43, 0.5, 1.3);
        let tail = window(&signal, 0.7, 0.6);
        let points = (0..=400).map(|i| {
            let hz = 80.0 * 17.5f32.powf(i as f32 / 400.0);
            (hz, to_db(magnitude_at(tail, hz as f64) as f32).max(-120.0))
        });
        plot.line(points, class);
    }
    svg
}

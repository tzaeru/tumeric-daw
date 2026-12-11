//! Tumeric Sub: the sine's harmonics against a saw's, mixes of the waves, Phantom keeping a
//! round bass even through a small speaker, the filters' responses, the LFO waves and the
//! editor. Sounds are measured through `sub_core::Synth`; the waveforms and the filter curves
//! come from sub-core's own drawing helpers, as in the editor.

use std::io;

use analysis::{Spectrum, rms, spectrum, to_db};
use fx_core::svf::{FilterMode, MultiCoefficients, MultiFilter, Slope};
use sub_synth::sub_core::{
    self, EnvelopePatch, FilterSlope, LfoRoute, LfoTarget, LfoWave, Patch, SourcePatch, Synth,
};
use sub_synth::{SubParams, editor, presets};

use crate::chart::{Anchor, Axis, Frame, RAMP, Svg, db_ticks, frequency_axis, harmonic_ticks};
use crate::instrument::{self, mix};
use crate::output::{Output, factory_preset};
use crate::signals::{SR, log_sweep, magnitude_at, window};
/// The lowest frequency of the small speaker the Phantom charts assume, a laptop's.
const SPEAKER_HZ: f32 = 180.0;

pub fn generate(out: &Output) -> io::Result<()> {
    out.svg("sub-harmonics.svg", harmonics())?;
    out.svg("sub-waves.svg", waves())?;
    out.svg("sub-phantom.svg", phantom_evenness())?;
    out.svg("sub-phantom-spectrum.svg", phantom_spectrum())?;
    out.svg("sub-filters.svg", filters())?;
    out.svg("sub-lfo-waves.svg", lfo_waves())?;
    let params = factory_preset(presets::factory(), SCREENSHOT_PRESET, |preset| {
        SubParams::with_defaults(&presets::patch(preset))
    })?;
    out.screenshot("sub-synth-editor.png", editor::SIZE, |ctx, setter| {
        editor::draw(ctx, &params, setter);
    })
}

/// The bass the synth is for: a sine and its sub, drive, both filters and Phantom at work.
const SCREENSHOT_PRESET: &str = "Cozy Sub";

const GATE: EnvelopePatch = EnvelopePatch {
    attack: 0.001,
    decay: 0.0,
    sustain: 1.0,
    release: 0.01,
};

/// The init patch reduced to what `edit` sets: no wave, the low-pass wide open without key
/// tracking, a gate envelope, velocity ignored, unity level.
fn bare(edit: impl FnOnce(&mut Patch)) -> Patch {
    let mut patch = Patch::default();
    patch.source.saw = 0.0;
    patch.low_pass.cutoff_hz = 20_000.0;
    patch.low_pass.key_tracking = 0.0;
    patch.low_pass.resonance = 0.0;
    patch.amp.envelope = GATE;
    patch.amp.velocity = 0.0;
    patch.level = 1.0;
    edit(&mut patch);
    patch
}

/// Holds `key` at full velocity for `seconds` and returns (L + R) / 2, so a centred voice
/// reads at its own level.
fn play(patch: &Patch, key: u8, seconds: f32) -> Vec<f32> {
    let mut synth = Synth::new(SR);
    synth.set_patch(patch);
    let notes = [(key, 1.0, 0.0, f32::INFINITY)];
    mix(instrument::play(&mut synth, &notes, seconds, Some(64)), 0.5)
}

/// The steady part of a note: one second from 0.2 s.
fn steady(signal: &[f32]) -> &[f32] {
    window(signal, 0.2, 1.0)
}

/// What a small speaker leaves of a signal: a 24 dB Butterworth high-pass at `SPEAKER_HZ`, as
/// the factory-preset tests use.
fn small_speaker(signal: &[f32]) -> Vec<f32> {
    let coefficients =
        MultiCoefficients::new(FilterMode::HighPass, Slope::Db24, SPEAKER_HZ, 0.0, SR);
    let mut filter = MultiFilter::default();
    signal
        .iter()
        .map(|&x| filter.process(x, &coefficients))
        .collect()
}

/// Levels of harmonics 1..=`count` of `f0` in dB re the fundamental, floored at -60 dB.
fn harmonic_levels(signal: &[f32], f0: f32, count: usize) -> Vec<(f32, f32)> {
    let levels: Vec<f32> = (1..=count)
        .map(|n| magnitude_at(signal, (n as f32 * f0) as f64) as f32)
        .collect();
    let fundamental = levels[0].max(1e-9);
    levels
        .iter()
        .enumerate()
        .map(|(i, &level)| ((i + 1) as f32, to_db(level / fundamental).max(-60.0)))
        .collect()
}

/// The sine at three Harmonics settings on A2, measured, against a saw on the same note.
fn harmonics() -> Svg {
    let mut svg = Svg::new(
        720.0,
        250.0,
        "The first 16 harmonics of the sine at Harmonics 25, 50 and 100 %, measured on A2, against a saw's",
    );
    svg.legend(56.0, 22.0, &[("output", "sine"), ("input", "saw")]);
    svg.text(
        704.0,
        22.0,
        "measured on A2 (110 Hz), in dB re each one's fundamental",
        "muted small",
        Anchor::End,
    );
    let saw = harmonic_levels(
        steady(&play(&bare(|p| p.source.saw = 1.0), 45, 1.2)),
        110.0,
        16,
    );
    let width = 190.0;
    for (index, setting) in [0.25f32, 0.5, 1.0].into_iter().enumerate() {
        let patch = bare(|p| {
            p.source.sine = 1.0;
            p.source.harmonics = setting;
        });
        let measured = harmonic_levels(steady(&play(&patch, 45, 1.2)), 110.0, 16);
        let frame = Frame::new(56.0 + index as f32 * (width + 40.0), 62.0, width, 130.0);
        let x = Axis::linear(0.4, 16.6)
            .ticks(harmonic_ticks(16, 4))
            .title("harmonic");
        let y = Axis::linear(-60.0, 0.0).ticks(db_ticks(&[-60.0, -40.0, -20.0, 0.0]));
        let mut plot = svg.plot(frame, x, y);
        plot.title_left(&format!("Harmonics {:.0} %", setting * 100.0));
        plot.stems_from(-60.0, &measured, "output");
        plot.marks(&saw, "input", 4.5);
        plot.dots(measured.iter().copied(), "output", 2.5);
    }
    svg
}

/// Two cycles of three mixes, drawn by `sub_core::waveform` as the editor's preview is.
fn waves() -> Svg {
    let mut svg = Svg::new(
        720.0,
        230.0,
        "Two cycles each of a sine at Harmonics 50 %, half triangle and half square, and a saw with a sub an octave down",
    );
    svg.text(
        16.0,
        22.0,
        "two cycles of the note's waveform from sub_core::waveform, the editor's preview; level as played, before the filters",
        "muted small",
        Anchor::Start,
    );
    let cases = [
        (
            "Sine 100 %, Harmonics 50 %",
            SourcePatch {
                saw: 0.0,
                sine: 1.0,
                harmonics: 0.5,
                ..SourcePatch::default()
            },
        ),
        (
            "Triangle 50 % + Square 50 %",
            SourcePatch {
                saw: 0.0,
                triangle: 0.5,
                square: 0.5,
                ..SourcePatch::default()
            },
        ),
        (
            "Saw 80 % + Sub 50 %, −1 oct",
            SourcePatch {
                saw: 0.8,
                sub: 0.5,
                ..SourcePatch::default()
            },
        ),
    ];
    let width = 196.0;
    for (index, (title, source)) in cases.into_iter().enumerate() {
        let points = 600;
        let wave = sub_core::waveform(&source, 2, points);
        let frame = Frame::new(44.0 + index as f32 * (width + 38.0), 62.0, width, 120.0);
        let x = Axis::linear(0.0, 2.0)
            .ticks([(0.0, "0"), (1.0, "1"), (2.0, "2")])
            .title("cycles");
        let y = Axis::linear(-1.5, 1.5).ticks([(-1.0, "−1"), (0.0, "0"), (1.0, "1")]);
        let mut plot = svg.plot(frame, x, y);
        plot.title_left(title);
        let line = wave
            .iter()
            .enumerate()
            .map(|(i, &s)| (2.0 * i as f32 / points as f32, s));
        plot.line(line, "output");
    }
    svg
}

/// A round bass: a sine with a little colour under a 400 Hz low-pass that does not follow the
/// keyboard, Phantom at `amount` for a 180 Hz speaker.
fn round_bass(amount: f32) -> Patch {
    bare(|p| {
        p.source.sine = 1.0;
        p.source.harmonics = 0.2;
        p.low_pass.cutoff_hz = 400.0;
        p.phantom.amount = amount;
        p.phantom.speaker_hz = SPEAKER_HZ;
    })
}

/// The steady level of a note in dBFS, at full range or through the small speaker.
fn note_level(patch: &Patch, key: u8, through_speaker: bool) -> f32 {
    let signal = play(patch, key, 1.4);
    let signal = if through_speaker {
        small_speaker(&signal)
    } else {
        signal
    };
    to_db(rms(steady(&signal)))
}

fn bass_key_ticks() -> [(f32, &'static str); 5] {
    [
        (28.0, "E1"),
        (33.0, "A1"),
        (40.0, "E2"),
        (45.0, "A2"),
        (52.0, "E3"),
    ]
}

/// Every note from E1 to E3 of the round bass through a 180 Hz speaker, with Phantom and
/// without, against the full-range level.
fn phantom_evenness() -> Svg {
    let mut svg = Svg::new(
        720.0,
        270.0,
        "Level of every note from E1 to E3 of a round bass through a small speaker, with Phantom at 100 % and off, against its full-range level",
    );
    svg.legend(
        56.0,
        22.0,
        &[
            ("ref", "full range"),
            ("input", "small speaker, Phantom off"),
            ("output", "small speaker, Phantom 100 %"),
        ],
    );
    let frame = Frame::new(56.0, 64.0, 648.0, 150.0);
    let x = Axis::linear(27.5, 52.5)
        .ticks(bass_key_ticks())
        .title("note, through a 24 dB high-pass at 180 Hz standing in for a laptop speaker");
    let y = Axis::linear(-50.0, 0.0)
        .ticks(db_ticks(&[-50.0, -40.0, -30.0, -20.0, -10.0, 0.0]))
        .title("RMS level (dBFS)");
    let mut plot = svg.plot(frame, x, y);
    let (off, on) = (round_bass(0.0), round_bass(1.0));
    let mut full = Vec::new();
    let mut without = Vec::new();
    let mut with = Vec::new();
    for key in 28..=52u8 {
        let k = key as f32;
        let reference = note_level(&off, key, false);
        full.push((k, reference));
        without.push((k, note_level(&off, key, true)));
        with.push((k, note_level(&on, key, true)));
    }
    plot.line(without.iter().copied(), "input");
    plot.dots(without, "input", 2.5);
    plot.line(with.iter().copied(), "output");
    plot.dots(with, "output", 2.5);
    // On top: through the speaker with Phantom, the notes lie on their full-range level.
    plot.line(full, "ref");
    svg
}

/// The strongest bin in each of `columns` log-spaced columns from `low` to `high`, in dBFS,
/// no lower than `floor`.
fn log_peak_hold(
    spectrum: &Spectrum,
    low: f32,
    high: f32,
    columns: usize,
    floor: f32,
) -> Vec<(f32, f32)> {
    let edge = |i: usize| low * (high / low).powf(i as f32 / columns as f32);
    (0..columns)
        .map(|i| {
            let (from, to) = (spectrum.bin_of(edge(i)), spectrum.bin_of(edge(i + 1)));
            let strongest = spectrum.magnitudes[from..=to.max(from)]
                .iter()
                .copied()
                .fold(0.0, f32::max);
            let centre = (edge(i) * edge(i + 1)).sqrt();
            (centre, to_db(strongest).max(floor))
        })
        .collect()
}

/// E1 of the round bass through the small speaker, with and without Phantom.
fn phantom_spectrum() -> Svg {
    let mut svg = Svg::new(
        720.0,
        270.0,
        "Spectrum of the round bass on E1 through a small speaker, with Phantom at 100 % and off, with the speaker's band shaded",
    );
    svg.legend(
        56.0,
        22.0,
        &[("input", "Phantom off"), ("output", "Phantom 100 %")],
    );
    let frame = Frame::new(56.0, 64.0, 648.0, 150.0);
    let x = Axis::log(30.0, 2_000.0)
        .ticks([
            (41.2, "E1"),
            (50.0, ""),
            (100.0, "100"),
            (180.0, "180"),
            (200.0, ""),
            (500.0, "500"),
            (1_000.0, "1k"),
            (2_000.0, "2k"),
        ])
        .title("frequency (Hz); E1 is 41.2 Hz, through a 24 dB high-pass at 180 Hz");
    let y = Axis::linear(-100.0, 0.0)
        .ticks(db_ticks(&[-100.0, -80.0, -60.0, -40.0, -20.0, 0.0]))
        .title("level (dBFS)");
    let mut plot = svg.plot(frame, x, y);
    // Where Phantom puts its harmonics: from the speaker's frequency to 2.5 octaves above.
    let top = SPEAKER_HZ * 2f32.powf(2.5);
    plot.bands(&[SPEAKER_HZ, top]);
    plot.label(
        ((SPEAKER_HZ * top).sqrt(), 0.0),
        (0.0, -8.0),
        "Phantom's band, 180 Hz to 1 kHz",
        "muted small",
        Anchor::Middle,
    );
    // Phantom off on top: below the band both are the same.
    for (amount, class) in [(1.0, "output"), (0.0, "input")] {
        let signal = small_speaker(&play(&round_bass(amount), 28, 1.4));
        let spectrum = spectrum(steady(&signal), SR);
        plot.line(log_peak_hold(&spectrum, 30.0, 2_000.0, 500, -100.0), class);
    }
    svg
}

/// Both filters at rest at C4, where key tracking does nothing and the knobs read as set.
fn filters() -> Svg {
    let mut svg = Svg::new(
        720.0,
        280.0,
        "Response of the high-pass and low-pass together at C4 for four settings",
    );
    let init = Patch::default();
    let mut resonant = Patch::default();
    resonant.low_pass.cutoff_hz = 800.0;
    resonant.low_pass.resonance = 0.7;
    let mut bump = Patch::default();
    bump.low_pass.slope = FilterSlope::Db12;
    bump.low_pass.cutoff_hz = 3_000.0;
    bump.low_pass.resonance = 0.0;
    bump.high_pass.cutoff_hz = 120.0;
    bump.high_pass.resonance = 0.6;
    let pine_wind = presets::factory()
        .into_iter()
        .find(|preset| preset.name == "Pine Wind")
        .map(|preset| presets::patch(&preset))
        .expect("Pine Wind is a factory preset");
    let cases = [
        ("Init: 24 dB low-pass, 2 kHz, Res 10 %", init, "input"),
        ("24 dB low-pass, 800 Hz, Res 70 %", resonant, RAMP[1]),
        (
            "12 dB low-pass, 3 kHz; high-pass 120 Hz, Res 60 %",
            bump,
            RAMP[3],
        ),
        (
            "Pine Wind: high-pass 280 Hz, Res 15 %; 12 dB low-pass, 1.1 kHz, Res 40 %",
            pine_wind,
            RAMP[0],
        ),
    ];
    svg.legend(
        56.0,
        22.0,
        &[(cases[0].2, cases[0].0), (cases[1].2, cases[1].0)],
    );
    svg.legend(56.0, 42.0, &[(cases[2].2, cases[2].0)]);
    svg.legend(56.0, 62.0, &[(cases[3].2, cases[3].0)]);
    let frame = Frame::new(56.0, 84.0, 648.0, 150.0);
    let y = Axis::linear(-48.0, 24.0)
        .ticks(db_ticks(&[-48.0, -24.0, 0.0, 12.0, 24.0]))
        .title("gain (dB)");
    let mut plot = svg.plot(frame, frequency_axis(true), y);
    plot.hline(0.0, "axis");
    for (_, patch, class) in &cases {
        let points: Vec<(f32, f32)> = log_sweep(300)
            .map(|hz| {
                let db = sub_core::filter_response_db(patch, 60.0, hz, SR);
                (hz, db.clamp(-60.0, 30.0))
            })
            .collect();
        plot.line(points, class);
    }
    svg
}

/// The six LFO waves, measured as tremolo on a high sine.
fn lfo_waves() -> Svg {
    const RATE_HZ: f32 = 2.0;
    const CYCLES: f32 = 3.0;
    const KEY: u8 = 93; // A6
    let mut svg = Svg::new(
        720.0,
        300.0,
        "Three cycles of each of the six LFO waves, measured through the synth as tremolo on a high sine",
    );
    svg.text(
        16.0,
        22.0,
        "LFO 1 at 2 Hz on Level, depth 100 %, on a sine at A6: v = 2 × (its level re the same note without the LFO) − 1, every 2 ms",
        "muted small",
        Anchor::Start,
    );
    let tone = bare(|p| p.source.sine = 1.0);
    let seconds = CYCLES / RATE_HZ;
    let reference = play(&tone, KEY, seconds);
    let waves = [
        ("Sine", LfoWave::Sine),
        ("Triangle", LfoWave::Triangle),
        ("Saw", LfoWave::Saw),
        ("Square", LfoWave::Square),
        ("Random", LfoWave::Random),
        ("Drift", LfoWave::Drift),
    ];
    let (width, gap) = (194.0, 33.0);
    for (index, (name, wave)) in waves.into_iter().enumerate() {
        let mut patch = tone;
        let lfo = &mut patch.lfos[0];
        lfo.wave = wave;
        lfo.rate_hz = RATE_HZ;
        lfo.routes[0] = LfoRoute {
            target: LfoTarget::Level,
            depth: 1.0,
        };
        let moved = play(&patch, KEY, seconds);
        let step = (0.002 * SR) as usize;
        let values: Vec<(f32, f32)> = moved
            .chunks(step)
            .zip(reference.chunks(step))
            .enumerate()
            .map(|(i, (moved, still))| {
                let energy = |s: &[f32]| s.iter().map(|x| x * x).sum::<f32>();
                let level = (energy(moved) / energy(still).max(1e-12)).sqrt();
                let time = (i as f32 + 0.5) * step as f32 / SR;
                (time * RATE_HZ, 2.0 * level - 1.0)
            })
            .collect();
        let (column, row) = (index % 3, index / 3);
        let frame = Frame::new(
            48.0 + column as f32 * (width + gap),
            62.0 + row as f32 * 118.0,
            width,
            70.0,
        );
        let mut x =
            Axis::linear(0.0, CYCLES).ticks([(0.0, "0"), (1.0, "1"), (2.0, "2"), (3.0, "3")]);
        if row == 1 {
            x = x.title("cycles");
        }
        let y = Axis::linear(-1.15, 1.15).ticks([(-1.0, "−1"), (0.0, "0"), (1.0, "1")]);
        let mut plot = svg.plot(frame, x, y);
        plot.title_left(name);
        plot.line(values, "output");
    }
    svg
}

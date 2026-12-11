//! Tumeric Chip: the waveforms and their spectra, the aliasing measurement behind the
//! oversampling factor, the SID envelope, the filter's curves and responses, frame stepping,
//! the arpeggio, drum mode, and the editor. Everything plays through `chip_core::Synth`.

use std::io;

use analysis::{Spectrum, key_hz, spectrum, to_db};
use chip_core::envelope::{CLOCK_HZ, RATE_PERIODS, attack_seconds, fall_seconds};
use chip_core::filter::response_db;
use chip_core::{
    Chord, EnvelopePatch, FrameRate, Model, Modes, OSCILLATOR_GAIN, Patch, PlayMode, Synth,
    Waveform, oversampling_for,
};
use chip_synth::{ChipParams, editor, presets};

use crate::chart::{Anchor, Axis, Frame, Key, RAMP, Svg, db_ticks, envelope_chart};
use crate::instrument::{self, Note};
use crate::output::{Output, factory_preset};
use crate::signals::{SR, crossings, log_sweep, window};

pub fn generate(out: &Output) -> io::Result<()> {
    out.svg("chip-waveforms.svg", waveforms())?;
    out.svg("chip-spectra.svg", spectra())?;
    out.svg("chip-aliasing.svg", aliasing())?;
    out.svg("chip-envelope.svg", envelope())?;
    out.svg("chip-cutoff.svg", cutoff())?;
    out.svg("chip-filter.svg", filter())?;
    out.svg("chip-models.svg", models())?;
    out.svg("chip-frames.svg", frames())?;
    out.svg("chip-arpeggio.svg", arpeggio())?;
    out.svg("chip-drum.svg", drum())?;
    let params = factory_preset(presets::factory(), SCREENSHOT_PRESET, |preset| {
        ChipParams::with_defaults(&presets::patch(preset))
    })?;
    out.screenshot("chip-synth-editor.png", editor::SIZE, |ctx, setter| {
        editor::draw(ctx, &params, setter);
    })
}

/// Shows most of the editor at work: two pulses through the filter, the sweep, vibrato and an
/// attack wave.
const SCREENSHOT_PRESET: &str = "Bard Lead";

/// Oscillator 1 alone playing `waveform`, instant attack and full sustain.
fn single(waveform: Waveform) -> Patch {
    let mut patch = Patch::default();
    let oscillator = &mut patch.oscillators[0];
    oscillator.waveform = waveform;
    oscillator.envelope = EnvelopePatch {
        attack: 0,
        decay: 0,
        sustain: 15,
        release: 0,
    };
    patch
}

/// Plays `notes` and returns `seconds` of the left output.
fn play_with(mut synth: Synth, patch: &Patch, notes: &[Note], seconds: f32) -> Vec<f32> {
    synth.set_patch(patch);
    let [left, _] = instrument::play(&mut synth, notes, seconds, Some(64));
    left
}

fn play(patch: &Patch, notes: &[Note], seconds: f32) -> Vec<f32> {
    play_with(Synth::new(SR), patch, notes, seconds)
}

fn hold(patch: &Patch, key: u8, seconds: f32) -> Vec<f32> {
    play(patch, &[(key, 1.0, 0.0, f32::INFINITY)], seconds)
}

/// One second from 0.2 s: 1 Hz bins.
fn steady_spectrum(signal: &[f32]) -> Spectrum {
    spectrum(window(signal, 0.2, 1.0), SR)
}

/// The frequency of each cycle, at the cycle's middle: (seconds, Hz).
fn cycle_frequencies(signal: &[f32]) -> Vec<(f32, f32)> {
    crossings(signal)
        .windows(2)
        .map(|pair| {
            let middle = (pair[0] + pair[1]) / 2.0 / SR as f64;
            (middle as f32, (SR as f64 / (pair[1] - pair[0])) as f32)
        })
        .collect()
}

/// One cycle of every waveform at A2, as the synth outputs it.
fn waveforms() -> Svg {
    let mut svg = Svg::new(
        720.0,
        320.0,
        "One cycle of each of the eight waveforms at A2, as the synth outputs them",
    );
    svg.text(
        16.0,
        22.0,
        "one cycle from phase 0 at A2 (110 Hz), pulse width 30 %, as the synth outputs it (the DC \
         blocker shifts the pulses down)",
        "muted small",
        Anchor::Start,
    );
    let names = [
        "Triangle",
        "Saw",
        "Pulse",
        "Noise",
        "Tri+Saw",
        "Tri+Pulse",
        "Saw+Pulse",
        "Tri+Saw+Pulse",
    ];
    let (width, height) = (152.0, 96.0);
    for (index, waveform) in Waveform::ALL.into_iter().enumerate() {
        let mut patch = single(waveform);
        patch.oscillators[0].pulse_width = 0.3;
        let signal = hold(&patch, 45, 0.6);
        // 55 whole cycles in, plus the decimator's delay: the cycle starts at phase 0.
        let start = (0.5 * SR) as usize + Synth::new(SR).latency_samples() as usize;
        let period = (SR / 110.0) as usize;
        let points: Vec<(f32, f32)> = signal[start..start + period]
            .iter()
            .enumerate()
            .map(|(i, &s)| (i as f32 / period as f32, s / OSCILLATOR_GAIN))
            .collect();
        let (row, column) = (index / 4, index % 4);
        let frame = Frame::new(
            28.0 + column as f32 * (width + 24.0),
            56.0 + row as f32 * (height + 46.0),
            width,
            height,
        );
        let x = Axis::linear(0.0, 1.0).ticks([(0.0, ""), (0.5, ""), (1.0, "")]);
        let y = Axis::linear(-1.6, 1.6).ticks([(0.0, "")]);
        let mut plot = svg.plot(frame, x, y);
        plot.title_left(names[index]);
        plot.line(points, "output");
    }
    svg
}

/// Measured harmonics against the textbook series for the plain waveforms.
fn spectra() -> Svg {
    let cases = [
        (Waveform::Saw, 0.5, "Saw: every harmonic, 1/n"),
        (Waveform::Triangle, 0.5, "Triangle: odd harmonics, 1/n²"),
        (Waveform::Pulse, 0.5, "Pulse 50 %: odd harmonics, 1/n"),
        (Waveform::Pulse, 0.25, "Pulse 25 %: every fourth missing"),
    ];
    let mut svg = Svg::new(
        720.0,
        348.0,
        "Measured harmonics of four waveforms against their Fourier series",
    );
    svg.legend(
        56.0,
        22.0,
        &[("output", "measured"), ("input", "Fourier series")],
    );
    let (width, height) = (300.0, 92.0);
    for (index, (waveform, width_setting, title)) in cases.into_iter().enumerate() {
        let mut patch = single(waveform);
        patch.oscillators[0].pulse_width = width_setting;
        let spectrum = steady_spectrum(&hold(&patch, 45, 1.3));
        let fundamental = spectrum.magnitude_at(110.0);
        let measured: Vec<(f32, f32)> = (1..=16)
            .map(|n| {
                let level = spectrum.magnitude_at(110.0 * n as f32) / fundamental;
                (n as f32, to_db(level).max(-60.0))
            })
            .collect();
        let theory: Vec<(f32, f32)> = (1..=16)
            .map(|n| {
                let n = n as f32;
                let level = match waveform {
                    Waveform::Triangle if (n as u32).is_multiple_of(2) => 0.0,
                    Waveform::Triangle => 1.0 / (n * n),
                    Waveform::Saw => 1.0 / n,
                    _ => {
                        let pi = std::f32::consts::PI;
                        (pi * n * width_setting).sin().abs() / n / (pi * width_setting).sin()
                    }
                };
                (n, to_db(level).max(-60.0))
            })
            .collect();
        let (row, column) = (index / 2, index % 2);
        let frame = Frame::new(
            56.0 + column as f32 * (width + 48.0),
            62.0 + row as f32 * (height + 52.0),
            width,
            height,
        );
        let mut x = Axis::linear(0.4, 16.6).ticks((1..=16).map(|n| {
            let label = if n % 2 == 1 || n == 16 {
                n.to_string()
            } else {
                String::new()
            };
            (n as f32, label)
        }));
        if row == 1 {
            x = x.title("harmonic");
        }
        let y = Axis::linear(-60.0, 0.0).ticks(db_ticks(&[-60.0, -40.0, -20.0, 0.0]));
        let mut plot = svg.plot(frame, x, y);
        plot.title_left(title);
        plot.stems_from(-60.0, &measured, "output");
        plot.marks(&theory, "input", 6.0);
        plot.dots(measured.iter().copied(), "output", 2.5);
    }
    svg
}

/// The worst alias below 20 kHz for a sawtooth, per note and oversampling factor.
fn aliasing() -> Svg {
    let factors = [1, 2, 4, 8, 16, 32];
    let classes = ["input", "ref", RAMP[0], RAMP[1], RAMP[2], RAMP[3]];
    let keys: Vec<u8> = (60..=96).step_by(6).collect();
    let default = oversampling_for(SR);
    let mut svg = Svg::new(
        720.0,
        300.0,
        "Worst alias of a sawtooth against the note, for each oversampling factor",
    );
    let labels: Vec<String> = factors
        .iter()
        .map(|&factor| {
            if factor == default {
                format!("{factor}× (default)")
            } else {
                format!("{factor}×")
            }
        })
        .collect();
    let legend: Vec<(&str, &str)> = classes
        .iter()
        .zip(&labels)
        .map(|(class, label)| (*class, label.as_str()))
        .collect();
    svg.legend(56.0, 22.0, &legend);
    let frame = Frame::new(56.0, 58.0, 648.0, 180.0);
    let x = Axis::linear(59.0, 97.0)
        .ticks([(60.0, "C4"), (72.0, "C5"), (84.0, "C6"), (96.0, "C7")])
        .title("sawtooth note at 48 kHz (C4 is 262 Hz, C7 2093 Hz)");
    let y = Axis::linear(-80.0, -10.0)
        .ticks(db_ticks(&[-80.0, -60.0, -40.0, -20.0]))
        .title("worst alias re the fundamental (dB)");
    let mut plot = svg.plot(frame, x, y);
    plot.hline(-60.0, "axis");
    for (factor, class) in factors.into_iter().zip(classes) {
        let points: Vec<(f32, f32)> = keys
            .iter()
            .map(|&key| {
                let signal = play_with(
                    Synth::with_oversampling(SR, factor),
                    &single(Waveform::Saw),
                    &[(key, 1.0, 0.0, f32::INFINITY)],
                    1.3,
                );
                let level = worst_alias_db(&steady_spectrum(&signal), key_hz(key as f32));
                (key as f32, level)
            })
            // Below -80 dB the aliases sink under the measurement's own floor.
            .filter(|&(_, level)| level >= -80.0)
            .collect();
        plot.line(points, class);
    }
    svg
}

/// The strongest component 20 Hz – 20 kHz more than 25 Hz from any harmonic, re the
/// fundamental.
fn worst_alias_db(spectrum: &Spectrum, fundamental: f32) -> f32 {
    let reference = spectrum.magnitude_at(fundamental);
    let worst = (20..20_000)
        .map(|hz| hz as f32)
        .filter(|&hz| {
            let harmonic = (hz / fundamental).round().max(1.0) * fundamental;
            (hz - harmonic).abs() > 25.0
        })
        .map(|hz| spectrum.magnitudes[spectrum.bin_of(hz)])
        .fold(0.0, f32::max);
    to_db(worst / reference)
}

/// A square's envelope through attack, decay to sustain 8 and release, with the counter values
/// where decay and release slow down.
fn envelope() -> Svg {
    let envelope = EnvelopePatch {
        attack: 7,
        decay: 9,
        sustain: 8,
        release: 9,
    };
    let mut patch = single(Waveform::Pulse);
    patch.oscillators[0].envelope = envelope;
    // C6 tuned to 1 kHz: each millisecond window holds one cycle.
    patch.oscillators[0].fine_cents = -78.69;
    let hold_until = 0.4;
    let signal = play(&patch, &[(84, 1.0, 0.0, hold_until)], 1.25);
    let full = analysis::rms(window(&hold(&single(Waveform::Pulse), 84, 0.2), 0.1, 0.05));
    let measured: Vec<(f32, f32)> = signal
        .chunks(48)
        .enumerate()
        .map(|(i, chunk)| ((i as f32 + 0.5) / 1000.0, analysis::rms(chunk) / full))
        .collect();
    let sustain = envelope.sustain_counter();
    let attack = attack_seconds(envelope.attack) as f32;
    let decay = fall_seconds(envelope.decay, 255, sustain) as f32;
    let release = fall_seconds(envelope.release, sustain, 0) as f32;
    let stages = [
        (0.0, attack, "attack 7"),
        (attack, attack + decay, "decay 9"),
        (attack + decay, hold_until, "sustain 8"),
        (hold_until, hold_until + release, "release 9"),
    ];
    let period = RATE_PERIODS[envelope.release as usize] as f64 / CLOCK_HZ;
    let title = format!(
        "Measured envelope: a linear attack, then decay and release at {:.2} ms per step, \
         slowing at counter 93, 54, 26, 14 and 6",
        period * 1000.0
    );
    envelope_chart(
        &title,
        &measured,
        &stages,
        &[(0.0, "0"), (0.5, "0.5"), (1.0, "1")],
        &[-60.0, -40.0, -20.0, 0.0],
        |plot| {
            for counter in [93, 54, 26, 14, 6] {
                let db = to_db(counter as f32 / 255.0);
                let at = hold_until + fall_seconds(envelope.release, sustain, counter) as f32;
                plot.line([(at, db), (at + 0.1, db)], "ref");
                plot.label(
                    (at + 0.1, db),
                    (4.0, 4.0),
                    &format!("{counter}"),
                    "muted small",
                    Anchor::Start,
                );
            }
        },
    )
}

/// The cutoff each model gives each register value.
fn cutoff() -> Svg {
    let mut svg = Svg::new(
        720.0,
        260.0,
        "Cutoff against the cutoff register for the 6581 and the 8580",
    );
    svg.legend(56.0, 22.0, &[("output", "6581"), ("input", "8580")]);
    let frame = Frame::new(56.0, 58.0, 648.0, 150.0);
    let x = Axis::linear(0.0, 2047.0)
        .ticks([0, 256, 512, 768, 1024, 1280, 1536, 1792, 2047].map(|r| (r as f32, r.to_string())))
        .title("cutoff register");
    let y = Axis::log(20.0, 20_000.0)
        .ticks([(100.0, "100"), (1_000.0, "1k"), (10_000.0, "10k")])
        .title("Hz");
    let mut plot = svg.plot(frame, x, y);
    for (model, class) in [(Model::Mos6581, "output"), (Model::Mos8580, "input")] {
        let points = (0..=256).map(|i| {
            let register = i as f32 * 2047.0 / 256.0;
            (register, model.cutoff_hz(register))
        });
        plot.line(points, class);
    }
    svg
}

/// Noise through each mode at 2 kHz on the 8580, measured, against the analogue prototype.
fn filter() -> Svg {
    let modes = [
        (
            "Low-pass",
            Modes {
                low: true,
                band: false,
                high: false,
            },
        ),
        (
            "Band-pass",
            Modes {
                low: false,
                band: true,
                high: false,
            },
        ),
        (
            "High-pass",
            Modes {
                low: false,
                band: false,
                high: true,
            },
        ),
        (
            "Low + high: notch",
            Modes {
                low: true,
                band: false,
                high: true,
            },
        ),
    ];
    let mut svg = Svg::new(
        720.0,
        250.0,
        "Measured responses of the four modes on the 8580 at 2 kHz, resonance 0 and 15, against \
         the analogue state-variable filter",
    );
    svg.legend_keys(
        56.0,
        22.0,
        &[
            (Key::Ring(RAMP[0]), "measured, resonance 0"),
            (Key::Ring(RAMP[3]), "measured, resonance 15"),
            (Key::Line("input"), "prototype"),
        ],
    );
    // Fresh synths play the same noise sequence, so filtered over dry is the response.
    let noise = |filtered: Option<(Modes, u8)>| {
        let mut patch = single(Waveform::Noise);
        if let Some((modes, resonance)) = filtered {
            patch.oscillators[0].filtered = true;
            patch.filter.model = Model::Mos8580;
            patch.filter.cutoff = 337.0;
            patch.filter.resonance = resonance;
            patch.filter.low_pass = modes.low;
            patch.filter.band_pass = modes.band;
            patch.filter.high_pass = modes.high;
        }
        spectrum(window(&hold(&patch, 96, 2.3), 0.3, 2.0), SR)
    };
    let band_power = |spectrum: &Spectrum, hz: f32| {
        let (lo, hi) = (spectrum.bin_of(hz * 0.97), spectrum.bin_of(hz * 1.03));
        spectrum.magnitudes[lo..=hi]
            .iter()
            .map(|m| m * m)
            .sum::<f32>()
            / (hi - lo + 1) as f32
    };
    let dry = noise(None);
    let frequencies: Vec<f32> = (0..=20)
        .map(|i| 50.0 * 300f32.powf(i as f32 / 20.0))
        .collect();
    let cutoff_hz = Model::Mos8580.cutoff_hz(337.0);
    let width = 144.0;
    for (index, (title, modes)) in modes.into_iter().enumerate() {
        let frame = Frame::new(56.0 + index as f32 * (width + 24.0), 62.0, width, 130.0);
        let x = Axis::log(20.0, 20_000.0)
            .ticks([(100.0, "100"), (1_000.0, "1k"), (10_000.0, "10k")])
            .title("Hz");
        let ticks = if index == 0 {
            db_ticks(&[-36.0, -24.0, -12.0, 0.0, 12.0])
        } else {
            [-36.0, -24.0, -12.0, 0.0, 12.0]
                .map(|db| (db, String::new()))
                .to_vec()
        };
        let y = Axis::linear(-40.0, 12.0).ticks(ticks);
        let mut plot = svg.plot(frame, x, y);
        plot.title_left(title);
        for (resonance, class) in [(0, RAMP[0]), (15, RAMP[3])] {
            let q = Model::Mos8580.q(resonance);
            let prototype =
                log_sweep(120).map(|hz| (hz, response_db(modes, cutoff_hz, q, hz).max(-60.0)));
            plot.line(prototype, "input");
            let wet = noise(Some((modes, resonance)));
            let measured: Vec<(f32, f32)> = frequencies
                .iter()
                .map(|&hz| (hz, to_db(band_power(&wet, hz) / band_power(&dry, hz)) / 2.0))
                // Rings are not clipped to the frame.
                .filter(|&(_, db)| db >= -40.0)
                .collect();
            plot.rings(&measured, class, 2.5);
        }
    }
    svg
}

/// A triangle through each model's filter, wide open: the 6581 adds even harmonics.
fn models() -> Svg {
    let mut svg = Svg::new(
        720.0,
        230.0,
        "Harmonics of a full-level triangle through each model's open filter",
    );
    svg.legend(56.0, 22.0, &[("output", "6581"), ("input", "8580")]);
    let frame = Frame::new(56.0, 58.0, 648.0, 120.0);
    let x = Axis::linear(0.4, 10.6)
        .ticks((1..=10).map(|n| (n as f32, n.to_string())))
        .title("harmonic of A2 (110 Hz)");
    let y = Axis::linear(-100.0, 0.0)
        .ticks(db_ticks(&[-100.0, -80.0, -60.0, -40.0, -20.0, 0.0]))
        .title("dB re the fundamental");
    let mut plot = svg.plot(frame, x, y);
    for (model, class, offset) in [
        (Model::Mos6581, "output", -0.12),
        (Model::Mos8580, "input", 0.12),
    ] {
        let mut patch = single(Waveform::Triangle);
        patch.oscillators[0].filtered = true;
        patch.filter.model = model;
        patch.filter.cutoff = 2047.0;
        let spectrum = steady_spectrum(&hold(&patch, 45, 1.3));
        let fundamental = spectrum.magnitude_at(110.0);
        let points: Vec<(f32, f32)> = (1..=10)
            .map(|n| {
                let db = to_db(spectrum.magnitude_at(110.0 * n as f32) / fundamental);
                (n as f32 + offset, db.max(-100.0))
            })
            .collect();
        plot.stems_from(-100.0, &points, class);
        plot.dots(points, class, 2.5);
    }
    svg
}

/// A vibrato's pitch, cycle by cycle, stepping on PAL and NTSC frames or gliding when smooth.
fn frames() -> Svg {
    let mut svg = Svg::new(
        720.0,
        260.0,
        "A 4 Hz vibrato measured cycle by cycle at 50 Hz, 60 Hz and smooth",
    );
    let cases = [
        (FrameRate::Pal, "50 Hz (PAL)", "output"),
        (FrameRate::Ntsc, "60 Hz (NTSC)", RAMP[0]),
        (FrameRate::Smooth, "smooth", "input"),
    ];
    svg.legend(56.0, 22.0, &cases.map(|(_, name, class)| (class, name)));
    let frame = Frame::new(56.0, 58.0, 648.0, 150.0);
    let x = Axis::linear(0.0, 0.3)
        .ticks([0.0, 0.05, 0.1, 0.15, 0.2, 0.25, 0.3].map(|t| (t, format!("{t:.2}"))))
        .title("seconds into the note");
    let y = Axis::linear(-110.0, 110.0)
        .ticks([(-100.0, "−100"), (0.0, "0"), (100.0, "+100")])
        .title("cents from C6");
    let mut plot = svg.plot(frame, x, y);
    for (rate, _, class) in cases {
        let mut patch = single(Waveform::Triangle);
        patch.tricks.frame_rate = rate;
        patch.tricks.vibrato.cents = 100.0;
        patch.tricks.vibrato.hz = 4.0;
        patch.tricks.vibrato.delay = 0.0;
        let signal = hold(&patch, 84, 0.35);
        let points = cycle_frequencies(&signal)
            .into_iter()
            .filter(|&(t, _)| (0.004..=0.3).contains(&t))
            .map(|(t, hz)| (t, 1200.0 * (hz / key_hz(84.0)).log2()));
        plot.line(points, class);
    }
    svg
}

/// The arpeggio's pitch, cycle by cycle: a major chord on one key at 50 steps per second, and
/// four held keys at 25.
fn arpeggio() -> Svg {
    let mut svg = Svg::new(
        720.0,
        260.0,
        "The arpeggio measured cycle by cycle: a major chord from C4 at 50 Hz and four held keys at 25 Hz",
    );
    let cases = [
        (
            Chord::Major,
            50.0,
            vec![60],
            "major chord from C4, 50 Hz",
            "output",
        ),
        (
            Chord::Held,
            25.0,
            vec![60, 64, 67, 72],
            "held C4 E4 G4 C5, 25 Hz",
            RAMP[0],
        ),
    ];
    let legend: Vec<(&str, &str)> = cases.iter().map(|case| (case.4, case.3)).collect();
    svg.legend(56.0, 22.0, &legend);
    let frame = Frame::new(56.0, 58.0, 648.0, 150.0);
    let x = Axis::linear(0.0, 0.2)
        .ticks([0.0, 0.04, 0.08, 0.12, 0.16, 0.2].map(|t| (t, format!("{t:.2}"))))
        .title("seconds into the note");
    let y = Axis::linear(58.5, 73.5)
        .ticks([(60.0, "C4"), (64.0, "E4"), (67.0, "G4"), (72.0, "C5")])
        .title("key");
    let mut plot = svg.plot(frame, x, y);
    for (chord, hz, keys, _, class) in cases {
        let mut patch = single(Waveform::Triangle);
        patch.play.mode = PlayMode::Arpeggio;
        patch.play.arpeggio.chord = chord;
        patch.play.arpeggio.hz = hz;
        let notes: Vec<Note> = keys.iter().map(|&key| (key, 1.0, 0.0, 1.0)).collect();
        let signal = play(&patch, &notes, 0.25);
        let points = cycle_frequencies(&signal)
            .into_iter()
            .filter(|&(t, _)| (0.004..=0.2).contains(&t))
            .map(|(t, hz)| (t, 69.0 + 12.0 * (hz / 440.0).log2()));
        plot.line(points, class);
    }
    svg
}

/// One drum hit: the waveform, noise for the first frame, and the pitch falling in frame steps.
fn drum() -> Svg {
    let mut patch = single(Waveform::Triangle);
    patch.tricks.drum.enabled = true;
    patch.tricks.drum.drop_semitones = 24.0;
    patch.tricks.drum.time = 0.08;
    patch.tricks.drum.noise_frames = 1;
    patch.oscillators[0].envelope = EnvelopePatch {
        attack: 0,
        decay: 7,
        sustain: 0,
        release: 7,
    };
    let signal = hold(&patch, 48, 0.2);
    let mut svg = Svg::new(
        720.0,
        330.0,
        "A drum-mode hit on C3: a frame of noise, then a triangle falling two octaves in frame steps",
    );
    let frame = Frame::new(56.0, 44.0, 648.0, 110.0);
    let x = Axis::linear(0.0, 0.16)
        .ticks([0.0, 0.02, 0.04, 0.06, 0.08, 0.1, 0.12, 0.14, 0.16].map(|t| (t, String::new())));
    let y = Axis::linear(-1.4, 1.4).ticks([(0.0, "0")]);
    let mut plot = svg.plot(frame, x, y);
    let samples: Vec<(f32, f32)> = signal[..(0.16 * SR) as usize]
        .iter()
        .enumerate()
        .map(|(i, &s)| (i as f32 / SR, s / OSCILLATOR_GAIN))
        .collect();
    plot.line(samples, "output");
    plot.label(
        (0.01, 1.4),
        (0.0, -6.0),
        "noise",
        "muted small",
        Anchor::Middle,
    );
    let falling = "then the triangle, falling in frame steps";
    plot.label(
        (0.09, 1.4),
        (0.0, -6.0),
        falling,
        "muted small",
        Anchor::Middle,
    );

    let frame = Frame::new(56.0, 190.0, 648.0, 100.0);
    let x = Axis::linear(0.0, 0.16)
        .ticks([0.0, 0.02, 0.04, 0.06, 0.08, 0.1, 0.12, 0.14, 0.16].map(|t| (t, format!("{t:.2}"))))
        .title("seconds into the note (frames every 20 ms)");
    let y = Axis::linear(100.0, 560.0)
        .ticks([
            (131.0, "131"),
            (262.0, "262"),
            (392.0, "392"),
            (523.0, "523"),
        ])
        .title("Hz");
    let mut plot = svg.plot(frame, x, y);
    let pitch: Vec<(f32, f32)> = cycle_frequencies(&signal)
        .into_iter()
        .filter(|&(t, _)| (0.021..0.16).contains(&t))
        .collect();
    let expected: Vec<(f32, f32)> = (0..8)
        .flat_map(|frame| {
            let start = frame as f32 * 0.02;
            let progress = (start / 0.08).min(1.0);
            let hz = 130.81 * (4.0 + (1.0 - 4.0) * progress);
            [(start, hz), (start + 0.02, hz)]
        })
        .skip(2)
        .collect();
    plot.line(expected, "ref");
    plot.dots(pitch, "output", 2.5);
    svg
}

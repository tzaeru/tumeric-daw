//! Tumeric FM's voice features and factory presets, measured from rendered audio: pitch
//! envelope, LFO onset, glide, keyboard scaling, the voice filter, and what each factory preset
//! does.

use std::io;

use analysis::{from_db, key_hz, peak, rms, spectrum, to_db};
use fm_core::{ChainSelect, FilterPatch, FilterSlope, FilterType, VoiceMode, Waveform};
use fm_synth::presets::{self, Preset, PresetPatch};
use fm_synth::{FmParams, editor};

use crate::chart::{Anchor, Axis, Frame, RAMP, Svg, db_ticks, frequency_axis, seconds_ticks};
use crate::fm_synth::{bare, play, set_fixed};
use crate::output::{Output, factory_preset};
use crate::signals::{SR, crossings, log_sweep, windowed_pitch, windows};

pub fn generate(out: &Output) -> io::Result<()> {
    out.svg("fm-voice-pitch.svg", voice_pitch())?;
    out.svg("fm-key-scaling.svg", key_scaling())?;
    out.svg("fm-filter.svg", voice_filter())?;
    out.svg("fm-presets.svg", factory_presets())?;
    let params = factory_preset(presets::factory(), "Tine E-Piano", |preset| {
        FmParams::with_defaults(&preset.patch())
    })?;
    out.screenshot("fm-synth-editor.png", editor::SIZE, |ctx, setter| {
        editor::draw(ctx, &params, setter);
    })
}

fn factory(name: &str) -> Preset {
    presets::factory()
        .into_iter()
        .find(|preset| preset.name == name)
        .unwrap_or_else(|| panic!("no factory preset {name}"))
}

/// The frequency of a clean periodic signal cycle by cycle: (time, Hz) at the middle of each
/// cycle.
fn cycle_pitch(signal: &[f32]) -> Vec<(f32, f32)> {
    let crossings: Vec<f32> = crossings(signal).into_iter().map(|c| c as f32).collect();
    crossings
        .windows(2)
        .map(|pair| ((pair[0] + pair[1]) / 2.0 / SR, SR / (pair[1] - pair[0])))
        .collect()
}

fn semitones(hz: f32, reference: f32) -> f32 {
    12.0 * (hz / reference).log2()
}

/// Pitch over time for the pitch envelope, the LFO's delayed onset and a legato glide.
fn voice_pitch() -> Svg {
    const KEY: u8 = 57; // A3, 220 Hz
    let mut svg = Svg::new(
        720.0,
        520.0,
        "Measured pitch over time: the pitch envelope, the LFO's delay and fade-in, and a \
         legato glide up and back",
    );
    let panel = |index: usize| Frame::new(64.0, 40.0 + index as f32 * 164.0, 640.0, 112.0);

    // Pitch envelope: +12 st, 40 ms attack, 400 ms decay.
    let mut patch = bare();
    let envelope = &mut patch.voice.pitch_envelope;
    envelope.amount = 12.0;
    envelope.attack = 0.04;
    envelope.decay = 0.4;
    envelope.chains = ChainSelect::Both;
    let signal = play(&patch, &[(KEY, 1.0, 0.0, 0.7)], 0.7);
    let reference = key_hz(KEY as f32);
    let track: Vec<(f32, f32)> = cycle_pitch(&signal)
        .into_iter()
        .map(|(t, hz)| (t, semitones(hz, reference)))
        .collect();
    let x = Axis::linear(0.0, 0.7).ticks(seconds_ticks(0.7, 0.1));
    let y = Axis::linear(-1.0, 13.0)
        .ticks([(0.0, "0"), (6.0, "6"), (12.0, "12 st")])
        .title("semitones");
    let mut plot = svg.plot(panel(0), x, y);
    plot.title("Pitch envelope: +12 st, attack 40 ms, decay 400 ms");
    plot.vline(0.04, "axis");
    plot.vline(0.44, "axis");
    plot.line(track, "output");

    // LFO: 50 cents at 6 Hz, 300 ms delay, 400 ms fade.
    let mut patch = bare();
    let lfo = &mut patch.voice.lfo;
    lfo.rate_hz = 6.0;
    lfo.pitch_cents = 50.0;
    lfo.delay = 0.3;
    lfo.fade = 0.4;
    let signal = play(&patch, &[(KEY, 1.0, 0.0, 1.4)], 1.4);
    let track: Vec<(f32, f32)> = cycle_pitch(&signal)
        .into_iter()
        .map(|(t, hz)| (t, 100.0 * semitones(hz, reference)))
        .collect();
    let depth = |t: f32| 50.0 * ((t - 0.3) / 0.4).clamp(0.0, 1.0);
    let x = Axis::linear(0.0, 1.4).ticks(seconds_ticks(1.4, 0.2));
    let y = Axis::linear(-60.0, 60.0)
        .ticks([(-50.0, "−50"), (0.0, "0"), (50.0, "50 ct")])
        .title("cents");
    let mut plot = svg.plot(panel(1), x, y);
    plot.title("LFO: 50 cents at 6 Hz, delay 300 ms, fade 400 ms");
    let reach: Vec<f32> = (0..=140).map(|i| i as f32 / 100.0).collect();
    plot.line(reach.iter().map(|&t| (t, depth(t))), "ref thin");
    plot.line(reach.iter().map(|&t| (t, -depth(t))), "ref thin");
    plot.line(track, "output");

    // Legato glide: A3 held, E4 from 0.3 s to 0.7 s, 150 ms glide each way.
    let mut patch = bare();
    patch.voice.mode = VoiceMode::Legato;
    patch.voice.glide = 0.15;
    let signal = play(&patch, &[(KEY, 1.0, 0.0, 1.0), (64, 1.0, 0.3, 0.4)], 1.0);
    let track: Vec<(f32, f32)> = cycle_pitch(&signal)
        .into_iter()
        .map(|(t, hz)| (t, semitones(hz, reference)))
        .collect();
    let x = Axis::linear(0.0, 1.0)
        .ticks(seconds_ticks(1.0, 0.1))
        .title("seconds");
    let y = Axis::linear(-1.0, 8.0)
        .ticks([(0.0, "A3"), (7.0, "E4")])
        .title("note");
    let mut plot = svg.plot(panel(2), x, y);
    plot.title("Legato, glide 150 ms: E4 pressed over a held A3, then released");
    for t in [0.3, 0.7] {
        plot.vline(t, "axis");
    }
    plot.line(track, "output");
    svg
}

/// Keyboard scaling measured across the keyboard: level and envelope time against C4.
fn key_scaling() -> Svg {
    let keys: Vec<u8> = (12..=120).step_by(4).collect();
    let note_ticks = || {
        [
            (12.0, "C0"),
            (36.0, "C2"),
            (60.0, "C4"),
            (84.0, "C6"),
            (108.0, "C8"),
        ]
    };
    let mut svg = Svg::new(
        720.0,
        330.0,
        "Keyboard scaling measured at every fourth key: level in dB and envelope time \
         relative to C4, for several Key Level and Key Rate settings",
    );

    // Key Level: steady level of a sine carrier.
    let level_at = |key_level: f32, key: u8| {
        let mut patch = bare();
        patch.chains[0].carrier.key_level = key_level;
        let signal = play(&patch, &[(key, 1.0, 0.0, 0.3)], 0.3);
        to_db(rms(&signal[(0.1 * SR) as usize..]))
    };
    let mut plot = svg.plot(
        Frame::new(56.0, 64.0, 264.0, 200.0),
        Axis::linear(12.0, 120.0).ticks(note_ticks()).title("key"),
        Axis::linear(-26.0, 26.0)
            .ticks(db_ticks(&[24.0, 12.0, 0.0, -12.0, -24.0]))
            .title("level vs C4 (dB)"),
    );
    plot.title("Key Level");
    let levels = [-1.0, -0.5, 0.5, 1.0];
    for (key_level, class) in levels.into_iter().zip(RAMP) {
        let centre = level_at(key_level, 60);
        let curve: Vec<(f32, f32)> = keys
            .iter()
            .map(|&key| (key as f32, level_at(key_level, key) - centre))
            .collect();
        let end = curve[curve.len() - 1];
        plot.line(curve, class);
        plot.label(
            end,
            (4.0, 4.0),
            // As the knob shows it: dB per octave.
            &format!("{:+} dB", key_level * 6.0).replace('-', "−"),
            "small",
            Anchor::Start,
        );
    }

    // Key Rate: time for a 200 ms decay to reach -30 dB.
    let decay_time = |key_rate: f32, key: u8| {
        let mut patch = bare();
        let carrier = &mut patch.chains[0].carrier;
        // A fixed 2 kHz tone: the key still sets the scaling, and the level is easy to follow.
        set_fixed(carrier, 2_000.0);
        carrier.key_rate = key_rate;
        carrier.envelope.attack = 0.0;
        carrier.envelope.decay = 0.2;
        carrier.envelope.sustain = 0.0;
        let signal = play(&patch, &[(key, 1.0, 0.0, 4.0)], 4.0);
        let window = (0.001 * SR) as usize;
        let peaks: Vec<f32> = signal.chunks(window).map(peak).collect();
        let threshold = peak(&peaks[..5]) * from_db(-30.0);
        peaks
            .iter()
            .position(|&p| p < threshold)
            .unwrap_or(peaks.len()) as f32
            * 0.001
    };
    let mut plot = svg.plot(
        Frame::new(420.0, 64.0, 264.0, 200.0),
        Axis::linear(12.0, 120.0).ticks(note_ticks()).title("key"),
        Axis::linear(-4.4, 4.4)
            .ticks([
                (4.0, "×16"),
                (2.0, "×4"),
                (0.0, "×1"),
                (-2.0, "×¼"),
                (-4.0, "×1/16"),
            ])
            .title("envelope time vs C4"),
    );
    plot.title("Key Rate");
    for (key_rate, class) in [0.25, 0.5, 1.0].into_iter().zip(&RAMP[1..]) {
        let centre = decay_time(key_rate, 60);
        let curve: Vec<(f32, f32)> = keys
            .iter()
            .map(|&key| (key as f32, (decay_time(key_rate, key) / centre).log2()))
            .collect();
        let end = curve[curve.len() - 1];
        plot.line(curve, class);
        plot.label(
            end,
            (4.0, 4.0),
            &format!("{}%", key_rate * 100.0),
            "small",
            Anchor::Start,
        );
    }
    svg
}

/// One telling measurement per factory preset, rendered through `Preset::patch`.
fn factory_presets() -> Svg {
    let mut svg = Svg::new(
        720.0,
        500.0,
        "The factory presets measured: Tine E-Piano's brightness for a hard and a soft note, \
         Glass Bell's long ring, Round Bass's legato glide, and Chip Pluck's pitch blip and \
         delayed vibrato",
    );
    let frame = |row: usize, column: usize| {
        Frame::new(
            64.0 + column as f32 * 360.0,
            56.0 + row as f32 * 226.0,
            280.0,
            150.0,
        )
    };

    // Tine E-Piano: spectral centroid over time, in multiples of the note.
    let patch = factory("Tine E-Piano").patch();
    let note = key_hz(57.0);
    let brightness = |velocity: f32| -> Vec<(f32, f32)> {
        let signal = play(&patch, &[(57, velocity, 0.0, 0.8)], 0.8);
        windows(&signal, 0.0, 0.02)
            .map(|(time, window)| (time, spectrum(window, SR).centroid(20_000.0) / note))
            .collect()
    };
    svg.legend(
        64.0,
        22.0,
        &[("output", "velocity 1.0"), ("input", "velocity 0.4")],
    );
    let mut plot = svg.plot(
        frame(0, 0),
        Axis::linear(0.0, 0.8).ticks(seconds_ticks(0.8, 0.2)),
        Axis::linear(0.0, 7.0)
            .ticks([(1.0, "1×"), (3.0, "3×"), (5.0, "5×")])
            .title("brightness, × note"),
    );
    plot.title("Tine E-Piano");
    plot.line(brightness(0.4), "input");
    plot.line(brightness(1.0), "output");

    // Glass Bell: level over time; the key goes up at 0.5 s.
    let patch = factory("Glass Bell").patch();
    let signal = play(&patch, &[(57, 0.9, 0.0, 0.5)], 6.0);
    let window = (0.02 * SR) as usize;
    let first = rms(&signal[..window]);
    let level: Vec<(f32, f32)> = signal
        .chunks(window)
        .enumerate()
        .map(|(i, chunk)| ((i as f32 + 0.5) * 0.02, to_db(rms(chunk) / first)))
        .collect();
    let mut plot = svg.plot(
        frame(0, 1),
        Axis::linear(0.0, 6.0).ticks(seconds_ticks(6.0, 1.0)),
        Axis::linear(-60.0, 3.0)
            .ticks(db_ticks(&[0.0, -20.0, -40.0, -60.0]))
            .title("level (dB)"),
    );
    plot.title("Glass Bell");
    plot.vline(0.5, "axis");
    plot.line(level, "output");

    // Round Bass: A2 held, D3 tied over it, legato with a 60 ms glide.
    let patch = factory("Round Bass").patch();
    let signal = play(&patch, &[(45, 0.9, 0.0, 0.6), (50, 0.9, 0.5, 0.5)], 1.0);
    let track: Vec<(f32, f32)> = windowed_pitch(&signal, 0.0, 0.07, 30.0, 400.0)
        .into_iter()
        .map(|(t, hz)| (t, semitones(hz, key_hz(33.0))))
        .collect();
    let mut plot = svg.plot(
        frame(1, 0),
        Axis::linear(0.0, 1.0)
            .ticks(seconds_ticks(1.0, 0.2))
            .title("seconds"),
        Axis::linear(-1.0, 7.0)
            .ticks([(0.0, "A1"), (5.0, "D2")])
            .title("fundamental"),
    );
    plot.title("Round Bass");
    plot.vline(0.5, "axis");
    plot.line(track, "output");

    // Chip Pluck: vibrato after 330 ms with a 300 ms fade. The opening pitch blip is over in
    // 18 ms, too fast for a pitch tracker, so the track starts after it.
    let patch = factory("Chip Pluck").patch();
    let signal = play(&patch, &[(69, 0.9, 0.0, 1.4)], 1.4);
    let track: Vec<(f32, f32)> = windowed_pitch(&signal, 0.0, 0.01, 200.0, 2000.0)
        .into_iter()
        .filter(|&(t, _)| t >= 0.03)
        .map(|(t, hz)| (t, 100.0 * semitones(hz, 440.0)))
        .collect();
    let mut plot = svg.plot(
        frame(1, 1),
        Axis::linear(0.0, 1.4)
            .ticks(seconds_ticks(1.4, 0.2))
            .title("seconds"),
        Axis::linear(-40.0, 40.0)
            .ticks([(-25.0, "−25"), (0.0, "0"), (25.0, "+25 ct")])
            .title("pitch (cents)"),
    );
    plot.title("Chip Pluck");
    plot.vline(0.33, "axis");
    plot.line(track, "output");
    svg
}

/// The voice filter: its curves by type and resonance (`FilterPatch::response_db`), and the
/// brightness of noise through it while the envelope sweeps the cutoff, at two velocities.
fn voice_filter() -> Svg {
    let mut svg = Svg::new(
        720.0,
        318.0,
        "Tumeric FM's voice filter: low-pass, high-pass and band-pass curves at 1 kHz, the \
         low-pass at four resonances, and the measured brightness of a note while the filter \
         envelope sweeps the cutoff, at full and half velocity",
    );
    svg.legend(
        56.0,
        22.0,
        &[("r0", "low-pass"), ("r2", "high-pass"), ("r3", "band-pass")],
    );
    let (width, gap) = (196.0, 30.0);
    let frame = |index: usize| Frame::new(56.0 + index as f32 * (width + gap), 82.0, width, 168.0);
    let gain_axis =
        || Axis::linear(-36.0, 30.0).ticks(db_ticks(&[24.0, 12.0, 0.0, -12.0, -24.0, -36.0]));
    let curve = |filter: FilterPatch| -> Vec<(f32, f32)> {
        log_sweep(200)
            .map(|hz| (hz, filter.response_db(hz, SR)))
            .collect()
    };
    let at_1k = FilterPatch {
        enabled: true,
        cutoff_hz: 1_000.0,
        ..FilterPatch::default()
    };

    let mut plot = svg.plot(
        frame(0),
        frequency_axis(true),
        gain_axis().title("gain (dB)"),
    );
    plot.title("Types, resonance 10%");
    plot.hline(-3.0, "ref thin");
    for (kind, class) in [
        (FilterType::LowPass, "r0"),
        (FilterType::HighPass, "r2"),
        (FilterType::BandPass, "r3"),
    ] {
        plot.line(curve(FilterPatch { kind, ..at_1k }), class);
    }

    let mut plot = svg.plot(frame(1), frequency_axis(true), gain_axis());
    plot.title("Low-pass: resonance");
    for (resonance, class) in [0.0, 0.25, 0.5, 1.0].into_iter().zip(RAMP) {
        let filter = FilterPatch { resonance, ..at_1k };
        let peak = (1_000.0, filter.response_db(1_000.0, SR));
        plot.line(curve(filter), class);
        let label = format!("{:.0}%", resonance * 100.0);
        plot.label(peak, (6.0, 4.0), &label, "small", Anchor::Start);
    }

    // Noise through a 24 dB low-pass from 250 Hz, swept 5 octaves up by an envelope with a
    // 100 ms attack and a 1 s decay to nothing; velocity scales the depth fully. Through a steep
    // low-pass, white noise is about as bright as the cutoff is high.
    let mut patch = bare();
    patch.chains[0].carrier.waveform = Waveform::Noise;
    patch.filter = FilterPatch {
        enabled: true,
        slope: FilterSlope::Db24,
        cutoff_hz: 250.0,
        envelope_octaves: 5.0,
        velocity: 1.0,
        ..FilterPatch::default()
    };
    patch.filter.envelope.attack = 0.1;
    patch.filter.envelope.decay = 1.0;
    patch.filter.envelope.sustain = 0.0;
    let x = Axis::linear(0.0, 1.4)
        .ticks(seconds_ticks(1.4, 0.2))
        .title("time (s)");
    let y = Axis::log(100.0, 6_000.0).ticks([
        (100.0, "100"),
        (200.0, "200"),
        (500.0, "500"),
        (1_000.0, "1k"),
        (2_000.0, "2k"),
        (5_000.0, "5k"),
    ]);
    let mut plot = svg.plot(frame(2), x, y.title("brightness (Hz)"));
    plot.title("Envelope sweep");
    for (velocity, class, label) in [(1.0, "r3", "velocity 1"), (0.5, "r1", "0.5")] {
        // Noise brightness wavers from window to window, so average eight notes, each a
        // fresh voice with its own noise.
        const NOTES: usize = 8;
        const SPACING: f32 = 1.5;
        let notes: Vec<(u8, f32, f32, f32)> = (0..NOTES)
            .map(|k| (60, velocity, k as f32 * SPACING, 1.4))
            .collect();
        let signal = play(&patch, &notes, NOTES as f32 * SPACING);
        let mut track: Vec<(f32, f32)> = Vec::new();
        for k in 0..NOTES {
            let start = (k as f32 * SPACING * SR) as usize;
            let note = &signal[start..start + (1.4 * SR) as usize];
            let centroids = windows(note, 0.0, 0.05)
                .map(|(t, window)| (t, spectrum(window, SR).centroid(20_000.0)));
            if track.is_empty() {
                track = centroids.map(|(t, hz)| (t, hz / NOTES as f32)).collect();
            } else {
                for (point, (_, hz)) in track.iter_mut().zip(centroids) {
                    point.1 += hz / NOTES as f32;
                }
            }
        }
        let top =
            track.iter().copied().fold(
                (0.0, 0.0),
                |best, point| if point.1 > best.1 { point } else { best },
            );
        plot.line(track, class);
        plot.label(top, (6.0, -2.0), label, "small", Anchor::Start);
    }
    svg
}

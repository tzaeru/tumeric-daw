//! Tumeric LA: the PCM set, the pair structures, the filter, the amplifier envelope and time key
//! follow, band-limiting, Vintage, and the editor with factory presets loaded. Everything plays
//! through `la_core::Synth`.

use std::io;

use analysis::{Spectrum, key_hz, peak, spectrum, to_db};
use la_core::{
    AdsrPatch, PartialPatch, Patch, PcmSet, PcmWave, Source, Structure, Synth, TvaEnvelopePatch,
    TvaPatch, TvfPatch, Wave, WavePatch,
};
use la_synth::presets::{self, PresetPatch};
use la_synth::{LaParams, editor};

use crate::chart::{Anchor, Axis, Frame, RAMP, Svg, db_ticks, envelope_chart};
use crate::instrument::{self, Note, mix};
use crate::output::{Output, factory_preset};
use crate::signals::{SR, levels, peak_hold, window};

pub fn generate(out: &Output) -> io::Result<()> {
    out.svg("la-pcm-set.svg", pcm_set())?;
    out.svg("la-structures.svg", structures())?;
    out.svg("la-tvf.svg", tvf())?;
    out.svg("la-tva.svg", tva())?;
    out.svg("la-time-key-follow.svg", time_key_follow())?;
    out.svg("la-band-limiting.svg", band_limiting())?;
    out.svg("la-vintage.svg", vintage())?;
    screenshot(out, "la-synth-editor.png", "Fantasy Pad")?;
    screenshot(out, "la-synth-editor-ring.png", "Chime Bells")
}

/// The editor with the factory preset `name` loaded.
fn screenshot(out: &Output, file: &str, name: &str) -> io::Result<()> {
    let params = factory_preset(presets::factory(), name, |preset| {
        LaParams::with_defaults(&preset.patch())
    })?;
    out.screenshot(file, editor::SIZE, |ctx, setter| {
        editor::draw(ctx, &params, setter);
    })
}

/// Partial 1 alone, filter open, an organ envelope, velocity ignored, at unity volume.
fn solo(wave: WavePatch) -> Patch {
    let partial = PartialPatch {
        enabled: true,
        wave,
        pitch: Default::default(),
        tvf: TvfPatch {
            cutoff_hz: 20_000.0,
            resonance: 0.0,
            key_follow: 0.0,
            velocity: 0.0,
            envelope_octaves: 0.0,
            envelope: AdsrPatch {
                attack: 0.0,
                decay: 0.0,
                sustain: 1.0,
                release: 0.0,
            },
        },
        tva: TvaPatch {
            level: 1.0,
            velocity: 0.0,
            pan: 0.0,
            envelope: TvaEnvelopePatch {
                attack: 0.001,
                decay1: 0.0,
                break_level: 1.0,
                decay2: 0.0,
                sustain: 1.0,
                release: 0.01,
            },
            time_key_follow: 0.0,
        },
    };
    let mut patch = Patch {
        partials: [partial; 4],
        ..Patch::default()
    };
    for partial in &mut patch.partials[1..] {
        partial.enabled = false;
    }
    patch.common.volume = 1.0;
    patch.common.lfo_delay = 0.0;
    patch
}

fn synth_wave(wave: Wave) -> WavePatch {
    WavePatch {
        source: Source::Synth,
        wave,
        ..WavePatch::default()
    }
}

/// Plays `notes` (key, velocity, start and length in seconds) and returns `seconds` of the
/// mono mix, (left + right) / √2, which reads a centred partial at its own level.
fn play(patch: &Patch, notes: &[Note], seconds: f32) -> Vec<f32> {
    let mut synth = Synth::new(SR);
    synth.set_patch(patch);
    let stereo = instrument::play(&mut synth, notes, seconds, None);
    mix(stereo, std::f32::consts::FRAC_1_SQRT_2)
}

/// `key` held at full velocity for `seconds`.
fn hold(patch: &Patch, key: u8, seconds: f32) -> Vec<f32> {
    play(patch, &[(key, 1.0, 0.0, f32::INFINITY)], seconds)
}

/// One second from 0.2 s: 1 Hz bins.
fn steady_spectrum(signal: &[f32]) -> Spectrum {
    spectrum(window(signal, 0.2, 1.0), SR)
}

/// The twelve waves as generated: the peak level of each transient over its length, and a
/// few cycles of each loop.
fn pcm_set() -> Svg {
    let set = PcmSet::generate();
    let columns = 4;
    let (width, height) = (152.0, 58.0);
    let (left, top, column_gap, row_gap) = (24.0, 52.0, 20.0, 44.0);
    let rows = PcmWave::ALL.len().div_ceil(columns);
    let mut svg = Svg::new(
        720.0,
        top + rows as f32 * (height + row_gap) + 6.0,
        "The built-in PCM set: nine transients that rise and decay within 0.25 to 1.5 seconds, \
         and three loops",
    );
    svg.text(
        left,
        24.0,
        "Transients: peak level over their whole length (time in seconds). Loops: 15 ms of \
         the waveform.",
        "muted small",
        Anchor::Start,
    );
    for (index, wave) in PcmWave::ALL.into_iter().enumerate() {
        let (row, column) = (index / columns, index % columns);
        let frame = Frame::new(
            left + column as f32 * (width + column_gap),
            top + row as f32 * (height + row_gap),
            width,
            height,
        );
        let samples = set.samples(wave);
        if wave.is_loop() {
            let shown = (0.015 * PcmSet::RATE) as usize;
            let x = Axis::linear(0.0, 15.0).ticks([(0.0, "0"), (15.0, "15 ms")]);
            let y = Axis::linear(-1.0, 1.0).ticks([(0.0, "")]);
            let mut plot = svg.plot(frame, x, y);
            plot.title_left(&format!("{} (loop)", wave.name()));
            let points = samples[..shown]
                .iter()
                .enumerate()
                .map(|(i, &s)| (i as f32 / PcmSet::RATE * 1000.0, s));
            plot.line(points, "output thin");
        } else {
            let length = samples.len() as f32 / PcmSet::RATE;
            let x = Axis::linear(0.0, 1.5).ticks([(0.0, "0"), (0.5, ""), (1.0, "1"), (1.5, "1.5")]);
            let y = Axis::linear(0.0, 1.0).ticks([(0.0, ""), (1.0, "")]);
            let mut plot = svg.plot(frame, x, y);
            plot.title_left(&format!("{} · {length:.2} s", wave.name()));
            let window = (0.005 * PcmSet::RATE) as usize;
            let points = samples
                .chunks(window)
                .enumerate()
                .map(|(i, chunk)| (i as f32 * 0.005, peak(chunk)));
            plot.line(points, "output");
        }
    }
    svg
}

/// Two squares a tritone apart (440 and 622 Hz) through each structure.
fn structures() -> Svg {
    const F1: f32 = 440.0;
    let f2 = key_hz(75.0);
    let cases = [
        (Structure::Mix, "Mix", "both partials"),
        (Structure::Ring, "Ring", "only sums and differences"),
        (
            Structure::RingDry,
            "Ring + dry",
            "the product and partial 1",
        ),
    ];
    let row = 92.0;
    let mut svg = Svg::new(
        720.0,
        64.0 + cases.len() as f32 * row + 30.0,
        "Spectra of two squares a tritone apart, mixed, ring-modulated, and ring-modulated with \
         the first partial added",
    );
    svg.text(
        16.0,
        22.0,
        "Partial 1 a square at 440 Hz, partial 2 a square at 622 Hz; lines mark f1, f2, \
         f2 − f1 and f1 + f2",
        "muted small",
        Anchor::Start,
    );
    for (index, (structure, name, detail)) in cases.into_iter().enumerate() {
        let mut patch = solo(synth_wave(Wave::Square));
        patch.partials[1] = patch.partials[0];
        patch.partials[1].pitch.coarse = 6;
        patch.structures[0] = structure;
        let spectrum = steady_spectrum(&hold(&patch, 69, 1.3));
        let partials: Vec<(f32, f32)> = spectrum
            .peaks(0.02)
            .into_iter()
            .filter(|(hz, _)| *hz < 3_000.0)
            .collect();
        let last = index == cases.len() - 1;
        let frame = Frame::new(150.0, 52.0 + index as f32 * row, 554.0, row - 34.0);
        let mut x = Axis::linear(0.0, 3_000.0).ticks((0..=6).map(|k| {
            let hz = k as f32 * 500.0;
            let label = if last {
                format!("{hz:.0}")
            } else {
                String::new()
            };
            (hz, label)
        }));
        if last {
            x = x.title("frequency (Hz)");
        }
        let y = Axis::linear(0.0, 1.4).ticks([(0.0, "")]);
        let mut plot = svg.plot(frame, x, y);
        for hz in [F1, f2, f2 - F1, F1 + f2] {
            plot.vline(hz, "ref");
        }
        plot.stems(&partials, "output", 2.5);
        svg.text(16.0, frame.y + 18.0, name, "title", Anchor::Start);
        svg.text(16.0, frame.y + 34.0, detail, "muted small", Anchor::Start);
    }
    svg
}

/// The gain of `patch`'s filter at every harmonic of a saw at A1, against the open filter.
fn response(patch: &Patch) -> Vec<(f32, f32)> {
    let dry = steady_spectrum(&hold(&solo(synth_wave(Wave::Saw)), 33, 1.3));
    let wet = steady_spectrum(&hold(patch, 33, 1.3));
    (1..=360)
        .map(|n| {
            let hz = 55.0 * n as f32;
            (hz, to_db(wet.magnitude_at(hz) / dry.magnitude_at(hz)))
        })
        .collect()
}

/// The TVF at three resonances, and the cutoff swept by its envelope.
fn tvf() -> Svg {
    let mut svg = Svg::new(
        720.0,
        300.0,
        "Measured filter curves at a 1.1 kHz cutoff for three resonances, and the brightness of \
         a note as the filter envelope opens and closes",
    );
    let resonances = [(0.0, "Res 0 %"), (0.5, "50 %"), (1.0, "100 %")];
    let keys: Vec<(&str, &str)> = RAMP
        .iter()
        .zip(&resonances)
        .map(|(class, (_, label))| (*class, *label))
        .collect();
    svg.legend(56.0, 22.0, &keys);
    let frame = Frame::new(56.0, 62.0, 300.0, 180.0);
    let x = Axis::log(50.0, 20_000.0)
        .ticks([(100.0, "100"), (1_000.0, "1k"), (10_000.0, "10k")])
        .title("frequency (Hz)");
    let y = Axis::linear(-48.0, 30.0)
        .ticks(db_ticks(&[24.0, 12.0, 0.0, -12.0, -24.0, -36.0]))
        .title("dB");
    let mut plot = svg.plot(frame, x, y);
    for ((resonance, _), class) in resonances.iter().zip(RAMP) {
        let mut patch = solo(synth_wave(Wave::Saw));
        patch.partials[0].tvf.cutoff_hz = 1_100.0;
        patch.partials[0].tvf.resonance = *resonance;
        plot.line(response(&patch), class);
    }

    // The envelope: attack 50 ms, decay 400 ms to 25 %, 4 octaves over 200 Hz, release at
    // 0.8 s. White noise through a 12 dB low-pass has its centroid at 0.7 of the cutoff.
    let mut patch = solo(WavePatch {
        source: Source::Pcm,
        pcm: PcmWave::Noise,
        ..WavePatch::default()
    });
    let partial = &mut patch.partials[0];
    partial.tvf.cutoff_hz = 200.0;
    partial.tvf.envelope_octaves = 4.0;
    partial.tvf.envelope = AdsrPatch {
        attack: 0.05,
        decay: 0.4,
        sustain: 0.25,
        release: 0.3,
    };
    partial.tva.envelope.release = 0.6;
    let signal = play(&patch, &[(60, 1.0, 0.0, 0.8)], 1.3);
    let (window, hop) = ((0.04 * SR) as usize, (0.01 * SR) as usize);
    let brightness: Vec<(f32, f32)> = (0..)
        .map(|i| i * hop)
        .take_while(|start| start + window <= signal.len())
        .filter(|&start| peak(&signal[start..start + window]) > 1e-3)
        .map(|start| {
            let centre = (start + window / 2) as f32 / SR;
            let spectrum = spectrum(&signal[start..start + window], SR);
            (centre, spectrum.centroid(20_000.0) / 0.7)
        })
        .collect();
    let frame = Frame::new(420.0, 62.0, 284.0, 180.0);
    let x = Axis::linear(0.0, 1.3)
        .ticks([(0.0, "0"), (0.4, "0.4"), (0.8, "0.8"), (1.2, "1.2")])
        .title("seconds (key up at 0.8)");
    let y = Axis::log(100.0, 5_000.0)
        .ticks([
            (200.0, "200"),
            (400.0, "400"),
            (1_000.0, "1k"),
            (3_200.0, "3.2k"),
        ])
        .title("cutoff (Hz), from brightness");
    let mut plot = svg.plot(frame, x, y);
    for t in [0.05, 0.45, 0.8] {
        plot.vline(t, "axis");
    }
    plot.line(brightness, "output");
    plot.title("Envelope sweep");
    svg
}

/// The TVA's stages, measured on a square at C7 (2093 Hz).
fn tva() -> Svg {
    const ATTACK: f32 = 0.08;
    const DECAY1: f32 = 0.2;
    const DECAY2: f32 = 0.25;
    const HELD: f32 = 0.75;
    const RELEASE: f32 = 0.4;
    let mut patch = solo(synth_wave(Wave::Square));
    let partial = &mut patch.partials[0];
    partial.pitch.key_follow = 0.0;
    partial.pitch.coarse = 36;
    partial.tva.envelope = TvaEnvelopePatch {
        attack: ATTACK,
        decay1: DECAY1,
        break_level: 0.5,
        decay2: DECAY2,
        sustain: 0.25,
        release: RELEASE,
    };
    let signal = play(&patch, &[(60, 1.0, 0.0, HELD)], 1.25);
    let reference = peak(&hold(&solo(synth_wave(Wave::Square)), 96, 0.2)[2_000..]);
    let levels: Vec<(f32, f32)> = levels(&signal, 0.001)
        .into_iter()
        .map(|(t, level)| (t, level / reference))
        .collect();
    let stages = [
        (0.0, ATTACK, "attack"),
        (ATTACK, ATTACK + DECAY1, "decay 1"),
        (ATTACK + DECAY1, ATTACK + DECAY1 + DECAY2, "decay 2"),
        (ATTACK + DECAY1 + DECAY2, HELD, "sustain"),
        (HELD, HELD + RELEASE, "release"),
    ];
    envelope_chart(
        "A measured TVA envelope: a linear attack, a decay to the break level, a second decay to \
         sustain and a release, each landing exactly on its target",
        &levels,
        &stages,
        &[(0.0, "0"), (0.25, "sustain"), (0.5, "break"), (1.0, "1")],
        &[0.0, -6.0, -12.0, -30.0, -60.0],
        |plot| {
            let at = (HELD + RELEASE, -80.0);
            plot.label(at, (6.0, -8.0), "exactly 0", "muted small", Anchor::Start);
        },
    )
}

/// How long a 400 ms decay takes to fall 30 dB across the keyboard, at three time key follows.
fn time_key_follow() -> Svg {
    let follows = [(0.0, "Time Key 0 %"), (0.5, "50 %"), (1.0, "100 %")];
    let keys: Vec<u8> = (24..=96).step_by(6).collect();
    let mut svg = Svg::new(
        720.0,
        280.0,
        "Measured time for a decay set to 400 ms to fall 30 dB, from C1 to C7, at three time key \
         follows: flat at 0, halving per octave above C4 at 100 %",
    );
    let legend: Vec<(&str, &str)> = RAMP
        .iter()
        .zip(&follows)
        .map(|(class, (_, label))| (*class, *label))
        .collect();
    svg.legend(72.0, 22.0, &legend);
    let frame = Frame::new(72.0, 58.0, 620.0, 170.0);
    let x = Axis::linear(24.0, 96.0)
        .ticks((0..=6).map(|octave| (24.0 + 12.0 * octave as f32, format!("C{}", octave + 1))))
        .title("key");
    let y = Axis::log(0.01, 3.0)
        .ticks([(0.01, "10 ms"), (0.1, "100 ms"), (1.0, "1 s")])
        .title("time to −30 dB");
    let mut plot = svg.plot(frame, x, y);
    plot.hline(0.2, "ref");
    for ((follow, _), class) in follows.iter().zip(RAMP) {
        let points: Vec<(f32, f32)> = keys
            .iter()
            .map(|&key| {
                let mut patch = solo(synth_wave(Wave::Square));
                let partial = &mut patch.partials[0];
                partial.pitch.key_follow = 0.0;
                partial.pitch.coarse = 23;
                partial.tva.time_key_follow = *follow;
                partial.tva.envelope = TvaEnvelopePatch {
                    attack: 0.0,
                    decay1: 0.4,
                    break_level: 0.0,
                    decay2: 0.0,
                    sustain: 0.0,
                    release: 0.1,
                };
                let signal = hold(&patch, key, 2.0);
                let first = peak(&signal[..480]);
                let threshold = first * analysis::from_db(-30.0);
                let crossing = signal
                    .chunks(48)
                    .position(|chunk| peak(chunk) < threshold)
                    .map_or(2.0, |i| i as f32 * 0.001);
                (key as f32, crossing)
            })
            .collect();
        plot.line(points.iter().copied(), class);
        plot.dots(points, class, 3.0);
    }
    svg
}

/// A saw at 2794 Hz, naive and band-limited, and a PCM buzz three octaves above its root.
fn band_limiting() -> Svg {
    const HZ: f32 = 2_793.83;
    let naive: Vec<f32> = (0..SR as usize)
        .map(|i| 2.0 * (i as f64 * HZ as f64 / SR as f64).fract() as f32 - 1.0)
        .collect();
    let ours = hold(&solo(synth_wave(Wave::Saw)), 101, 1.3);
    let buzz = hold(
        &solo(WavePatch {
            source: Source::Pcm,
            pcm: PcmWave::Buzz,
            ..WavePatch::default()
        }),
        96,
        1.3,
    );
    let cases = [
        ("Naive saw at 2794 Hz", spectrum(&naive, SR)),
        ("Tumeric LA saw (PolyBLEP)", steady_spectrum(&ours)),
        (
            "PCM buzz loop at C7, three octaves over its root (mipmap and sinc)",
            steady_spectrum(&buzz),
        ),
    ];
    let mut svg = Svg::new(
        720.0,
        520.0,
        "Spectra at 48 kHz: a naive saw's aliases fill the gaps between its harmonics; the \
         band-limited saw and the high PCM loop keep them far lower",
    );
    for (index, (title, spectrum)) in cases.into_iter().enumerate() {
        let frame = Frame::new(56.0, 40.0 + index as f32 * 160.0, 648.0, 112.0);
        let mut x = Axis::linear(0.0, SR / 2.0).ticks((0..=4).map(|k| {
            let hz = k as f32 * 6_000.0;
            (hz, format!("{}k", k * 6))
        }));
        if index == 2 {
            x = x.title("frequency (Hz); peaks between the harmonics are aliasing");
        }
        let y = Axis::linear(-100.0, 0.0).ticks([(0.0, "0 dB"), (-40.0, "−40"), (-80.0, "−80")]);
        let mut plot = svg.plot(frame, x, y);
        plot.title_left(title);
        plot.line(peak_hold(&spectrum, 648, 1.0, -120.0), "output thin");
    }
    svg
}

/// The PCM buzz at C6 through Vintage at 0, 50 and 100 %. The loop's own spectrum is clean, so
/// what lands between its harmonics is Vintage's doing.
fn vintage() -> Svg {
    let amounts = [
        (0.0, "Vintage 0 %"),
        (0.5, "50 %: 40 kHz internal rate, 14 bits, 14 kHz low-pass"),
        (
            1.0,
            "100 %: 32 kHz, 12 bits, 10 kHz; harmonics above 16 kHz fold back",
        ),
    ];
    let mut svg = Svg::new(
        720.0,
        520.0,
        "Spectra of the buzz loop at C6 through Vintage at 0, 50 and 100 percent: the treble \
         falls, and at 100 percent the harmonics above 16 kHz fold back between the harmonics",
    );
    let c6 = key_hz(84.0);
    for (index, (amount, title)) in amounts.into_iter().enumerate() {
        let mut patch = solo(WavePatch {
            source: Source::Pcm,
            pcm: PcmWave::Buzz,
            ..WavePatch::default()
        });
        patch.common.vintage = amount;
        let spectrum = steady_spectrum(&hold(&patch, 84, 1.3));
        let frame = Frame::new(56.0, 40.0 + index as f32 * 160.0, 648.0, 112.0);
        let mut x = Axis::linear(0.0, SR / 2.0).ticks((1..=22).map(|k| {
            let label = if k % 4 == 0 {
                k.to_string()
            } else {
                String::new()
            };
            (k as f32 * c6, label)
        }));
        if index == 2 {
            x = x.title("harmonic of C6 (1047 Hz); 16 kHz marked");
        }
        let y = Axis::linear(-100.0, 0.0).ticks([(0.0, "0 dB"), (-40.0, "−40"), (-80.0, "−80")]);
        let mut plot = svg.plot(frame, x, y);
        plot.vline(16_000.0, "ref");
        plot.title_left(title);
        plot.line(peak_hold(&spectrum, 648, 1.0, -120.0), "output thin");
    }
    svg
}

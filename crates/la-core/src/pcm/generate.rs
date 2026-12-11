//! Synthesis of the PCM set. Each wave is a small physical or spectral sketch of an attack or a
//! sustained timbre, made from noise, filters, decaying partials and a plucked string, at
//! `PcmSet::RATE`, with fixed random seeds.
//!
//! Content stays below about 16 kHz so that a table can be played up to 1.25 times its rate
//! without aliasing (see `mipmap.rs`). Transients are high-passed at 20 Hz against any DC, and
//! fade in over half a millisecond and out over their last tenth, so they start and end on
//! zero. Loops are a whole number of cycles of every component they contain, so the seam is
//! inaudible. Each wave is normalised to a peak of 0.9.

use std::f64::consts::{PI, TAU};

use fx_core::one_pole::OnePole;
use fx_core::rng::Rng;
use fx_core::svf::{Svf, SvfCoefficients};

use super::mipmap::LENGTH_QUANTUM;
use crate::patch::PcmWave;

const RATE: f64 = super::PcmSet::RATE as f64;
const C4_HZ: f64 = 261.625_565;
/// Loop length: one second and a bit, a multiple of `LENGTH_QUANTUM`.
const LOOP_SAMPLES: usize = 49_152;
/// Loops are built from multiples of this, so every component fits the loop a whole number of
/// times.
const LOOP_BASE_HZ: f64 = RATE / LOOP_SAMPLES as f64;
/// The loops' root: 268 loop cycles, 261.72 Hz, half a cent above C4.
const LOOP_ROOT: u32 = 268;
/// The highest partial the additive waves include.
const TOP_HZ: f64 = 16_000.0;
const PEAK: f64 = 0.9;

pub(crate) struct Generated {
    pub samples: Vec<f32>,
    pub root_hz: f64,
}

pub(crate) fn wave(wave: PcmWave) -> Generated {
    let (samples, root_hz) = match wave {
        PcmWave::Breath => (breath(), C4_HZ),
        PcmWave::Pluck => pluck(),
        PcmWave::Hammer => (hammer(), C4_HZ),
        PcmWave::Mallet => (mallet(), C4_HZ),
        PcmWave::BowScrape => (bow_scrape(), C4_HZ),
        PcmWave::BrassBlat => (brass_blat(), C4_HZ),
        PcmWave::BellStrike => (bell_strike(), C4_HZ),
        PcmWave::FluteChiff => (flute_chiff(), C4_HZ),
        PcmWave::Thump => (thump(), C4_HZ),
        PcmWave::Noise => (noise_loop(), C4_HZ),
        PcmWave::Choir => (choir_loop(), loop_hz(LOOP_ROOT)),
        PcmWave::Buzz => (buzz_loop(), loop_hz(LOOP_ROOT)),
    };
    let samples = if wave.is_loop() {
        normalise(samples)
    } else {
        normalise(fade_ends(high_pass(&samples, 20.0)))
    };
    Generated {
        samples: samples.into_iter().map(|s| s as f32).collect(),
        root_hz,
    }
}

fn loop_hz(cycles: u32) -> f64 {
    cycles as f64 * LOOP_BASE_HZ
}

fn samples_for(seconds: f64) -> usize {
    (seconds * RATE).round() as usize
}

fn time(i: usize) -> f64 {
    i as f64 / RATE
}

/// A smooth rise over `rise` seconds, then an exponential fall with time constant `tau`.
fn swell(t: f64, rise: f64, tau: f64) -> f64 {
    if t < rise {
        let x = t / rise;
        x * x * (3.0 - 2.0 * x)
    } else {
        (-(t - rise) / tau).exp()
    }
}

/// Seeded white noise in -1..1.
fn noise(len: usize, seed: u32) -> Vec<f64> {
    let mut rng = Rng::new(seed);
    (0..len).map(|_| rng.next_bipolar() as f64).collect()
}

/// A band-pass (unity at the centre) of `signal`.
fn band_pass(signal: &[f64], hz: f32, q: f32) -> Vec<f64> {
    let coefficients = SvfCoefficients::new(hz, q, RATE as f32);
    let mut svf = Svf::default();
    signal
        .iter()
        .map(|&x| {
            let out = svf.process(x as f32, &coefficients);
            (coefficients.k * out.band) as f64
        })
        .collect()
}

/// A 12 dB/octave Butterworth low-pass of `signal`.
fn low_pass(signal: &[f64], hz: f32) -> Vec<f64> {
    let coefficients = SvfCoefficients::butterworth(hz, RATE as f32);
    let mut svf = Svf::default();
    signal
        .iter()
        .map(|&x| svf.process(x as f32, &coefficients).low as f64)
        .collect()
}

fn high_pass(signal: &[f64], hz: f32) -> Vec<f64> {
    let mut filter = OnePole::new(hz, RATE as f32);
    signal
        .iter()
        .map(|&x| filter.highpass(x as f32) as f64)
        .collect()
}

/// Decaying sines: `(ratio to root, amplitude, time constant)`, each up to `TOP_HZ`.
fn modes(len: usize, root_hz: f64, modes: &[(f64, f64, f64)]) -> Vec<f64> {
    let mut out = vec![0.0; len];
    for &(ratio, amplitude, tau) in modes {
        let hz = root_hz * ratio;
        if hz >= TOP_HZ {
            continue;
        }
        let decay = (-1.0 / (tau * RATE)).exp();
        let (step_sin, step_cos) = (TAU * hz / RATE).sin_cos();
        let (mut sin, mut cos, mut level) = (0.0f64, 1.0f64, amplitude);
        for sample in &mut out {
            *sample += level * sin;
            (sin, cos) = (
                sin * step_cos + cos * step_sin,
                cos * step_cos - sin * step_sin,
            );
            level *= decay;
        }
    }
    out
}

fn add(target: &mut [f64], source: &[f64], gain: f64) {
    for (t, s) in target.iter_mut().zip(source) {
        *t += gain * s;
    }
}

/// Breath: band-passed noise swelling in over 25 ms and dying away.
fn breath() -> Vec<f64> {
    let len = samples_for(0.45);
    let raw = noise(len, 0x0b2e_a7f1);
    let air = band_pass(&raw, 1_800.0, 0.8);
    let hiss = band_pass(&raw, 6_000.0, 1.2);
    let low = low_pass(&raw, 700.0);
    (0..len)
        .map(|i| {
            let shape = swell(time(i), 0.025, 0.09);
            shape * (air[i] + 0.4 * hiss[i] + 0.3 * low[i])
        })
        .collect()
}

/// Pluck: a Karplus-Strong string a little under C4 (its period is 183.5 samples), excited by
/// a burst of low-passed noise and damped to die away in about a second. Returns the wave and
/// its exact pitch.
fn pluck() -> (Vec<f64>, f64) {
    const DELAY: usize = 183;
    let len = samples_for(1.0);
    let excitation = low_pass(&noise(DELAY, 0x91c4_2d0b), 6_000.0);
    let mut line: Vec<f64> = excitation;
    let mut out = Vec::with_capacity(len);
    let mut previous = 0.0;
    for i in 0..len {
        let current = line[i % DELAY];
        let next = 0.49 * (current + previous);
        previous = current;
        line[i % DELAY] = next;
        out.push(current);
    }
    // Averaging two samples delays the loop by half a sample.
    (high_pass(&out, 30.0), RATE / (DELAY as f64 + 0.5))
}

/// Hammer: a felt thud and the partials of a slightly stiff string, the upper ones dying first.
fn hammer() -> Vec<f64> {
    let len = samples_for(0.6);
    let stiffness = 0.0004;
    let partials: Vec<(f64, f64, f64)> = (1..=16)
        .map(|n| {
            let n = n as f64;
            let ratio = n * (1.0 + stiffness * n * n).sqrt();
            let amplitude = (n * PI * 0.12).sin().abs() / n;
            (ratio, amplitude, 0.3 / (1.0 + 0.35 * n))
        })
        .collect();
    let mut out = modes(len, C4_HZ, &partials);
    let thud = band_pass(&noise(len, 0x4a3f_00d1), 900.0, 0.7);
    for (i, sample) in out.iter_mut().enumerate() {
        *sample += 0.6 * thud[i] * swell(time(i), 0.001, 0.008);
    }
    out
}

/// Mallet: the bar modes of a tuned marimba key (1 : 3.93 : 9.2) and a short click.
fn mallet() -> Vec<f64> {
    let len = samples_for(0.6);
    let mut out = modes(
        len,
        C4_HZ,
        &[(1.0, 1.0, 0.22), (3.93, 0.35, 0.07), (9.2, 0.12, 0.025)],
    );
    let click = low_pass(&noise(len, 0x77e1_5a20), 3_000.0);
    for (i, sample) in out.iter_mut().enumerate() {
        *sample += 0.5 * click[i] * swell(time(i), 0.0005, 0.003);
    }
    out
}

/// Bow scrape: a rough saw at C4, its level shaken by noise, with rosin hiss on top.
fn bow_scrape() -> Vec<f64> {
    let len = samples_for(0.5);
    let saw = additive(len, C4_HZ, |h| 1.0 / h as f64, 0.0);
    let roughness = low_pass(&noise(len, 0x3c0f_fee5), 400.0);
    let rosin = band_pass(&noise(len, 0x5d1e_c0de), 3_200.0, 1.5);
    (0..len)
        .map(|i| {
            let shape = swell(time(i), 0.015, 0.12);
            let shaken = saw[i] * (0.6 + 2.0 * roughness[i]);
            shape * (0.5 * shaken + 0.8 * rosin[i])
        })
        .collect()
}

/// Brass blat: a burst of harmonics that brightens for 30 ms, while the pitch rises from
/// 60 cents flat onto C4, then fades.
fn brass_blat() -> Vec<f64> {
    let len = samples_for(0.4);
    let top = (TOP_HZ / C4_HZ) as usize;
    let mut phase = 0.0f64;
    let rumble = low_pass(&noise(len, 0x00b1_a575), 200.0);
    (0..len)
        .map(|i| {
            let t = time(i);
            let cents = -60.0 * (-t / 0.012).exp();
            let hz = C4_HZ * (cents / 1200.0f64).exp2();
            phase = (phase + hz / RATE).fract();
            let brightness = 2.0 + 14.0 * swell(t, 0.03, 0.06);
            let tone: f64 = (1..=top)
                .map(|h| {
                    let h = h as f64;
                    (TAU * h * phase).sin() * (-h / brightness).exp() / h.sqrt()
                })
                .sum();
            swell(t, 0.008, 0.11) * (tone + 2.0 * rumble[i])
        })
        .collect()
}

/// Bell strike: the hum, prime, tierce, quint, nominal and upper partials of a church bell,
/// the lowest ringing longest, with a clang at the strike.
fn bell_strike() -> Vec<f64> {
    let len = samples_for(1.5);
    let mut out = modes(
        len,
        C4_HZ,
        &[
            (0.5, 0.5, 0.5),
            (1.0, 0.8, 0.42),
            (1.19, 0.6, 0.35),
            (1.5, 0.35, 0.3),
            (2.0, 0.7, 0.33),
            (2.51, 0.3, 0.22),
            (2.66, 0.25, 0.18),
            (3.01, 0.2, 0.15),
            (4.07, 0.15, 0.1),
            (5.3, 0.1, 0.07),
        ],
    );
    let clang = band_pass(&noise(len, 0xbe11_0001), 2_500.0, 2.0);
    for (i, sample) in out.iter_mut().enumerate() {
        *sample += 0.8 * clang[i] * swell(time(i), 0.0005, 0.006);
    }
    out
}

/// Flute chiff: breath noise ringing at the note and its octave, with a brief overblown octave
/// tone at the onset.
fn flute_chiff() -> Vec<f64> {
    let len = samples_for(0.25);
    let raw = noise(len, 0x00c4_1ff0);
    let octave = band_pass(&raw, (2.0 * C4_HZ) as f32, 6.0);
    let fundamental = band_pass(&raw, C4_HZ as f32, 8.0);
    let air = band_pass(&raw, 5_000.0, 1.0);
    let tone = modes(len, C4_HZ, &[(2.0, 0.6, 0.02), (1.0, 0.3, 0.05)]);
    (0..len)
        .map(|i| {
            let shape = swell(time(i), 0.005, 0.04);
            shape * (3.0 * octave[i] + 2.0 * fundamental[i] + 0.3 * air[i] + tone[i])
        })
        .collect()
}

/// Thump: a low sine whose pitch drops from 180 to 55 Hz in a few tens of milliseconds, and a
/// soft click.
fn thump() -> Vec<f64> {
    let len = samples_for(0.3);
    let click = low_pass(&noise(len, 0x7407_1234), 2_000.0);
    let mut phase = 0.0f64;
    (0..len)
        .map(|i| {
            let t = time(i);
            let hz = 55.0 + 125.0 * (-t / 0.03).exp();
            phase = (phase + hz / RATE).fract();
            let body = (TAU * phase).sin() * swell(t, 0.002, 0.07);
            body + 0.3 * click[i] * swell(t, 0.0005, 0.004)
        })
        .collect()
}

/// Noise: white noise under 14 kHz. The filter runs over the loop twice so its state at the
/// seam is the state it would have had there.
fn noise_loop() -> Vec<f64> {
    let raw = noise(LOOP_SAMPLES, 0x2a2a_5eed);
    let coefficients = SvfCoefficients::butterworth(14_000.0, RATE as f32);
    let mut svf = Svf::default();
    for &x in &raw {
        svf.process(x as f32, &coefficients);
    }
    raw.iter()
        .map(|&x| svf.process(x as f32, &coefficients).low as f64)
        .collect()
}

/// Choir: three voices a few cents apart singing "ah", made additively from harmonics shaped
/// by three vowel formants. Every voice is a whole number of loop cycles, so they beat about
/// once a second and the loop repeats seamlessly.
fn choir_loop() -> Vec<f64> {
    const FORMANTS: [(f64, f64, f64); 3] = [
        (700.0, 130.0, 1.0),
        (1_220.0, 90.0, 0.5),
        (2_600.0, 160.0, 0.25),
    ];
    let vowel = |hz: f64| -> f64 {
        FORMANTS
            .iter()
            .map(|&(centre, width, gain)| gain / (1.0 + ((hz - centre) / width).powi(2)))
            .sum::<f64>()
            + 0.02
    };
    let mut rng = Rng::new(0xc401_7a11);
    let mut out = vec![0.0; LOOP_SAMPLES];
    for cycles in [LOOP_ROOT - 1, LOOP_ROOT, LOOP_ROOT + 1] {
        let root = loop_hz(cycles);
        let offset = rng.next_unit() as f64;
        let voice = additive(
            LOOP_SAMPLES,
            root,
            |h| vowel(h as f64 * root) / h as f64,
            offset,
        );
        add(&mut out, &voice, 1.0);
    }
    out
}

/// Buzz: a bright, nasal harmonic series with every harmonic in phase.
fn buzz_loop() -> Vec<f64> {
    let root = loop_hz(LOOP_ROOT);
    let nasal = |hz: f64| 1.0 + 1.5 / (1.0 + ((hz - 1_500.0) / 300.0).powi(2));
    additive(
        LOOP_SAMPLES,
        root,
        |h| nasal(h as f64 * root) / (h as f64).powf(0.7),
        0.0,
    )
}

/// The harmonics of `root_hz` up to `TOP_HZ` with `amplitude(h)`. Harmonic `h` starts at phase
/// `h · offset` cycles, so a whole voice can be shifted in time.
fn additive(len: usize, root_hz: f64, amplitude: impl Fn(u32) -> f64, offset: f64) -> Vec<f64> {
    let mut out = vec![0.0; len];
    let mut h = 1;
    while h as f64 * root_hz < TOP_HZ {
        let gain = amplitude(h);
        let omega = TAU * h as f64 * root_hz / RATE;
        let (step_sin, step_cos) = omega.sin_cos();
        let (mut sin, mut cos) = (TAU * h as f64 * offset).sin_cos();
        for sample in out.iter_mut() {
            *sample += gain * sin;
            (sin, cos) = (
                sin * step_cos + cos * step_sin,
                cos * step_cos - sin * step_sin,
            );
        }
        h += 1;
    }
    out
}

/// A half-millisecond fade-in and a fade-out over the last tenth, padded with silence to a
/// whole number of mipmap quanta.
fn fade_ends(mut samples: Vec<f64>) -> Vec<f64> {
    let len = samples.len();
    let fade_in = samples_for(0.0005).min(len);
    for (i, sample) in samples.iter_mut().take(fade_in).enumerate() {
        *sample *= raised_cosine(i as f64 / fade_in as f64);
    }
    let fade_out = len / 10;
    for i in 0..fade_out {
        samples[len - 1 - i] *= raised_cosine(i as f64 / fade_out as f64);
    }
    let padded = len.div_ceil(LENGTH_QUANTUM) * LENGTH_QUANTUM;
    samples.resize(padded, 0.0);
    samples
}

/// 0 at 0, 1 at 1, smooth at both ends.
fn raised_cosine(x: f64) -> f64 {
    0.5 - 0.5 * (PI * x).cos()
}

/// Scales to a peak of `PEAK`.
fn normalise(mut samples: Vec<f64>) -> Vec<f64> {
    let peak = samples.iter().fold(0.0f64, |m, s| m.max(s.abs()));
    if peak > 0.0 {
        samples.iter_mut().for_each(|s| *s *= PEAK / peak);
    }
    samples
}

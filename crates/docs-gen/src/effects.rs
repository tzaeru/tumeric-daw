//! Tumeric Effects: measured filter and EQ responses, the drive curves and the harmonics they
//! add, the compressor's static curve and timing, reverb decay against its setting, the vintage
//! reverb's modes, word and rate, the ambience's swell, decay spectra, warmth and drift, the
//! tremolo's shapes and pan, the tape's wow, flutter and tone, the ducker's dips under a key, and
//! the editors; the voice's charts and editor are in [`crate::voice_effect`].

use std::io;

use analysis::{Spectrum, noise, sine, spectrum, to_db};
use fx_core::ambience::{Ambience, AmbienceSettings};
use fx_core::compressor::{Compressor, CompressorSettings, GainComputer};
use fx_core::drive::{Curve, Drive, DriveSettings};
use fx_core::ducker::{Ducker, DuckerSettings};
use fx_core::effect::{StereoEffect, Transport};
use fx_core::eq::{Eq, EqSettings};
use fx_core::filter::{Filter, FilterSettings};
use fx_core::lfo::LfoRate;
use fx_core::reverb::{Reverb, ReverbSettings};
use fx_core::svf::{FilterMode, Slope};
use fx_core::tape::{Tape, TapeSettings};
use fx_core::tremolo::{Tremolo, TremoloMode, TremoloSettings};
use fx_core::vintage_reverb::{VintageMode, VintageReverb, VintageReverbSettings};
use fx_plugins::framework::live::{Clock, History};
use fx_plugins::framework::{Effect, editor};
use fx_plugins::{
    ambience, chorus, compressor, delay, drive, ducker, eq, filter, pitch, reverb, tape, tremolo,
    utility, vintage_reverb,
};

use crate::chart::{Anchor, Axis, Frame, RAMP, Svg, db_ticks, frequency_axis, seconds_ticks};
use crate::output::Output;
use crate::signals::{SR, crossings, frequency_response, log_frequencies, slope};

pub fn generate(out: &Output) -> io::Result<()> {
    out.svg("fx-filter.svg", filter_responses())?;
    out.svg("fx-eq.svg", eq_responses())?;
    out.svg("fx-drive.svg", drive_curves())?;
    out.svg("fx-compressor.svg", compressor_curves())?;
    out.svg("fx-reverb.svg", reverb_decay())?;
    out.svg("fx-vintage-reverb.svg", vintage_reverb_chart())?;
    out.svg("fx-ambience.svg", ambience_chart())?;
    out.svg("fx-tremolo.svg", tremolo_chart())?;
    out.svg("fx-tape.svg", tape_chart())?;
    out.svg("fx-ducker.svg", ducker_chart())?;
    screenshot::<filter::FilterEffect>(out, "fx-filter-editor.png")?;
    screenshot::<delay::DelayEffect>(out, "fx-delay-editor.png")?;
    screenshot::<reverb::ReverbEffect>(out, "fx-reverb-editor.png")?;
    screenshot::<chorus::ChorusEffect>(out, "fx-chorus-editor.png")?;
    screenshot::<drive::DriveEffect>(out, "fx-drive-editor.png")?;
    screenshot::<compressor::CompressorEffect>(out, "fx-compressor-editor.png")?;
    screenshot::<eq::EqEffect>(out, "fx-eq-editor.png")?;
    screenshot::<utility::UtilityEffect>(out, "fx-utility-editor.png")?;
    screenshot::<pitch::PitchEffect>(out, "fx-pitch-editor.png")?;
    screenshot::<vintage_reverb::VintageReverbEffect>(out, "fx-vintage-reverb-editor.png")?;
    screenshot::<ambience::AmbienceEffect>(out, "fx-ambience-editor.png")?;
    screenshot::<tremolo::TremoloEffect>(out, "fx-tremolo-editor.png")?;
    screenshot::<tape::TapeEffect>(out, "fx-tape-editor.png")?;
    let mut kicks = vec![0.0; 3 * SR as usize];
    for k in 0..6 {
        kick_burst(&mut kicks, 0.1 + 0.5 * k as f32);
    }
    screenshot_keyed::<ducker::DuckerEffect>(out, "fx-ducker-editor.png", &kicks)?;
    crate::voice_effect::generate(out)
}

/// The effect's generic editor at its defaults.
fn screenshot<E: Effect>(out: &Output, name: &str) -> io::Result<()> {
    let params = E::Params::default();
    out.screenshot(name, E::EDITOR_SIZE, |ctx, setter| {
        editor::draw::<E>(ctx, &params, setter, &History::default());
    })
}

/// The editor at its defaults with its live view showing the DSP's readings while a steady
/// input is keyed by `key`, as the plugin takes them.
fn screenshot_keyed<E: Effect>(out: &Output, name: &str, key: &[f32]) -> io::Result<()> {
    let params = E::Params::default();
    let history = History::default();
    let mut dsp = E::Dsp::new(SR);
    dsp.set(&E::settings(&params));
    run_keyed(&mut dsp, 0.5, key, |dsp, _| history.push(E::probe(dsp)));
    out.screenshot(name, E::EDITOR_SIZE, |ctx, setter| {
        editor::draw::<E>(ctx, &params, setter, &history);
    })
}

/// Runs `dsp` on a steady `input` in both channels, keyed by `key` in both, in the stretches the
/// plugin's live view reads between, and returns the left channel. `read` gets the DSP and the
/// frames done at each reading.
fn run_keyed<D: StereoEffect>(
    dsp: &mut D,
    input: f32,
    key: &[f32],
    mut read: impl FnMut(&mut D, usize),
) -> Vec<f32> {
    let mut clock = Clock::new(SR);
    let (mut left, mut right) = (vec![input; key.len()], vec![input; key.len()]);
    let mut start = 0;
    while start < key.len() {
        let end = start + clock.frames_before_reading(key.len() - start);
        let part = &key[start..end];
        let transport = Transport::default();
        dsp.process_keyed(
            &mut left[start..end],
            &mut right[start..end],
            part,
            part,
            &transport,
        );
        if clock.advance(end - start) {
            read(dsp, end);
        }
        start = end;
    }
    left
}

/// Runs `signal` through a fresh effect with `settings`, as the left channel of a stereo pair
/// whose right channel carries the same signal.
fn run<E: StereoEffect>(settings: &E::Settings, signal: &mut [f32]) {
    let mut effect = E::new(SR);
    effect.set(settings);
    let mut right = signal.to_vec();
    effect.process(signal, &mut right, &Transport::default());
}

/// Whole-hertz frequencies from 20 Hz to 20 kHz, denser within an octave of `centre`, so peaks
/// and notches there show their real shape.
fn frequencies_around(centre: f32) -> Vec<f32> {
    let mut frequencies = log_frequencies(20.0, 20_000.0, 12.0);
    frequencies.extend((-24..=24).map(|k| (centre * (k as f32 / 24.0).exp2()).round()));
    frequencies.sort_by(f32::total_cmp);
    frequencies.dedup();
    frequencies
}

/// The filter's four types at both slopes, and its resonance, measured at a 1 kHz cutoff.
fn filter_responses() -> Svg {
    const CUTOFF: f32 = 1_000.0;
    let frequencies = frequencies_around(CUTOFF);
    let settings = |mode, slope, resonance| FilterSettings {
        mode,
        slope,
        cutoff_hz: CUTOFF,
        resonance,
        ..FilterSettings::default()
    };
    let response = |settings: FilterSettings| {
        frequency_response(&frequencies, |signal| run::<Filter>(&settings, signal))
    };

    let mut svg = Svg::new(
        720.0,
        486.0,
        "Measured Tumeric Filter responses at a 1 kHz cutoff: low-pass, high-pass, band-pass \
         and notch at 12 and 24 dB per octave, and the low-pass at four resonances",
    );
    svg.legend(
        56.0,
        22.0,
        &[("r0", "12 dB/octave"), ("r3", "24 dB/octave")],
    );
    let types = [
        ("Low-pass", FilterMode::LowPass),
        ("High-pass", FilterMode::HighPass),
        ("Band-pass", FilterMode::BandPass),
        ("Notch", FilterMode::Notch),
    ];
    let (width, gap) = (140.0, 29.0);
    for (index, (title, mode)) in types.into_iter().enumerate() {
        let frame = Frame::new(56.0 + index as f32 * (width + gap), 64.0, width, 140.0);
        let mut y = Axis::linear(-48.0, 6.0).ticks(db_ticks(&[0.0, -12.0, -24.0, -36.0, -48.0]));
        if index == 0 {
            y = y.title("gain (dB)");
        }
        let mut plot = svg.plot(frame, frequency_axis(false), y);
        plot.title(title);
        plot.hline(-3.0, "ref thin");
        for (slope, class) in [(Slope::Db12, "r0"), (Slope::Db24, "r3")] {
            plot.line(response(settings(mode, slope, 0.0)), class);
        }
    }

    let frame = Frame::new(56.0, 270.0, 648.0, 160.0);
    let y = Axis::linear(-36.0, 30.0)
        .ticks(db_ticks(&[24.0, 12.0, 0.0, -12.0, -24.0, -36.0]))
        .title("gain (dB)");
    let mut plot = svg.plot(frame, frequency_axis(true), y);
    plot.title("Low-pass, 12 dB/octave: resonance 0, 33, 67 and 100%");
    for (resonance, class) in [0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0].into_iter().zip(RAMP) {
        let curve = response(settings(FilterMode::LowPass, Slope::Db12, resonance));
        let peak = curve
            .iter()
            .copied()
            .find(|&(hz, _)| hz == CUTOFF)
            .unwrap_or((CUTOFF, 0.0));
        plot.line(curve, class);
        let label = format!("{:.0}%", resonance * 100.0);
        plot.label(peak, (8.0, 4.0), &label, "small", Anchor::Start);
    }
    svg
}

/// The EQ's shelves and bell at ±12 dB, the bell's Q, and the cut filters, all measured.
fn eq_responses() -> Svg {
    let frequencies = frequencies_around(1_000.0);
    let response = |settings: EqSettings| {
        frequency_response(&frequencies, |signal| run::<Eq>(&settings, signal))
    };
    let flat = EqSettings::default();

    let mut svg = Svg::new(
        720.0,
        318.0,
        "Measured Tumeric EQ responses: the shelves and the bell at plus and minus 12 dB, the bell \
         at four Q values, and the low and high cut at two corners each",
    );
    svg.legend(
        56.0,
        22.0,
        &[
            ("r0", "low shelf 120 Hz"),
            ("r2", "bell 800 Hz, Q 0.7"),
            ("r3", "high shelf 6 kHz"),
        ],
    );
    let (width, gap) = (196.0, 30.0);
    let frame = |index: usize| Frame::new(56.0 + index as f32 * (width + gap), 82.0, width, 168.0);
    let band_axis = || Axis::linear(-14.0, 14.0).ticks(db_ticks(&[12.0, 6.0, 0.0, -6.0, -12.0]));

    let mut plot = svg.plot(
        frame(0),
        frequency_axis(true),
        band_axis().title("gain (dB)"),
    );
    plot.title("Bands at ±12 dB");
    type SetGain = fn(&mut EqSettings, f32);
    let bands: [(&str, SetGain); 3] = [
        ("r0", |eq, db| eq.low_db = db),
        ("r2", |eq, db| eq.mid_db = db),
        ("r3", |eq, db| eq.high_db = db),
    ];
    for (class, set) in bands {
        for db in [12.0, -12.0] {
            let mut settings = flat;
            set(&mut settings, db);
            plot.line(response(settings), class);
        }
    }

    let mut plot = svg.plot(frame(1), frequency_axis(true), band_axis());
    plot.title("Bell +12 dB at 1 kHz: Q");
    for (q, class) in [0.3, 0.7, 2.0, 6.0].into_iter().zip(RAMP) {
        let settings = EqSettings {
            mid_hz: 1_000.0,
            mid_db: 12.0,
            mid_q: q,
            ..flat
        };
        let curve = response(settings);
        // Label each curve where its right flank has nearly come down, so the labels spread.
        let at = curve
            .iter()
            .copied()
            .find(|&(hz, db)| hz > 1_000.0 && db < 1.5)
            .unwrap_or((1_000.0, 12.0));
        plot.line(curve, class);
        plot.label(at, (3.0, -4.0), &format!("{q}"), "small", Anchor::Start);
    }

    let y = Axis::linear(-36.0, 6.0).ticks(db_ticks(&[0.0, -12.0, -24.0, -36.0]));
    let mut plot = svg.plot(frame(2), frequency_axis(true), y);
    plot.title("Low and high cut");
    plot.hline(-3.0, "ref thin");
    let cuts = [
        (100.0, "100", true),
        (300.0, "300", true),
        (3_000.0, "3k", false),
        (10_000.0, "10k", false),
    ];
    for ((hz, label, low), class) in cuts.into_iter().zip(RAMP) {
        let settings = if low {
            EqSettings {
                lowcut_hz: hz,
                ..flat
            }
        } else {
            EqSettings {
                highcut_hz: hz,
                ..flat
            }
        };
        plot.line(response(settings), class);
        let (offset, anchor) = if low {
            ((4.0, 16.0), Anchor::Start)
        } else {
            ((-4.0, 16.0), Anchor::End)
        };
        plot.dots([(hz, -3.0)], class, 3.5);
        plot.label((hz, -3.0), offset, label, "small", anchor);
    }
    svg
}

const CURVES: [(Curve, &str); 5] = [
    (Curve::Soft, "Soft"),
    (Curve::Hard, "Hard"),
    (Curve::Tube, "Tube"),
    (Curve::Fold, "Fold"),
    (Curve::Rectify, "Rectify"),
];

/// Each curve's shape, and the harmonics it adds to a sine at the default drive, measured.
fn drive_curves() -> Svg {
    const RANGE: f32 = 4.0;
    const HZ: f32 = 500.0;
    const HARMONICS: usize = 8;
    let mut svg = Svg::new(
        720.0,
        420.0,
        "The five Tumeric Drive curves from input to output, and the harmonics each adds to a \
         500 Hz sine at 12 dB of drive",
    );
    let (size, gap) = (116.0, 22.0);
    let left = |index: usize| 48.0 + index as f32 * (size + gap);

    for (index, (curve, title)) in CURVES.into_iter().enumerate() {
        let frame = Frame::new(left(index), 40.0, size, size);
        let ticks = [(-4.0, "−4"), (0.0, "0"), (4.0, "4")];
        let x = Axis::linear(-RANGE, RANGE).ticks(ticks).title("input");
        let y = Axis::linear(-1.2, 1.2).ticks([(-1.0, "−1"), (0.0, "0"), (1.0, "1")]);
        let mut plot = svg.plot(frame, x, y);
        plot.title_left(title);
        plot.line([(-1.2, -1.2), (1.2, 1.2)], "ref thin");
        let points: Vec<(f32, f32)> = (0..=400)
            .map(|i| {
                let x = -RANGE + 2.0 * RANGE * i as f32 / 400.0;
                (x, curve.shape(x as f64) as f32)
            })
            .collect();
        plot.line(points, "output");
    }

    let input = sine(HZ, 0.5, (1.5 * SR) as usize, SR);
    for (index, (curve, _)) in CURVES.into_iter().enumerate() {
        let mut signal = input.clone();
        let settings = DriveSettings {
            curve,
            ..DriveSettings::default()
        };
        run::<Drive>(&settings, &mut signal);
        let spectrum = spectrum(&signal[(0.5 * SR) as usize..], SR);
        let levels: Vec<f32> = (1..=HARMONICS)
            .map(|n| spectrum.magnitude_at(n as f32 * HZ))
            .collect();
        let strongest = levels.iter().copied().fold(0.0, f32::max);
        // Stems rise from a -80 dB floor.
        let stems: Vec<(f32, f32)> = levels
            .iter()
            .enumerate()
            .map(|(n, &level)| ((n + 1) as f32, (to_db(level / strongest) + 80.0).max(0.0)))
            .collect();

        let frame = Frame::new(left(index), 248.0, size, 120.0);
        let x = Axis::linear(0.3, HARMONICS as f32 + 0.7)
            .ticks((1..=HARMONICS).map(|n| {
                (
                    n as f32,
                    if n % 2 == 1 {
                        n.to_string()
                    } else {
                        String::new()
                    },
                )
            }))
            .title("harmonic");
        let mut y = Axis::linear(0.0, 84.0);
        if index == 0 {
            y = y
                .ticks([
                    (80.0, "0"),
                    (60.0, "−20"),
                    (40.0, "−40"),
                    (20.0, "−60"),
                    (0.0, "−80"),
                ])
                .title("dB");
        } else {
            y = y.ticks([(80.0, ""), (60.0, ""), (40.0, ""), (20.0, ""), (0.0, "")]);
        }
        let mut plot = svg.plot(frame, x, y);
        plot.stems(&stems, "output", 3.0);
    }
    svg
}

/// The static curve at four ratios and three knees, and the gain reduction of a level step
/// over time, measured.
fn compressor_curves() -> Svg {
    let mut svg = Svg::new(
        720.0,
        470.0,
        "Tumeric Compressor: output level against input level at four ratios and three knee \
         widths, and the measured gain reduction when a signal steps up and back down",
    );
    let frame = Frame::new(56.0, 40.0, 280.0, 180.0);
    let x = Axis::linear(-60.0, 0.0)
        .ticks(db_ticks(&[-60.0, -48.0, -36.0, -24.0, -12.0, 0.0]))
        .title("input (dB)");
    let y = Axis::linear(-60.0, 0.0)
        .ticks(db_ticks(&[-60.0, -48.0, -36.0, -24.0, -12.0, 0.0]))
        .title("output (dB)");
    let mut plot = svg.plot(frame, x, y);
    plot.title("Threshold −18 dB, knee 3 dB");
    plot.line([(-60.0, -60.0), (0.0, 0.0)], "ref thin");
    let inputs: Vec<f32> = (0..=240).map(|i| -60.0 + i as f32 * 0.25).collect();
    for (ratio, class) in [2.0, 4.0, 8.0, 20.0].into_iter().zip(RAMP) {
        let computer = GainComputer::new(-18.0, ratio, 3.0);
        plot.line(inputs.iter().map(|&i| (i, computer.output_db(i))), class);
    }
    // In the empty corner below the curves.
    svg.legend(196.0, 186.0, &[("r0", "2:1"), ("r1", "4:1")]);
    svg.legend(196.0, 206.0, &[("r2", "8:1"), ("r3", "∞:1")]);

    let frame = Frame::new(424.0, 40.0, 280.0, 180.0);
    let x = Axis::linear(-30.0, -6.0)
        .ticks(db_ticks(&[-30.0, -24.0, -18.0, -12.0, -6.0]))
        .title("input (dB)");
    let y = Axis::linear(-30.0, -12.0).ticks(db_ticks(&[-30.0, -24.0, -18.0, -12.0]));
    let mut plot = svg.plot(frame, x, y);
    plot.title("Ratio 4:1, knee 0, 6 and 12 dB");
    plot.vline(-18.0, "ref thin");
    let inputs: Vec<f32> = (0..=240).map(|i| -30.0 + i as f32 * 0.1).collect();
    for (knee, class) in [(0.0, "r0"), (6.0, "r2"), (12.0, "r3")] {
        let computer = GainComputer::new(-18.0, 4.0, knee);
        plot.line(inputs.iter().map(|&i| (i, computer.output_db(i))), class);
    }
    svg.legend(536.0, 206.0, &[("r0", "0"), ("r2", "6"), ("r3", "12 dB")]);

    // A 1 kHz square (its peak never dips) steps from -30 to -6 dBFS at 0.1 s and back at
    // 0.6 s; attack 10 ms, release 150 ms.
    let settings = CompressorSettings::default();
    let mut compressor = Compressor::new(SR);
    compressor.set(&settings);
    let frames = (1.2 * SR) as usize;
    let mut reduction = Vec::with_capacity(frames);
    for n in 0..frames {
        let t = n as f32 / SR;
        let level = if (0.1..0.6).contains(&t) { -6.0 } else { -30.0 };
        let sign = if (n / 24) % 2 == 0 { 1.0 } else { -1.0 };
        let mut left = [sign * analysis::from_db(level)];
        let mut right = left;
        compressor.process(&mut left, &mut right, &Transport::default());
        reduction.push((t, compressor.gain_reduction_db()));
    }
    let full =
        -GainComputer::new(settings.threshold_db, settings.ratio, settings.knee_db).gain_db(-6.0);
    let frame = Frame::new(56.0, 300.0, 648.0, 120.0);
    let x = Axis::linear(0.0, 1.2)
        .ticks(seconds_ticks(1.2, 0.2))
        .title("time (s)");
    let y = Axis::linear(0.0, 10.0)
        .ticks([(0.0, "0"), (3.0, "3"), (6.0, "6"), (9.0, "9")])
        .title("gain reduction (dB)");
    let mut plot = svg.plot(frame, x, y);
    plot.title("Default settings: −30 dB, then −6 dB from 0.1 to 0.6 s");
    plot.hline(full, "ref thin");
    let thinned: Vec<(f32, f32)> = reduction.iter().copied().step_by(24).collect();
    plot.line(thinned, "output");
    let attack_point = (0.1 + 0.010, full * (1.0 - (-1.0f32).exp()));
    let release_point = (0.6 + 0.150, full * (-1.0f32).exp());
    plot.dots([attack_point, release_point], "output", 3.5);
    plot.label(
        attack_point,
        (6.0, 4.0),
        "10 ms: 63%",
        "small",
        Anchor::Start,
    );
    plot.label(
        release_point,
        (6.0, -6.0),
        "150 ms: 63% back",
        "small",
        Anchor::Start,
    );
    svg
}

/// Energy decay curves of the reverb's impulse response at three decay settings.
fn reverb_decay() -> Svg {
    let decays = [0.5, 2.0, 6.0];
    let mut svg = Svg::new(
        720.0,
        300.0,
        "Measured Tumeric Reverb decay at 0.5, 2 and 6 seconds: each energy decay curve falls \
         60 dB close to its setting",
    );
    let legend: Vec<(&str, &str)> = [("r0", "decay 0.5 s"), ("r2", "2 s"), ("r3", "6 s")].to_vec();
    svg.legend(56.0, 22.0, &legend);
    let frame = Frame::new(56.0, 64.0, 648.0, 184.0);
    let x = Axis::linear(0.0, 7.0)
        .ticks((0..=7).map(|s| (s as f32, s.to_string())))
        .title("time after the impulse (s)");
    let y = Axis::linear(-75.0, 0.0)
        .ticks(db_ticks(&[0.0, -20.0, -40.0, -60.0]))
        .title("energy left (dB)");
    let mut plot = svg.plot(frame, x, y);
    plot.hline(-60.0, "ref thin");
    for (decay_s, class) in decays.into_iter().zip(["r0", "r2", "r3"]) {
        let settings = ReverbSettings {
            decay_s,
            predelay_ms: 0.0,
            damp_hz: 20_000.0,
            lowcut_hz: 20.0,
            mix: 1.0,
            ..ReverbSettings::default()
        };
        let frames = ((1.5 * decay_s + 1.0) * SR) as usize;
        let mut output = [vec![0.0; frames], vec![0.0; frames]];
        output[0][0] = 1.0;
        output[1][0] = 1.0;
        let mut reverb = Reverb::new(SR);
        reverb.set(&settings);
        let [left, right] = &mut output;
        reverb.process(left, right, &Transport::default());
        let curve: Vec<(f32, f32)> = energy_decay_db(&output)
            .into_iter()
            .take_while(|&(t, db)| t <= 1.3 * decay_s && db > -75.0)
            .collect();
        plot.line(curve, class);
        plot.dots([(decay_s, -60.0)], class, 4.0);
    }
    plot.label(
        (7.0, -60.0),
        (-4.0, -6.0),
        "−60 dB",
        "muted small",
        Anchor::End,
    );
    svg
}

/// Both channels' output of a fresh effect for `input` in both, in host-sized blocks.
fn run_stereo<E: StereoEffect>(settings: &E::Settings, input: &[f32]) -> [Vec<f32>; 2] {
    let mut effect = E::new(SR);
    let mut output = [input.to_vec(), input.to_vec()];
    let [left, right] = &mut output;
    for (l, r) in left.chunks_mut(256).zip(right.chunks_mut(256)) {
        effect.set(settings);
        effect.process(l, r, &Transport::default());
    }
    output
}

/// `burst` samples of full-scale noise, then silence up to `seconds`.
fn noise_burst(burst: usize, seconds: f32) -> Vec<f32> {
    let mut signal = noise(1.0, burst, 3);
    signal.resize((seconds * SR) as usize, 0.0);
    signal
}

/// Level of both channels in windows of `window` seconds: (window centre in seconds, dB).
fn envelope_db(output: &[Vec<f32>; 2], window: f32) -> Vec<(f32, f32)> {
    let size = (window * SR) as usize;
    (0..output[0].len() / size)
        .map(|i| {
            let range = i * size..(i + 1) * size;
            let power: f32 = output
                .iter()
                .map(|channel| analysis::rms(&channel[range.clone()]).powi(2))
                .sum();
            ((i as f32 + 0.5) * window, 10.0 * power.max(1e-20).log10())
        })
        .collect()
}

/// Schroeder's backward-integrated energy of both channels, in dB, every 5 ms.
fn energy_decay_db(output: &[Vec<f32>; 2]) -> Vec<(f32, f32)> {
    let frames = output[0].len();
    let mut remaining = vec![0.0f64; frames];
    let mut sum = 0.0f64;
    for n in (0..frames).rev() {
        sum += output.iter().map(|c| (c[n] as f64).powi(2)).sum::<f64>();
        remaining[n] = sum;
    }
    let total = remaining[0];
    (0..frames)
        .step_by((0.005 * SR) as usize)
        .map(|n| {
            (
                n as f32 / SR,
                (10.0 * (remaining[n] / total).log10()) as f32,
            )
        })
        .collect()
}

/// Mean power in bands `per_octave` to the octave from `low` to `high`: (band centre, dB).
fn smoothed_db(spectrum: &Spectrum, per_octave: f32, low: f32, high: f32) -> Vec<(f32, f32)> {
    let step = 2f32.powf(1.0 / per_octave);
    let mut points = Vec::new();
    let mut f = low;
    while f * step <= high {
        let (a, b) = (
            spectrum.bin_of(f),
            spectrum.bin_of(f * step).max(spectrum.bin_of(f) + 1),
        );
        let power = spectrum.magnitudes[a..b].iter().map(|m| m * m).sum::<f32>() / (b - a) as f32;
        points.push(((f * f * step).sqrt(), 10.0 * power.max(1e-20).log10()));
        f *= step;
    }
    points
}

/// Shifts every point's level so the loudest of `reference` sits at 0 dB.
fn relative_to(points: Vec<(f32, f32)>, reference: f32) -> Vec<(f32, f32)> {
    points
        .into_iter()
        .map(|(x, db)| (x, db - reference))
        .collect()
}

fn loudest(points: &[(f32, f32)]) -> f32 {
    points.iter().map(|p| p.1).fold(f32::MIN, f32::max)
}

/// The vintage reverb's four modes as responses to a short burst, what the word length leaves
/// of a tail, and what the internal rate keeps of white noise.
fn vintage_reverb_chart() -> Svg {
    let mut svg = Svg::new(
        720.0,
        520.0,
        "Measured Tumeric Vintage Reverb: the level of each mode's response to a 2 ms burst over \
         its first 1.2 seconds, the energy decay of the Room at 8, 12 and 16 bits, and the wet \
         spectrum of white noise at internal rates of 16, 24, 32 and 40 kHz",
    );
    let clean = |mode| VintageReverbSettings {
        mode,
        bits: 16,
        tone_hz: 16_000.0,
        mix: 1.0,
        ..VintageReverbSettings::default()
    };

    let modes = [
        (VintageMode::Room, "Room"),
        (VintageMode::Hall, "Hall"),
        (VintageMode::Plate, "Plate"),
        (VintageMode::TapDelay, "Tap Delay"),
    ];
    let (width, gap) = (144.0, 24.0);
    for (index, (mode, title)) in modes.into_iter().enumerate() {
        let frame = Frame::new(56.0 + index as f32 * (width + gap), 48.0, width, 140.0);
        let x = Axis::linear(0.0, 1.2)
            .ticks([(0.0, "0"), (0.4, "0.4"), (0.8, "0.8"), (1.2, "1.2")])
            .title("time (s)");
        let y = Axis::linear(-60.0, 3.0);
        let y = if index == 0 {
            y.ticks(db_ticks(&[0.0, -20.0, -40.0, -60.0]))
                .title("level (dB)")
        } else {
            y.ticks([(0.0, ""), (-20.0, ""), (-40.0, ""), (-60.0, "")])
        };
        let mut plot = svg.plot(frame, x, y);
        plot.title(title);
        let output = run_stereo::<VintageReverb>(&clean(mode), &noise_burst(96, 1.2));
        let levels = envelope_db(&output, 0.005);
        let top = loudest(&levels);
        plot.line(relative_to(levels, top), "output");
    }

    let frame = Frame::new(56.0, 290.0, 288.0, 150.0);
    let x = Axis::linear(0.0, 2.5)
        .ticks(seconds_ticks(2.5, 0.5))
        .title("time after the burst (s)");
    let y = Axis::linear(-90.0, 0.0)
        .ticks(db_ticks(&[0.0, -30.0, -60.0, -90.0]))
        .title("energy left (dB)");
    let mut plot = svg.plot(frame, x, y);
    plot.title("Room, Time 1.5 s: the word");
    plot.line([(0.0, 0.0), (2.5, -100.0)], "ref thin");
    for (bits, class) in [(8, "r0"), (12, "r2"), (16, "r3")] {
        let settings = VintageReverbSettings {
            bits,
            ..clean(VintageMode::Room)
        };
        let curve = energy_decay_db(&run_stereo::<VintageReverb>(
            &settings,
            &noise_burst(480, 2.7),
        ));
        let shown: Vec<(f32, f32)> = curve.into_iter().take_while(|p| p.1 > -80.0).collect();
        let end = *shown.last().unwrap();
        plot.line(shown, class);
        plot.label(end, (4.0, 4.0), &format!("{bits}"), "small", Anchor::Start);
    }
    svg.legend(
        56.0,
        500.0,
        &[
            ("r0", "8 bits"),
            ("r2", "12"),
            ("r3", "16"),
            ("ref", "60 dB in 1.5 s"),
        ],
    );

    let frame = Frame::new(416.0, 290.0, 288.0, 150.0);
    let y = Axis::linear(-60.0, 6.0)
        .ticks(db_ticks(&[0.0, -20.0, -40.0, -60.0]))
        .title("level (dB)");
    let mut plot = svg.plot(frame, frequency_axis(true), y);
    plot.title("Plate, white noise in: the rate");
    let input = noise(0.25, (2.0 * SR) as usize, 9);
    for (rate_hz, class) in [16_000.0, 24_000.0, 32_000.0, 40_000.0]
        .into_iter()
        .zip(RAMP)
    {
        let settings = VintageReverbSettings {
            rate_hz,
            ..clean(VintageMode::Plate)
        };
        let [left, _] = run_stereo::<VintageReverb>(&settings, &input);
        let wet = smoothed_db(&spectrum(&left[SR as usize..], SR), 6.0, 100.0, 20_000.0);
        let reference = smoothed_db(&spectrum(&input[SR as usize..], SR), 6.0, 100.0, 20_000.0);
        let gain: Vec<(f32, f32)> = wet
            .iter()
            .zip(&reference)
            .map(|(w, r)| (w.0, w.1 - r.1))
            .collect();
        plot.line(gain, class);
    }
    svg.legend(
        416.0,
        500.0,
        &[("r0", "16 kHz"), ("r1", "24"), ("r2", "32"), ("r3", "40")],
    );
    svg
}

/// The ambience's swell at four blooms, the spectrum of its tail as it fades, the decay time of
/// each band at three warmths, and a stretch of a late tail's spectrum with and without drift.
fn ambience_chart() -> Svg {
    let mut svg = Svg::new(
        720.0,
        560.0,
        "Measured Tumeric Ambience: the level of the response to a click at blooms of 0, 0.4, 1 \
         and 2 seconds; the spectrum of the default tail at 0.2, 1, 2 and 3 seconds; the decay \
         time of each third-octave band at warmth 0, 50 and 100%; and how noise-like an 8-second \
         tail stays as it fades, at drift 0, 50 and 100%",
    );
    let defaults = AmbienceSettings {
        mix: 1.0,
        ..AmbienceSettings::default()
    };

    let frame = Frame::new(56.0, 48.0, 288.0, 150.0);
    let x = Axis::linear(0.0, 2.5)
        .ticks(seconds_ticks(2.5, 0.5))
        .title("time after the click (s)");
    let y = Axis::linear(-30.0, 2.0)
        .ticks(db_ticks(&[0.0, -10.0, -20.0, -30.0]))
        .title("level (dB)");
    let mut plot = svg.plot(frame, x, y);
    plot.title("Bloom: the swell");
    let mut click = vec![0.0; (2.6 * SR) as usize];
    click[0] = 1.0;
    let mut reference = None;
    for (bloom_ms, class) in [0.0, 400.0, 1_000.0, 2_000.0].into_iter().zip(RAMP) {
        let settings = AmbienceSettings {
            bloom_ms,
            predelay_ms: 0.0,
            ..defaults
        };
        let levels = envelope_db(&run_stereo::<Ambience>(&settings, &click), 0.03);
        let top = *reference.get_or_insert(loudest(&levels));
        let curve = relative_to(levels, top);
        let peak = *curve.iter().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
        plot.line(curve, class);
        plot.dots([peak], class, 3.5);
    }
    svg.legend(
        56.0,
        258.0,
        &[
            ("r0", "bloom 0"),
            ("r1", "0.4 s"),
            ("r2", "1 s"),
            ("r3", "2 s"),
        ],
    );

    let frame = Frame::new(416.0, 48.0, 288.0, 150.0);
    let y = Axis::linear(-80.0, 4.0)
        .ticks(db_ticks(&[0.0, -20.0, -40.0, -60.0, -80.0]))
        .title("level (dB)");
    let mut plot = svg.plot(frame, frequency_axis(true), y);
    plot.title("Defaults: the tail as it fades");
    plot.bands(&[180.0, 4_000.0]);
    let [left, _] = run_stereo::<Ambience>(&defaults, &noise_burst(4_800, 3.6));
    let mut reference = None;
    for (seconds, class) in [0.2f32, 1.0, 2.0, 3.0].into_iter().zip(RAMP) {
        let start = (seconds * SR) as usize;
        let tail = spectrum(&left[start..start + 16_384], SR);
        let levels = smoothed_db(&tail, 6.0, 30.0, 20_000.0);
        let top = *reference.get_or_insert(loudest(&levels));
        plot.line(relative_to(levels, top), class);
    }
    svg.legend(
        416.0,
        258.0,
        &[("r0", "0.2 s"), ("r1", "1 s"), ("r2", "2 s"), ("r3", "3 s")],
    );

    let frame = Frame::new(56.0, 330.0, 288.0, 150.0);
    let x = Axis::log(200.0, 5_000.0)
        .ticks([
            (250.0, "250"),
            (500.0, "500"),
            (1_000.0, "1k"),
            (2_000.0, "2k"),
            (4_000.0, "4k"),
        ])
        .title("frequency (Hz)");
    let y = Axis::linear(0.0, 5.0)
        .ticks((0..=5).map(|s| (s as f32, s.to_string())))
        .title("decay time (s)");
    let mut plot = svg.plot(frame, x, y);
    plot.title("Decay 4.5 s: warmth");
    plot.hline(4.5, "ref thin");
    let burst = noise_burst(4_800, 2.6);
    for (warmth, class) in [(0.0, "r0"), (0.5, "r2"), (1.0, "r3")] {
        let settings = AmbienceSettings {
            warmth,
            bloom_ms: 0.0,
            predelay_ms: 0.0,
            ..defaults
        };
        let output = run_stereo::<Ambience>(&settings, &burst);
        let step = 2f32.powf(1.0 / 3.0);
        let decays: Vec<(f32, f32)> = (0..12)
            .map(|k| 250.0 * step.powi(k))
            .map(|lo| ((lo * lo * step).sqrt(), band_decay(&output, lo, lo * step)))
            .collect();
        plot.line(decays.clone(), class);
        plot.dots(decays, class, 3.0);
    }
    svg.legend(
        56.0,
        540.0,
        &[
            ("r0", "warmth 0"),
            ("r2", "50%"),
            ("r3", "100%"),
            ("ref", "Decay"),
        ],
    );

    let frame = Frame::new(416.0, 330.0, 288.0, 150.0);
    let x = Axis::linear(0.0, 5.0)
        .ticks((0..=5).map(|s| (s as f32, s.to_string())))
        .title("time after the burst (s)");
    let y = Axis::linear(-9.0, -1.0)
        .ticks(db_ticks(&[-2.0, -4.0, -6.0, -8.0]))
        .title("flatness (dB)");
    let mut plot = svg.plot(frame, x, y);
    plot.title("Decay 8 s: drift");
    plot.hline(
        flatness_db(&noise(0.5, 65_536, 77), 250.0, 1_600.0),
        "ref thin",
    );
    let burst = noise_burst(4_800, 6.4);
    for (drift, class) in [(0.0, "r0"), (0.5, "r2"), (1.0, "r3")] {
        let settings = AmbienceSettings {
            drift,
            warmth: 0.0,
            decay_s: 8.0,
            bloom_ms: 0.0,
            predelay_ms: 0.0,
            ..defaults
        };
        let [left, _] = run_stereo::<Ambience>(&settings, &burst);
        let points: Vec<(f32, f32)> = (0..18)
            .map(|k| 0.25 * k as f32 + 0.25)
            .map(|start| {
                let at = (start * SR) as usize;
                let centre = start + 32_768.0 / SR;
                (centre, flatness_db(&left[at..at + 65_536], 250.0, 1_600.0))
            })
            .collect();
        plot.line(points, class);
    }
    svg.legend(
        416.0,
        540.0,
        &[
            ("r0", "drift 0"),
            ("r2", "50%"),
            ("r3", "100%"),
            ("ref", "noise"),
        ],
    );
    svg
}

/// How noise-like a spectrum is between `lo` and `hi` Hz: the spectral flatness (geometric over
/// arithmetic mean of the power) in sixth-octave bands, averaged, in dB. White noise reads about
/// −2.5 dB; a ringing tail, its energy in sharp peaks, far lower.
fn flatness_db(signal: &[f32], lo: f32, hi: f32) -> f32 {
    let spectrum = spectrum(signal, SR);
    let step = 2f32.powf(1.0 / 6.0);
    let mut bands = Vec::new();
    let mut f = lo;
    while f * step <= hi {
        let bins = &spectrum.magnitudes[spectrum.bin_of(f)..spectrum.bin_of(f * step)];
        let powers: Vec<f64> = bins.iter().map(|m| (*m as f64).powi(2) + 1e-30).collect();
        let n = powers.len() as f64;
        let geometric = (powers.iter().map(|p| p.ln()).sum::<f64>() / n).exp();
        let arithmetic = powers.iter().sum::<f64>() / n;
        bands.push(10.0 * (geometric / arithmetic).log10());
        f *= step;
    }
    (bands.iter().sum::<f64>() / bands.len() as f64) as f32
}

/// The decay time of the band from `lo` to `hi` Hz: the slope of its level in 85 ms windows
/// between 0.3 and 2 s, extended to 60 dB.
fn band_decay(output: &[Vec<f32>; 2], lo: f32, hi: f32) -> f32 {
    let window = 4_096;
    let hop = (0.01 * SR) as usize;
    let points: Vec<(f32, f32)> = (0..)
        .map(|k| k * hop)
        .take_while(|start| start + window <= output[0].len())
        .map(|start| {
            let energy: f32 = output
                .iter()
                .map(|c| spectrum(&c[start..start + window], SR).energy_between(lo, hi))
                .sum();
            (start as f32 / SR, 10.0 * energy.max(1e-30).log10())
        })
        .filter(|&(t, _)| (0.3..=2.0).contains(&t))
        .collect();
    -60.0 / slope(&points)
}

/// The tremolo's gain over two cycles at each shape, and the auto-pan's two gains and their
/// power.
fn tremolo_chart() -> Svg {
    let mut svg = Svg::new(
        720.0,
        496.0,
        "Measured Tumeric Tremolo gains on a steady input: sine, triangle and rounded square at \
         full depth, the square at 20 Hz never steeper than a 4 ms swing, and the auto-pan's \
         left and right gains with their constant power",
    );
    let gains = |settings: TremoloSettings, seconds: f32| {
        let ones = vec![1.0; (seconds * SR) as usize];
        run_stereo::<Tremolo>(&settings, &ones)
    };
    let tremolo = |hz, shape| TremoloSettings {
        rate: LfoRate::Hz(hz),
        depth: 1.0,
        shape,
        ..TremoloSettings::default()
    };
    let curve = |samples: &[f32], hz: f32, cycles: f32| -> Vec<(f32, f32)> {
        let step = (SR / hz / 200.0).max(1.0) as usize;
        (0..(cycles * SR / hz) as usize)
            .step_by(step)
            .map(|n| (n as f32 * hz / SR, samples[n]))
            .collect()
    };

    svg.legend(
        56.0,
        22.0,
        &[
            ("r0", "sine (0%)"),
            ("r2", "triangle (50%)"),
            ("r3", "square (100%)"),
        ],
    );
    let cycles_axis = || {
        Axis::linear(0.0, 2.0)
            .ticks([(0.0, "0"), (0.5, "½"), (1.0, "1"), (1.5, "1½"), (2.0, "2")])
            .title("cycles")
    };
    let frame = Frame::new(56.0, 64.0, 300.0, 150.0);
    let y = Axis::linear(0.0, 1.0)
        .ticks([(0.0, "0"), (0.5, "0.5"), (1.0, "1")])
        .title("gain");
    let mut plot = svg.plot(frame, cycles_axis(), y);
    plot.title("Shape, 2 Hz, depth 100%");
    for (shape, class) in [(0.0, "r0"), (0.5, "r2"), (1.0, "r3")] {
        let [left, _] = gains(tremolo(2.0, shape), 1.0);
        plot.line(curve(&left, 2.0, 2.0), class);
    }

    let frame = Frame::new(404.0, 64.0, 300.0, 150.0);
    let x = Axis::linear(0.0, 100.0)
        .ticks([
            (0.0, "0"),
            (25.0, "25"),
            (50.0, "50"),
            (75.0, "75"),
            (100.0, "100"),
        ])
        .title("time (ms)");
    let y = Axis::linear(0.0, 1.0).ticks([(0.0, "0"), (0.5, "0.5"), (1.0, "1")]);
    let mut plot = svg.plot(frame, x, y);
    plot.title("Square at 20 Hz: edges held to 4 ms");
    let [left, _] = gains(tremolo(20.0, 1.0), 0.2);
    let points: Vec<(f32, f32)> = (0..(0.1 * SR) as usize)
        .step_by(12)
        .map(|n| (n as f32 * 1000.0 / SR, left[n]))
        .collect();
    plot.line(points, "r3");

    svg.legend(
        56.0,
        262.0,
        &[("r1", "left"), ("r3", "right"), ("input", "power")],
    );
    let frame = Frame::new(56.0, 300.0, 648.0, 150.0);
    let y = Axis::linear(0.0, 2.2)
        .ticks([(0.0, "0"), (1.0, "1"), (2.0, "2")])
        .title("gain, power");
    let mut plot = svg.plot(frame, cycles_axis(), y);
    plot.title("Auto-pan at 1 Hz, shape 70%: left, right and their power, left² + right²");
    let pan = TremoloSettings {
        mode: TremoloMode::AutoPan,
        shape: 0.7,
        ..tremolo(1.0, 0.7)
    };
    let [left, right] = gains(pan, 2.0);
    let power: Vec<f32> = left
        .iter()
        .zip(&right)
        .map(|(l, r)| l * l + r * r)
        .collect();
    plot.line(curve(&left, 1.0, 2.0), "r1");
    plot.line(curve(&right, 1.0, 2.0), "r3");
    plot.line(curve(&power, 1.0, 2.0), "input");
    svg
}

/// The tape's pitch under wow and under flutter, and its tone: roll-off and head bump.
fn tape_chart() -> Svg {
    let mut svg = Svg::new(
        720.0,
        496.0,
        "Measured Tumeric Tape: the pitch of a steady 3 kHz tone under wow and under flutter at \
         100%, wandering rather than repeating, and the frequency response at three Tone \
         settings with the head bump in the low end",
    );
    let clean = TapeSettings {
        wow: 0.0,
        flutter: 0.0,
        saturation: 0.0,
        tone_hz: 20_000.0,
        hiss: 0.0,
        out_db: 0.0,
        mix: 1.0,
    };
    let pitch_track = |settings: TapeSettings, seconds: f32| -> Vec<(f32, f32)> {
        let input = sine(3_000.0, 0.25, ((seconds + 1.0) * SR) as usize, SR);
        let [left, _] = run_stereo::<Tape>(&settings, &input);
        let window = 240;
        left[SR as usize..]
            .chunks_exact(window)
            .enumerate()
            .filter_map(|(index, chunk)| {
                let crossings = crossings(chunk);
                let (first, last) = (*crossings.first()? as f32, *crossings.last()? as f32);
                let hz = (crossings.len() - 1) as f32 * SR / (last - first);
                Some((
                    index as f32 * window as f32 / SR,
                    1200.0 * (hz / 3_000.0).log2(),
                ))
            })
            .collect()
    };
    let cents_axis = |title: bool| {
        let axis = Axis::linear(-40.0, 40.0).ticks([
            (-40.0, "−40"),
            (-20.0, "−20"),
            (0.0, "0"),
            (20.0, "20"),
            (40.0, "40"),
        ]);
        if title {
            axis.title("pitch (cents)")
        } else {
            axis
        }
    };
    for (index, (title, settings, seconds)) in [
        (
            "Wow 100%: drifts around 0.3–2 Hz",
            TapeSettings { wow: 1.0, ..clean },
            12.0,
        ),
        (
            "Flutter 100%: a faster, smaller wobble",
            TapeSettings {
                flutter: 1.0,
                ..clean
            },
            3.0,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let frame = Frame::new(56.0 + index as f32 * 348.0, 64.0, 300.0, 150.0);
        let x = Axis::linear(0.0, seconds)
            .ticks(seconds_ticks(
                seconds,
                if seconds > 4.0 { 2.0 } else { 0.5 },
            ))
            .title("time (s)");
        let mut plot = svg.plot(frame, x, cents_axis(index == 0));
        plot.title(title);
        plot.hline(0.0, "ref thin");
        plot.line(
            pitch_track(settings, seconds),
            if index == 0 { "r3" } else { "r1" },
        );
    }

    let frequencies = log_frequencies(20.0, 20_000.0, 12.0);
    svg.legend(
        56.0,
        262.0,
        &[("r0", "Tone 2 kHz"), ("r2", "7 kHz"), ("r3", "open")],
    );
    let frame = Frame::new(56.0, 300.0, 648.0, 150.0);
    let y = Axis::linear(-24.0, 6.0)
        .ticks(db_ticks(&[6.0, 0.0, -12.0, -24.0]))
        .title("gain (dB)");
    let mut plot = svg.plot(frame, frequency_axis(true), y);
    plot.title("Tone: 2 kHz, 7 kHz (default) and open; the head bump lifts 90 Hz by 2.5 dB");
    plot.hline(0.0, "ref thin");
    for (tone_hz, class) in [(2_000.0, "r0"), (7_000.0, "r2"), (20_000.0, "r3")] {
        let settings = TapeSettings { tone_hz, ..clean };
        let response = frequency_response(&frequencies, |signal| run::<Tape>(&settings, signal));
        plot.line(response, class);
    }
    svg
}

/// Adds a kick-like key burst at `start` seconds: 55 Hz at 0.9 falling away with a 50 ms time
/// constant, over 300 ms.
fn kick_burst(signal: &mut [f32], start: f32) {
    let first = (start * SR) as usize;
    for n in 0..(0.3 * SR) as usize {
        let t = n as f32 / SR;
        if let Some(sample) = signal.get_mut(first + n) {
            *sample += 0.9 * (-t / 0.05).exp() * (std::f32::consts::TAU * 55.0 * t).sin();
        }
    }
}

/// Adds a hi-hat-like key burst at `start` seconds: three high partials at 0.4 falling away with a
/// 15 ms time constant, over 80 ms.
fn hat_burst(signal: &mut [f32], start: f32) {
    let first = (start * SR) as usize;
    for n in 0..(0.08 * SR) as usize {
        let t = n as f32 / SR;
        let partials: f32 = [6_100.0, 7_300.0, 9_700.0]
            .iter()
            .map(|hz| (std::f32::consts::TAU * hz * t).sin())
            .sum();
        if let Some(sample) = signal.get_mut(first + n) {
            *sample += 0.4 / 3.0 * (-t / 0.015).exp() * partials;
        }
    }
}

/// The ducker's gain in dB per frame (it ducks a steady input of 1) and its detected key level
/// in dB at each live-view reading, as (seconds, dB), for `key`.
fn ducker_run(settings: &DuckerSettings, key: &[f32]) -> (Vec<f32>, Vec<(f32, f32)>) {
    let mut ducker = Ducker::new(SR);
    ducker.set(settings);
    let mut levels = Vec::new();
    let gain = run_keyed(&mut ducker, 1.0, key, |ducker, end| {
        levels.push((end as f32 / SR, ducker.take_meter().key_db));
    });
    (gain.iter().map(|&g| to_db(g)).collect(), levels)
}

/// One kick at the defaults: the detected key level against the threshold, and the gain with
/// its attack, hold and release marked; then kicks and hi-hats with the key filter off and at
/// 120 Hz.
fn ducker_chart() -> Svg {
    let mut svg = Svg::new(
        720.0,
        560.0,
        "Measured Tumeric Ducker: the detected level of a kick-like key against the threshold and \
         the gain it causes at the defaults, with the attack, hold and release marked; and the \
         gain under kicks and hi-hats with the key filter off and at 120 Hz",
    );
    let defaults = DuckerSettings::default();
    let mut kick = vec![0.0; (0.6 * SR) as usize];
    kick_burst(&mut kick, 0.05);
    let (gain, levels) = ducker_run(&defaults, &kick);
    let seconds = |n: usize| n as f32 / SR;
    let time = |to: f32, step: f32| Axis::linear(0.0, to).ticks(seconds_ticks(to, step));

    let frame = Frame::new(56.0, 40.0, 648.0, 120.0);
    let y = Axis::linear(-60.0, 0.0)
        .ticks(db_ticks(&[-60.0, -48.0, -36.0, -24.0, -12.0, 0.0]))
        .title("key (dB)");
    let mut plot = svg.plot(frame, time(0.6, 0.1), y);
    plot.title("One kick at the defaults: the detected key level");
    plot.hline(defaults.threshold_db, "ref thin");
    plot.line(levels, "input");
    plot.label(
        (0.6, defaults.threshold_db),
        (-4.0, -6.0),
        "threshold −24 dB",
        "small muted",
        Anchor::End,
    );

    let onset = gain.iter().position(|&db| db < 0.0).unwrap();
    let attack = onset
        + gain[onset..]
            .iter()
            .position(|&db| db <= -12.0 * 0.632)
            .unwrap();
    let full = onset
        + gain[onset..]
            .iter()
            .position(|&db| db <= -12.0 + 1e-3)
            .unwrap();
    let let_go = full
        + gain[full..]
            .iter()
            .position(|&db| db > -12.0 + 1e-3)
            .unwrap();
    let back = let_go
        + gain[let_go..]
            .iter()
            .position(|&db| db >= -12.0 * 0.368)
            .unwrap();
    let hold_start = let_go - (defaults.hold_ms / 1000.0 * SR) as usize;

    let frame = Frame::new(56.0, 200.0, 648.0, 120.0);
    let y = Axis::linear(-14.0, 0.0)
        .ticks(db_ticks(&[-12.0, -6.0, 0.0]))
        .title("gain (dB)");
    let mut plot = svg.plot(frame, time(0.6, 0.1).title("time (s)"), y);
    plot.title("The dip: Depth 12 dB, Attack 3 ms, Hold 30 ms, Release 250 ms");
    plot.hline(-12.0, "ref thin");
    let thinned: Vec<(f32, f32)> = (0..gain.len())
        .step_by(12)
        .map(|n| (seconds(n), gain[n]))
        .collect();
    plot.line(thinned, "output");
    plot.span(seconds(hold_start), seconds(let_go), -13.0, 5.0, "r0");
    plot.label(
        (seconds(hold_start), -13.0),
        (-6.0, 4.0),
        "hold",
        "small",
        Anchor::End,
    );
    let attack_point = (seconds(attack), gain[attack]);
    let release_point = (seconds(back), gain[back]);
    plot.dots([attack_point, release_point], "output", 3.5);
    plot.label(
        attack_point,
        (8.0, 4.0),
        "3 ms: 63% down",
        "small",
        Anchor::Start,
    );
    plot.label(
        release_point,
        (-8.0, -8.0),
        "250 ms after the hold: 63% back",
        "small",
        Anchor::End,
    );

    let mut drums = vec![0.0; 2 * SR as usize];
    for beat in 0..4 {
        kick_burst(&mut drums, 0.05 + 0.5 * beat as f32);
        hat_burst(&mut drums, 0.35 + 0.5 * beat as f32);
    }
    let fast = DuckerSettings {
        release_ms: 60.0,
        ..defaults
    };
    let filtered = DuckerSettings {
        key_filter_hz: 120.0,
        ..fast
    };
    svg.legend(
        56.0,
        376.0,
        &[("r1", "Key Filter Off"), ("r3", "Key Filter 120 Hz")],
    );
    let frame = Frame::new(56.0, 412.0, 648.0, 110.0);
    let y = Axis::linear(-14.0, 0.0)
        .ticks(db_ticks(&[-12.0, -6.0, 0.0]))
        .title("gain (dB)");
    let mut plot = svg.plot(frame, time(2.0, 0.5).title("time (s)"), y);
    plot.title("Kicks on the beat, hi-hats between, Release 60 ms");
    for (settings, class) in [(fast, "r1"), (filtered, "r3")] {
        let (gain, _) = ducker_run(&settings, &drums);
        let thinned: Vec<(f32, f32)> = (0..gain.len())
            .step_by(24)
            .map(|n| (seconds(n), gain[n]))
            .collect();
        plot.line(thinned, class);
    }
    svg
}

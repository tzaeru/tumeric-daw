//! Tumeric FM: modulation spectra against theory, ratio families, PM against true FM, the shape
//! control, envelopes, the EQ, band-limiting and the editor. Everything plays through `Synth`.

use std::io;

use analysis::{Spectrum, bessel_j, spectrum};
use fm_core::{
    EnvelopePatch, EqPatch, InputMode, ModDepths, OperatorPatch, Patch, PitchMode, Synth, Waveform,
    balance_weights,
};
use fm_synth::{FmParams, editor};

use crate::chart::{Anchor, Axis, Frame, Key, RAMP, Svg, db_ticks, envelope_chart};
use crate::instrument::{self, Note, mix};
use crate::output::Output;
use crate::signals::{SR, indexed, levels, log_sweep, peak_hold, window, windowed_pitch};

/// A2, 110 Hz: low enough that many partials fit below Nyquist.
const A2: u8 = 45;
const A2_HZ: f32 = 110.0;

pub fn generate(out: &Output) -> io::Result<()> {
    out.svg("fm-pm-bessel.svg", pm_bessel())?;
    out.svg("fm-pm-folding.svg", pm_folding())?;
    out.svg("fm-ratios.svg", ratio_families())?;
    out.svg("fm-pm-vs-fm.svg", phase_against_frequency())?;
    out.svg("fm-shapes.svg", shapes())?;
    out.svg("fm-envelope.svg", envelope())?;
    out.svg("fm-eq.svg", eq())?;
    out.svg("fm-band-limiting.svg", band_limiting())?;
    out.svg("fm-input-modes.svg", input_modes())?;
    out.svg("fm-balance.svg", balance())?;
    let params = FmParams::with_defaults(&cross_routed());
    out.screenshot("fm-synth-editor-routed.png", editor::SIZE, |ctx, setter| {
        editor::draw(ctx, &params, setter);
    })?;
    crate::fm_voice::generate(out)
}

/// Both chains on, with routes across them: Carrier 1 stacks A2 into A1, A1 takes B2 instead
/// of B1, and B1 is off. Carrier 2 keeps its own A2, which keeps B2.
fn cross_routed() -> Patch {
    let mut patch = Patch::default();
    let [one, two] = &mut patch.chains;
    two.enabled = true;
    two.mod_b.enabled = true;
    one.carrier_input.sources = [true, true];
    one.carrier_input.mode = InputMode::SecondIntoFirst;
    one.mod_a_input.sources = [false, true];
    patch
}

/// The init patch reduced to a bare sine carrier on chain 1 at unity gain: A1 off,
/// near-instant envelopes with full sustain, velocity ignored.
pub(crate) fn bare() -> Patch {
    let mut patch = Patch::default();
    let chain = &mut patch.chains[0];
    chain.mod_a.enabled = false;
    chain.carrier.velocity_sensitivity = 0.0;
    for operator in chain.operators_mut() {
        operator.envelope = EnvelopePatch {
            attack: 0.001,
            decay: 0.0,
            sustain: 1.0,
            release: 0.01,
        };
    }
    patch.mixer.master_gain = 1.0;
    patch
}

fn set_ratio(operator: &mut OperatorPatch, ratio: f32) {
    operator.pitch_mode = PitchMode::Ratio;
    if ratio < 1.0 {
        (operator.coarse, operator.fine) = (0, ratio - 0.5);
    } else {
        (operator.coarse, operator.fine) = (ratio.floor() as u8, ratio.fract());
    }
}

pub(crate) fn set_fixed(operator: &mut OperatorPatch, hz: f32) {
    operator.pitch_mode = PitchMode::Fixed;
    operator.fixed_hz = hz;
}

/// `bare()` with A1 on: the carrier at `carrier` × the note, a sine A1 at `modulator` × the
/// note driving it through the carrier input box's `depths`.
fn modulated(carrier: f32, modulator: f32, depths: ModDepths) -> Patch {
    let mut patch = bare();
    let chain = &mut patch.chains[0];
    set_ratio(&mut chain.carrier, carrier);
    chain.mod_a.enabled = true;
    set_ratio(&mut chain.mod_a.operator, modulator);
    chain.carrier_input.depths = depths;
    patch
}

fn phase_depth(beta: f32) -> ModDepths {
    ModDepths {
        phase: beta,
        ..ModDepths::default()
    }
}

/// Plays `notes` (key, velocity, start and length in seconds) and returns `seconds` of the
/// mono mix, which reads a centred chain at its own level.
pub(crate) fn play(patch: &Patch, notes: &[Note], seconds: f32) -> Vec<f32> {
    let mut synth = Synth::new(SR);
    synth.set_patch(patch);
    let stereo = instrument::play(&mut synth, notes, seconds, None);
    mix(stereo, std::f32::consts::FRAC_1_SQRT_2)
}

/// `key` held at full velocity for `seconds`.
fn hold(patch: &Patch, key: u8, seconds: f32) -> Vec<f32> {
    play(patch, &[(key, 1.0, 0.0, f32::INFINITY)], seconds)
}

/// One second from 0.1 s, past the attack: 1 Hz bins, so whole-hertz partials sit on a bin.
fn steady_spectrum(signal: &[f32]) -> Spectrum {
    spectrum(window(signal, 0.1, 1.0), SR)
}

/// The spectral peaks of A2 held on `patch`, in multiples of the note, up to `max_harmonic`.
fn partials(patch: &Patch, max_harmonic: f32) -> Vec<(f32, f32)> {
    steady_spectrum(&hold(patch, A2, 1.2))
        .peaks(0.01)
        .into_iter()
        .map(|(hz, magnitude)| (hz / A2_HZ, magnitude))
        .filter(|(harmonic, _)| *harmonic <= max_harmonic)
        .collect()
}

/// Sidebands of a carrier at 8× the note phase-modulated by a sine at 1×, against |Jₙ(β)|.
fn pm_bessel() -> Svg {
    const ORDERS: i32 = 6;
    let betas = [
        (0.5, "β = 0.5"),
        (1.0, "β = 1"),
        (2.405, "β = 2.405"),
        (4.0, "β = 4"),
    ];
    let mut svg = Svg::new(
        720.0,
        262.0,
        "Measured phase-modulation sidebands at four indices against Bessel functions",
    );
    svg.legend(
        40.0,
        22.0,
        &[("output", "measured"), ("input", "|Jₙ(β)| in theory")],
    );
    let width = 146.0;
    let gap = (720.0 - 40.0 - 16.0 - 4.0 * width) / 3.0;
    for (index, (beta, title)) in betas.into_iter().enumerate() {
        let patch = modulated(8.0, 1.0, phase_depth(beta));
        let spectrum = steady_spectrum(&hold(&patch, A2, 1.2));
        let carrier_hz = 8.0 * A2_HZ;
        let measured: Vec<(f32, f32)> = (-ORDERS..=ORDERS)
            .map(|n| {
                let hz = carrier_hz + n as f32 * A2_HZ;
                (n as f32, spectrum.magnitude_at(hz))
            })
            .collect();
        let theory: Vec<(f32, f32)> = (-ORDERS..=ORDERS)
            .map(|n| (n as f32, bessel_j(n, beta as f64).abs() as f32))
            .collect();

        let frame = Frame::new(40.0 + index as f32 * (width + gap), 62.0, width, 150.0);
        let x = Axis::linear(-6.8, 6.8)
            .ticks([
                (-6.0, "−6"),
                (-3.0, "−3"),
                (0.0, "0"),
                (3.0, "3"),
                (6.0, "6"),
            ])
            .title("sideband n");
        let y = Axis::linear(0.0, 1.0).ticks([(0.0, "0"), (0.5, "0.5"), (1.0, "1")]);
        let mut plot = svg.plot(frame, x, y);
        plot.title(title);
        plot.stems(&measured, "output", 2.5);
        plot.marks(&theory, "input", 5.0);
    }
    svg
}

/// At equal ratios the lower sidebands land on negative frequencies and fold back.
fn pm_folding() -> Svg {
    const BETA: f64 = 1.5;
    let patch = modulated(1.0, 1.0, phase_depth(BETA as f32));
    let spectrum = steady_spectrum(&hold(&patch, A2, 1.2));
    let harmonics = 1..=10;
    let measured: Vec<(f32, f32)> = harmonics
        .clone()
        .map(|k| (k as f32, spectrum.magnitude_at(A2_HZ * k as f32)))
        .collect();
    // sin(θ + β sin θ) = Σ Jₙ(β) sin((1 + n)θ): harmonic k gets J(k-1) + (-1)^k J(k+1).
    let folded: Vec<(f32, f32)> = harmonics
        .clone()
        .map(|k| {
            let sign = if k % 2 == 0 { 1.0 } else { -1.0 };
            let value = bessel_j(k - 1, BETA) + sign * bessel_j(k + 1, BETA);
            (k as f32, value.abs() as f32)
        })
        .collect();
    let unfolded: Vec<(f32, f32)> = harmonics
        .map(|k| (k as f32, bessel_j(k - 1, BETA).abs() as f32))
        .collect();

    let mut svg = Svg::new(
        720.0,
        236.0,
        "Phase modulation at a 1:1 ratio and index 1.5: measured harmonics match the Bessel \
         series once the folded lower sidebands are added",
    );
    svg.legend_keys(
        56.0,
        22.0,
        &[
            (Key::Line("output"), "measured"),
            (Key::Line("input"), "Bessel, folded sidebands added"),
            (Key::Ring("ref"), "Bessel, upper sidebands only"),
        ],
    );
    let frame = Frame::new(56.0, 58.0, 648.0, 128.0);
    let x = Axis::linear(0.4, 10.6)
        .ticks((1..=10).map(|k| (k as f32, k.to_string())))
        .title("harmonic of the note (carrier and modulator at 1×, β = 1.5)");
    let y = Axis::linear(0.0, 0.8).ticks([(0.0, "0"), (0.4, "0.4"), (0.8, "0.8")]);
    let mut plot = svg.plot(frame, x, y);
    plot.stems(&measured, "output", 3.0);
    plot.marks(&folded, "input", 9.0);
    plot.rings(&unfolded, "ref", 4.0);
    svg
}

/// Spectra at index 2 for the ratio families the user guide reasons with.
fn ratio_families() -> Svg {
    let families = [
        (1.0, 1.0, "1 : 1", "every harmonic"),
        (1.0, 2.0, "1 : 2", "odd harmonics"),
        (1.0, 3.0, "1 : 3", "no multiples of 3"),
        (2.0, 1.0, "2 : 1", "around the 2nd"),
        (1.0, 1.41, "1 : 1.41", "inharmonic"),
    ];
    let row = 74.0;
    let mut svg = Svg::new(
        720.0,
        64.0 + families.len() as f32 * row + 36.0,
        "Spectra of five carrier-to-modulator ratios at phase index 2",
    );
    svg.text(
        16.0,
        22.0,
        "carrier : modulator, phase index 2, note A2 (110 Hz)",
        "muted small",
        Anchor::Start,
    );
    for (index, (carrier, modulator, ratio, family)) in families.into_iter().enumerate() {
        let partials = partials(&modulated(carrier, modulator, phase_depth(2.0)), 10.5);

        let last = index == families.len() - 1;
        let frame = Frame::new(140.0, 58.0 + index as f32 * row, 564.0, row - 26.0);
        let mut x = Axis::linear(0.0, 10.5).ticks((0..=10).map(|k| {
            let label = if last { k.to_string() } else { String::new() };
            (k as f32, label)
        }));
        if last {
            x = x.title("frequency, in multiples of the note");
        }
        let y = Axis::linear(0.0, 0.65).ticks([(0.0, "")]);
        let mut plot = svg.plot(frame, x, y);
        plot.stems(&partials, "output", 2.5);
        svg.text(16.0, frame.y + 18.0, ratio, "title", Anchor::Start);
        svg.text(16.0, frame.y + 34.0, family, "muted small", Anchor::Start);
    }
    svg
}

/// The carrier's pitch while a stepped random modulator drives it through Phase, then Freq.
fn phase_against_frequency() -> Svg {
    const KEY: u8 = 69;
    const SECONDS: f32 = 1.6;
    let pitch_track = |depths: ModDepths| -> Vec<(f32, f32)> {
        let mut patch = modulated(1.0, 1.0, depths);
        let modulator = &mut patch.chains[0].mod_a.operator;
        modulator.waveform = Waveform::Noise;
        modulator.shape = 1.0;
        set_fixed(modulator, 8.0);
        windowed_pitch(&hold(&patch, KEY, SECONDS), 0.1, 0.02, 300.0, 700.0)
    };
    let cases = [
        (
            "Phase depth 2: a blip at each step, then back to 440 Hz",
            phase_depth(2.0),
        ),
        (
            "Freq depth 0.05: the pitch follows the modulator",
            ModDepths {
                frequency: 0.05,
                ..ModDepths::default()
            },
        ),
    ];

    let mut svg = Svg::new(
        720.0,
        372.0,
        "Carrier pitch under a modulator that holds a random value for 1/8 s at a time: \
         phase modulation stays at 440 Hz, true FM wanders",
    );
    for (index, (title, depths)) in cases.into_iter().enumerate() {
        let track = pitch_track(depths);
        let frame = Frame::new(56.0, 40.0 + index as f32 * 160.0, 648.0, 112.0);
        let mut x = Axis::linear(0.1, SECONDS)
            .ticks([0.2, 0.4, 0.6, 0.8, 1.0, 1.2, 1.4].map(|t| (t, format!("{t:.1}"))));
        if index == 1 {
            x = x.title("seconds");
        }
        let y =
            Axis::linear(410.0, 470.0).ticks([(420.0, "420"), (440.0, "440 Hz"), (460.0, "460")]);
        let mut plot = svg.plot(frame, x, y);
        plot.title_left(title);
        plot.line(track, "output");
    }
    svg
}

/// Every waveform at five shapes, one cycle each (four for noise), and brightness against shape.
fn shapes() -> Svg {
    // 187.5 Hz is exactly 256 samples per cycle at 48 kHz.
    const CYCLE: usize = 256;
    const SHAPES: [f32; 5] = [0.0, 0.25, 0.5, 0.75, 1.0];
    let (label_width, cell, row) = (76.0, 92.0, 76.0);
    let mut svg = Svg::new(
        720.0,
        52.0 + Waveform::ALL.len() as f32 * row + 26.0,
        "Each waveform at shape 0, ¼, ½, ¾ and 1, and its brightness rising evenly with shape",
    );
    for (column, shape) in ["shape 0", "¼", "½", "¾", "1"].iter().enumerate() {
        let x = label_width + column as f32 * cell + (cell - 10.0) / 2.0;
        svg.text(x, 30.0, shape, "muted small", Anchor::Middle);
    }
    let brightness_left = label_width + 5.0 * cell + 18.0;
    svg.text(
        brightness_left,
        30.0,
        "brightness, octaves",
        "muted small",
        Anchor::Start,
    );

    for (index, waveform) in Waveform::ALL.into_iter().enumerate() {
        // The variant names are the names the editor shows.
        let name = &format!("{waveform:?}");
        let top = 44.0 + index as f32 * row;
        svg.text(12.0, top + row / 2.0 - 4.0, name, "title", Anchor::Start);
        let cycles = if waveform == Waveform::Noise { 4 } else { 1 };
        let snapshots: Vec<Vec<f32>> = SHAPES
            .iter()
            .map(|&shape| {
                let mut patch = bare();
                let carrier = &mut patch.chains[0].carrier;
                carrier.waveform = waveform;
                carrier.shape = shape;
                set_fixed(carrier, SR / CYCLE as f32);
                let signal = hold(&patch, 69, 0.2);
                let start = 19 * CYCLE;
                signal[start..start + cycles * CYCLE + 1].to_vec()
            })
            .collect();
        let extent = snapshots
            .iter()
            .flatten()
            .fold(1.0f32, |m, s| m.max(s.abs()))
            * 1.08;
        for (column, snapshot) in snapshots.iter().enumerate() {
            let frame = Frame::new(
                label_width + column as f32 * cell,
                top + 6.0,
                cell - 10.0,
                row - 20.0,
            );
            let x = Axis::linear(0.0, snapshot.len() as f32 - 1.0);
            let y = Axis::linear(-extent, extent).ticks([(0.0, "")]);
            let mut plot = svg.plot(frame, x, y);
            plot.line(indexed(snapshot), "output thin");
        }

        // Brightness as log2 of the spectral centroid at middle C, as the even-spread test does.
        let steps: Vec<f32> = (0..=8).map(|i| i as f32 / 8.0).collect();
        let centroids: Vec<f32> = steps
            .iter()
            .map(|&shape| {
                let mut patch = bare();
                patch.chains[0].carrier.waveform = waveform;
                patch.chains[0].carrier.shape = shape;
                steady_spectrum(&hold(&patch, 60, 1.2))
                    .centroid(20_000.0)
                    .log2()
            })
            .collect();
        let rise: Vec<(f32, f32)> = steps
            .iter()
            .zip(&centroids)
            .map(|(&shape, &c)| (shape, c - centroids[0]))
            .collect();
        let total = rise[rise.len() - 1].1;
        let (low, high) = (total.min(0.0), total.max(0.0));
        let frame = Frame::new(brightness_left, top + 6.0, 96.0, row - 20.0);
        let x = Axis::linear(0.0, 1.0).ticks([(0.0, ""), (1.0, "")]);
        let y = Axis::linear(low - 0.15, high + 0.15).ticks([(0.0, "")]);
        let mut plot = svg.plot(frame, x, y);
        plot.line([(0.0, 0.0), (1.0, total)], "ref thin");
        plot.line(rise.iter().copied(), "output");
        plot.dots(rise.iter().copied(), "output", 2.5);
        plot.label(
            (1.0, total),
            (8.0, 4.0),
            &format!("{total:+.1}").replace('-', "−"),
            "small",
            Anchor::Start,
        );
    }
    svg
}

/// One note's envelope, measured, on a linear and a decibel scale.
fn envelope() -> Svg {
    const ATTACK: f32 = 0.05;
    const DECAY: f32 = 0.4;
    const SUSTAIN: f32 = 0.25;
    const HELD: f32 = 0.7;
    const RELEASE: f32 = 0.4;
    const SECONDS: f32 = 1.25;
    let mut patch = bare();
    let carrier = &mut patch.chains[0].carrier;
    set_fixed(carrier, 4_000.0);
    carrier.envelope = EnvelopePatch {
        attack: ATTACK,
        decay: DECAY,
        sustain: SUSTAIN,
        release: RELEASE,
    };
    let signal = play(&patch, &[(69, 1.0, 0.0, HELD)], SECONDS);
    let stages = [
        (0.0, ATTACK, "attack 50 ms"),
        (ATTACK, ATTACK + DECAY, "decay 400 ms"),
        (ATTACK + DECAY, HELD, "sustain 25 %"),
        (HELD, HELD + RELEASE, "release 400 ms"),
    ];
    // Peak per millisecond: four cycles of the 4 kHz tone.
    envelope_chart(
        "A measured envelope: linear attack, decay and release that land exactly on their \
         targets, shown on linear and decibel scales",
        &levels(&signal, 0.001),
        &stages,
        &[(0.0, "0"), (0.25, "0.25"), (0.5, "0.5"), (1.0, "1")],
        &[0.0, -12.0, -30.0, -60.0],
        |plot| {
            let at = (HELD + RELEASE, -80.0);
            plot.label(at, (6.0, -8.0), "exactly 0", "muted small", Anchor::Start);
        },
    )
}

/// The EQ's response curve (`EqPatch::response_db`, the coefficients the filters use).
fn eq() -> Svg {
    let flat = EqPatch {
        mid_hz: 1_000.0,
        ..EqPatch::default()
    };
    let curve = |eq: EqPatch| -> Vec<(f32, f32)> {
        log_sweep(160)
            .map(|hz| (hz, eq.response_db(hz, SR)))
            .collect()
    };
    let x_axis = || {
        Axis::log(20.0, 20_000.0)
            .ticks([
                (20.0, "20"),
                (100.0, "100"),
                (250.0, "250"),
                (1_000.0, "1k"),
                (4_000.0, "4k"),
                (20_000.0, "20k"),
            ])
            .title("frequency (Hz)")
    };
    let y_axis = || {
        Axis::linear(-14.0, 14.0)
            .ticks(db_ticks(&[12.0, 0.0, -12.0]))
            .title("gain (dB)")
    };

    let mut svg = Svg::new(
        720.0,
        300.0,
        "EQ curves: each band at plus and minus 12 dB, and the mid band swept from 100 Hz to 10 kHz",
    );
    type SetGain = fn(&mut EqPatch, f32);
    let bands: [(&str, &str, SetGain); 3] = [
        ("r0", "low shelf 250 Hz", |eq, db| eq.low_db = db),
        ("r2", "mid 1 kHz, Q 1", |eq, db| eq.mid_db = db),
        ("r3", "high shelf 4 kHz", |eq, db| eq.high_db = db),
    ];
    let legend: Vec<(&str, &str)> = bands
        .iter()
        .map(|(class, name, _)| (*class, *name))
        .collect();
    svg.legend(56.0, 22.0, &legend);
    let mut plot = svg.plot(Frame::new(56.0, 70.0, 300.0, 168.0), x_axis(), y_axis());
    plot.title("Each band at ±12 dB");
    for (class, _, set) in bands {
        for db in [12.0, -12.0] {
            let mut eq = flat;
            set(&mut eq, db);
            plot.line(curve(eq), class);
        }
    }

    let sweep = [100.0, 500.0, 2_000.0, 10_000.0];
    let mut plot = svg.plot(Frame::new(404.0, 70.0, 300.0, 168.0), x_axis(), y_axis());
    plot.title("Mid +12 dB, swept");
    for (hz, class) in sweep.into_iter().zip(RAMP) {
        let eq = EqPatch {
            mid_db: 12.0,
            mid_hz: hz,
            ..flat
        };
        plot.line(curve(eq), class);
        let label = if hz < 1_000.0 {
            format!("{hz:.0}")
        } else {
            format!("{:.0}k", hz / 1_000.0)
        };
        plot.label((hz, 12.0), (0.0, -6.0), &label, "small", Anchor::Middle);
    }
    svg
}

/// A 2793 Hz saw: a naive one aliases all over the spectrum, the synth's PolyBLEP saw much less.
fn band_limiting() -> Svg {
    const HZ: f32 = 2_793.0;
    let naive: Vec<f32> = (0..SR as usize)
        .map(|i| 2.0 * (i as f32 * HZ / SR).fract() - 1.0)
        .collect();
    let mut patch = bare();
    patch.chains[0].carrier.waveform = Waveform::Saw;
    set_fixed(&mut patch.chains[0].carrier, HZ);
    let ours = hold(&patch, 69, 1.2);
    let cases = [
        ("Naive saw", spectrum(&naive, SR)),
        ("Tumeric FM saw (PolyBLEP)", steady_spectrum(&ours)),
    ];

    let mut svg = Svg::new(
        720.0,
        372.0,
        "Spectrum of a 2793 Hz saw at 48 kHz: the naive saw's aliases fill the gaps between \
         harmonics; the band-limited saw's are far lower",
    );
    for (index, (title, spectrum)) in cases.into_iter().enumerate() {
        let frame = Frame::new(56.0, 40.0 + index as f32 * 160.0, 648.0, 112.0);
        let mut x =
            Axis::linear(0.0, SR / 2.0).ticks((1..=8).map(|k| (k as f32 * HZ, k.to_string())));
        if index == 1 {
            x = x.title("harmonic of 2793 Hz; everything between them is aliasing");
        }
        let y = Axis::linear(-100.0, 0.0).ticks([(0.0, "0 dB"), (-40.0, "−40"), (-80.0, "−80")]);
        let mut plot = svg.plot(frame, x, y);
        plot.title_left(title);
        plot.line(peak_hold(&spectrum, 648, 1.0, -120.0), "output thin");
    }
    svg
}

/// Carrier 1 taking A1 (ratio 1) and A2 (ratio 3) in its input box at phase depth 1, chain 2
/// off: the same two sources added, and stacked either way at index 1.5.
fn input_modes() -> Svg {
    let cases = [
        (InputMode::Parallel, "A1+A2", "parallel, balance centre"),
        (InputMode::FirstIntoSecond, "A1▶A2", "A1 into A2, stack 1.5"),
        (InputMode::SecondIntoFirst, "A2▶A1", "A2 into A1, stack 1.5"),
    ];
    let row = 84.0;
    let mut svg = Svg::new(
        720.0,
        58.0 + cases.len() as f32 * row + 34.0,
        "Spectra of Carrier 1 driven by A1 and A2 added, and stacked in either order",
    );
    svg.text(
        16.0,
        22.0,
        "Carrier 1 at 1×, A1 at 1×, A2 at 3×, phase depth 1, note A2 (110 Hz)",
        "muted small",
        Anchor::Start,
    );
    for (index, (mode, name, detail)) in cases.into_iter().enumerate() {
        let mut patch = bare();
        let [one, two] = &mut patch.chains;
        one.mod_a.enabled = true;
        set_ratio(&mut one.mod_a.operator, 1.0);
        two.enabled = false;
        two.mod_a.enabled = true;
        set_ratio(&mut two.mod_a.operator, 3.0);
        let input = &mut one.carrier_input;
        input.sources = [true, true];
        input.mode = mode;
        input.balance = 0.0;
        input.stack = 1.5;
        input.depths = phase_depth(1.0);
        let partials = partials(&patch, 16.5);

        let last = index == cases.len() - 1;
        let frame = Frame::new(170.0, 52.0 + index as f32 * row, 534.0, row - 30.0);
        let mut x = Axis::linear(0.0, 16.5).ticks((0..=16).map(|k| {
            let label = if last && k % 2 == 0 {
                k.to_string()
            } else {
                String::new()
            };
            (k as f32, label)
        }));
        if last {
            x = x.title("frequency, in multiples of the note");
        }
        let y = Axis::linear(0.0, 0.8).ticks([(0.0, "")]);
        let mut plot = svg.plot(frame, x, y);
        plot.stems(&partials, "output", 2.5);
        svg.text(16.0, frame.y + 18.0, name, "title", Anchor::Start);
        svg.text(16.0, frame.y + 34.0, detail, "muted small", Anchor::Start);
    }
    svg
}

/// The parallel weights of an input box's two sources across the balance range.
fn balance() -> Svg {
    let points: Vec<(f32, [f32; 2])> = (0..=200)
        .map(|i| {
            let balance = -1.0 + i as f32 / 100.0;
            (balance, balance_weights(balance))
        })
        .collect();
    let mut svg = Svg::new(
        720.0,
        236.0,
        "Parallel balance: both sources at full weight in the centre, one fading out toward \
         either end",
    );
    svg.legend(
        56.0,
        22.0,
        &[
            ("output", "first source (B1 or A1)"),
            ("input", "second source (B2 or A2)"),
        ],
    );
    let frame = Frame::new(72.0, 62.0, 600.0, 120.0);
    let x = Axis::linear(-1.0, 1.0)
        .ticks([
            (-1.0, "−1 · 100:0"),
            (-0.5, "−0.5 · 100:50"),
            (0.0, "0 · 100:100"),
            (0.5, "0.5 · 50:100"),
            (1.0, "1 · 0:100"),
        ])
        .title("balance · weights as the knob shows them, in percent");
    let y = Axis::linear(0.0, 1.1)
        .ticks([(0.0, "0"), (0.5, "0.5"), (1.0, "1")])
        .title("weight");
    let mut plot = svg.plot(frame, x, y);
    plot.line(points.iter().map(|&(b, w)| (b, w[1])), "input");
    plot.line(points.iter().map(|&(b, w)| (b, w[0])), "output");
    svg
}

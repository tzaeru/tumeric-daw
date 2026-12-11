//! The four modulation targets, measured against their textbook spectra.

use crate::common::*;
use analysis::bessel_j;
use fm_core::{ModDepths, Patch, Waveform};

const A2: u8 = 45; // 110 Hz

/// Carrier 1 at `carrier_ratio` × the note, modulated by A1 (a sine) through its input box's
/// `depths`.
fn modulated(
    carrier_ratio: u8,
    modulator_pitch: impl Fn(&mut fm_core::OperatorPatch),
    depths: ModDepths,
) -> Patch {
    let mut patch = sine_patch();
    let chain = &mut patch.chains[0];
    ratio(carrier_ratio, 0.0)(&mut chain.carrier);
    chain.mod_a.enabled = true;
    modulator_pitch(&mut chain.mod_a.operator);
    chain.carrier_input.depths = depths;
    patch
}

/// `modulated` with A1 a constant +1, for a target's static effect.
fn constant(carrier_ratio: u8, depths: ModDepths) -> Patch {
    modulated(carrier_ratio, constant_modulator, depths)
}

/// Plays `key` and checks the magnitude at each `(hz, expected)` partial.
fn assert_spectrum(
    what: &str,
    patch: &Patch,
    key: u8,
    sample_rate: f32,
    partials: &[(f32, f32)],
    tolerance: f32,
) {
    let spectrum = steady_spectrum(&play_note(patch, sample_rate, key, 1.2), sample_rate);
    assert_partials(&spectrum, partials, tolerance, what);
}

#[test]
fn each_target_gives_its_textbook_spectrum() {
    // Phase: Bessel sidebands at any sample rate.
    for rate in [44_100.0, SR, 96_000.0] {
        for beta in [0.5, 1.0, 2.405, 4.0] {
            let patch = modulated(8, ratio(1, 0.0), depths(beta as f32, 0.0, 0.0, 0.0));
            let what = format!("PM β = {beta} at {rate} Hz");
            assert_spectrum(
                &what,
                &patch,
                A2,
                rate,
                &sidebands(880.0, 110.0, beta, 6),
                0.01,
            );
        }
    }

    // Phase at equal ratios: sin(θ + β sin θ) = Σ Jₙ(β) sin((1 + n)θ), so the lower sidebands
    // fold back and harmonic k gets J(k-1) + (-1)^k J(k+1).
    let beta = 1.5;
    let folded: Vec<(f32, f32)> = (1..=6)
        .map(|k| {
            let sign = if k % 2 == 0 { 1.0 } else { -1.0 };
            let expected = (bessel_j(k - 1, beta) + sign * bessel_j(k + 1, beta)).abs();
            (110.0 * k as f32, expected as f32)
        })
        .collect();
    let patch = modulated(1, ratio(1, 0.0), depths(beta as f32, 0.0, 0.0, 0.0));
    assert_spectrum("PM at 1:1", &patch, A2, SR, &folded, 0.01);

    // True FM: depth is relative to the carrier, so β = d · fc / fm, here with a fixed 100 Hz
    // modulator under an 880 Hz carrier...
    for depth in [0.1136, 0.25] {
        let beta = depth * 880.0 / 100.0;
        let patch = modulated(8, fixed(100.0), depths(0.0, depth as f32, 0.0, 0.0));
        let expected = sidebands(880.0, 100.0, beta, 5);
        assert_spectrum(
            &format!("FM depth {depth}"),
            &patch,
            A2,
            SR,
            &expected,
            0.015,
        );
    }
    // ...and with both at ratios it keeps its timbre across the keyboard: 0.5 · 4 = 2.
    for (key, note_hz) in [(45, 110.0), (57, 220.0)] {
        let patch = modulated(4, ratio(1, 0.0), depths(0.0, 0.5, 0.0, 0.0));
        let expected = sidebands(4.0 * note_hz, note_hz, 2.0, 3);
        assert_spectrum(
            &format!("FM at key {key}"),
            &patch,
            key,
            SR,
            &expected,
            0.015,
        );
    }
    // A constant m = 1 scales the phase increment by 1 + d.
    for (depth, expected) in [(1.0, 880.0), (0.5, 660.0), (0.25, 550.0)] {
        let patch = constant(1, depths(0.0, depth, 0.0, 0.0));
        let hz = steady_spectrum(&play_note(&patch, SR, 69, 1.2), SR).peak_hz(10.0);
        assert_close(hz, expected, 0.2, &format!("FM depth {depth} at m = 1"));
    }

    // Amplitude: sidebands at fc ± fm of half the depth, nothing further out; a constant
    // m = 1 gives a gain of 1 + d.
    let patch = modulated(8, ratio(1, 0.0), depths(0.0, 0.0, 0.6, 0.0));
    let expected = [
        (880.0, 1.0),
        (770.0, 0.3),
        (990.0, 0.3),
        (660.0, 0.0),
        (1100.0, 0.0),
    ];
    assert_spectrum("AM", &patch, A2, SR, &expected, 0.01);
    let patch = constant(1, depths(0.0, 0.0, 0.5, 0.0));
    assert_spectrum("AM at m = 1", &patch, 69, SR, &[(440.0, 1.5)], 0.01);

    // Shape: m = 1 moves a square to a 25 % pulse, whose harmonic n has amplitude
    // 4 / (nπ) · |sin(nπ / 4)|, so the 4th vanishes.
    let mut patch = constant(1, depths(0.0, 0.0, 0.0, shape_for_pulse_width(0.25)));
    patch.chains[0].carrier.waveform = Waveform::Square;
    let pi = std::f32::consts::PI;
    let expected = [
        (110.0, 4.0 / pi * (pi / 4.0).sin()),
        (220.0, 4.0 / (2.0 * pi)),
        (440.0, 0.0),
    ];
    assert_spectrum("pulse width", &patch, A2, SR, &expected, 0.01);
}

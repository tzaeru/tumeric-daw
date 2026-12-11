//! Broken and extreme settings stay finite and bounded, at any key and sample rate, and reset
//! silences at once.

use crate::common::*;
use analysis::{all_finite, peak};
use sub_core::{DriveCurve, FilterSlope, LfoRoute, LfoTarget, LfoWave, Patch, Synth};

/// Everything at its most: every wave and the noise full, bright harmonics, full detune, hard
/// fold, both filters fully resonant, the envelope wide open, every route at full depth.
fn everything() -> Patch {
    let mut patch = Patch::default();
    let source = &mut patch.source;
    for level in [
        &mut source.sine,
        &mut source.triangle,
        &mut source.saw,
        &mut source.square,
        &mut source.noise,
        &mut source.sub,
    ] {
        *level = 1.0;
    }
    source.harmonics = 1.0;
    source.pulse_width = 0.1;
    source.detune_cents = 50.0;
    patch.drive.amount = 1.0;
    patch.drive.curve = DriveCurve::Fold;
    patch.high_pass.cutoff_hz = 300.0;
    patch.high_pass.resonance = 1.0;
    patch.low_pass.resonance = 1.0;
    patch.low_pass.slope = FilterSlope::Db12;
    patch.low_pass.envelope_octaves = 6.0;
    patch.phantom.amount = 1.0;
    patch.phantom.speaker_hz = 400.0;
    let targets = [
        LfoTarget::Pitch,
        LfoTarget::Cutoff,
        LfoTarget::PulseWidth,
        LfoTarget::Pan,
    ];
    for (index, lfo) in patch.lfos.iter_mut().enumerate() {
        lfo.wave = if index == 0 {
            LfoWave::Square
        } else {
            LfoWave::Random
        };
        lfo.rate_hz = 30.0;
        lfo.routes = [0, 1].map(|route| LfoRoute {
            target: targets[2 * index + route],
            depth: 1.0,
        });
    }
    patch.level = 2.0;
    patch
}

#[test]
fn extreme_and_broken_settings_stay_finite_and_reset_silences_at_once() {
    for rate in [22_050.0, 48_000.0, 192_000.0] {
        let mut synth = Synth::new(rate);
        synth.set_patch(&everything());
        for key in [0, 21, 64, 108, 127] {
            synth.note_on(key, 1.0);
        }
        let len = (rate * 1.0) as usize;
        let (mut left, mut right) = (vec![0.0; len], vec![0.0; len]);
        for (l, r) in left.chunks_mut(256).zip(right.chunks_mut(256)) {
            synth.render(l, r);
        }
        assert!(all_finite(&left) && all_finite(&right), "{rate} Hz");
        let loudest = peak(&left).max(peak(&right));
        assert!(loudest < 60.0, "{rate} Hz: peak {loudest}");
    }

    // Broken values are clamped.
    let mut patch = everything();
    patch.source.saw = f32::NAN;
    patch.source.harmonics = f32::INFINITY;
    patch.source.pulse_width = -3.0;
    patch.low_pass.cutoff_hz = f32::NAN;
    patch.low_pass.envelope_octaves = f32::NEG_INFINITY;
    patch.high_pass.cutoff_hz = 1e9;
    patch.lfos[0].rate_hz = f32::NAN;
    patch.lfos[1].routes[0].depth = f32::NAN;
    patch.phantom.speaker_hz = 0.0;
    patch.amp.envelope.attack = f32::NAN;
    patch.voice.octave = 99;
    patch.level = f32::INFINITY;
    let mut synth = synth_with(&patch);
    synth.set_tempo(f32::NAN);
    synth.pitch_bend(f32::NAN);
    synth.note_on(60, f32::NAN);
    synth.note_on(60, 2.0);
    let take = render(&mut synth, 0.5);
    assert!(all_finite(&take.left) && all_finite(&take.right));

    // Reset silences the sounding voice at once.
    assert_eq!(synth.active_voices(), 1);
    synth.reset();
    let take = render(&mut synth, 0.1);
    assert_eq!(synth.active_voices(), 0);
    assert!(take.left.iter().all(|&x| x == 0.0));
}

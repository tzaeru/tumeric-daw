//! Extremes, nonsense values and the safety stage.

use crate::common::*;
use analysis::{all_finite, peak};
use pluck_core::{Body, CEILING, Excitation, KNEE, Patch, SympatheticSet};

/// Everything at once, at the edges of the ranges.
fn extreme(variant: usize) -> Patch {
    let mut patch = Patch::default();
    patch.excitation.mode = if variant.is_multiple_of(2) {
        Excitation::Pluck
    } else {
        Excitation::Strike
    };
    patch.excitation.hardness = 1.0;
    patch.excitation.position = if variant < 2 { 0.02 } else { 0.5 };
    patch.excitation.strike_width = 0.0001;
    patch.excitation.velocity = 1.0;
    patch.string.decay = if variant < 2 { 30.0 } else { 0.1 };
    patch.string.damping = if variant < 2 { 0.0 } else { 1.0 };
    patch.string.stiffness = 0.002;
    patch.string.courses = 3;
    patch.string.detune = 25.0;
    patch.string.spread = 1.0;
    patch.release.time = 0.01;
    patch.tremolo.enabled = true;
    patch.tremolo.hz = 30.0;
    patch.tremolo.humanize = 1.0;
    patch.body.body = Body::ALL[variant % 4];
    patch.body.amount = 1.0;
    patch.sympathetic.amount = 1.0;
    patch.sympathetic.set = SympatheticSet::Pentatonic;
    patch.pitch.bend_range = 12.0;
    patch.pitch.vibrato_cents = 50.0;
    patch.pitch.vibrato_hz = 10.0;
    patch.pitch.vibrato_delay = 0.0;
    patch.output.level = 2.0;
    patch.output.width = 1.5;
    patch
}

/// Values no host should send: NaN, infinities and far out of range.
fn nonsense() -> Patch {
    let mut patch = Patch::default();
    patch.excitation.hardness = f32::NAN;
    patch.excitation.position = -1.0;
    patch.excitation.strike_width = f32::INFINITY;
    patch.string.decay = f32::NAN;
    patch.string.damping = 7.0;
    patch.string.stiffness = f32::NEG_INFINITY;
    patch.string.courses = 0;
    patch.string.detune = f32::NAN;
    patch.release.time = -5.0;
    patch.tremolo.hz = f32::NAN;
    patch.tremolo.beats = 0.0;
    patch.sympathetic.amount = f32::INFINITY;
    patch.sympathetic.root = 200;
    patch.pitch.bend_range = f32::NAN;
    patch.output.level = f32::NAN;
    patch
}

#[test]
fn extremes_stay_finite_under_the_ceiling_and_quiet_playing_passes_untouched() {
    for (variant, patch) in (0..4).map(extreme).chain([nonsense()]).enumerate() {
        let mut synth = synth_with(&patch);
        synth.set_tempo(f32::NAN);
        synth.pitch_bend(f32::NAN);
        synth.note_on(200, f32::INFINITY);
        synth.note_on(60, f32::NAN);
        for key in [0, 21, 28, 60, 100, 108, 127] {
            synth.note_on(key, 1.0);
        }
        let mut take = render(&mut synth, 0.5);
        let early = peak(&take.left[seconds_to_samples(0.1)..]);
        synth.pitch_bend(1.0);
        render_more(&mut synth, &mut take, 0.3);
        synth.pitch_bend(-1.0);
        render_more(&mut synth, &mut take, 0.3);
        synth.release_all();
        render_more(&mut synth, &mut take, 1.0);
        for channel in [&take.left, &take.right] {
            assert!(all_finite(channel), "variant {variant}");
            // +6 dB of level and seven notes of three strings struck together at full force:
            // the safety stage keeps it under its ceiling.
            let peak = peak(channel);
            assert!(peak <= CEILING, "variant {variant}: peak {peak}");
            let denormal = channel.iter().any(|s| s.is_subnormal());
            assert!(!denormal, "variant {variant}");
        }
        // Struck 30 times a second with a 30 s decay, the strings still settle: the plectrum
        // stops some of each string's ringing before every stroke.
        let late = peak(&take.left[seconds_to_samples(0.6)..seconds_to_samples(0.8)]);
        assert!(
            late <= 2.0 * early,
            "variant {variant}: {early}, then {late}"
        );
    }

    // One note at the init level peaks well below the knee and passes untouched: halving the
    // level halves every sample.
    let mut patch = plain();
    let full = play(&patch, 60, 1.0, 0.5, 0.5);
    assert!(peak(&full) < KNEE, "{}", peak(&full));
    patch.output.level = 0.5;
    let half = play(&patch, 60, 1.0, 0.5, 0.5);
    let worst = full
        .iter()
        .zip(&half)
        .map(|(a, b)| (0.5 * a - b).abs())
        .fold(0.0, f32::max);
    assert!(worst < 1e-6, "{worst}");
}

//! Extreme settings: the output stays finite and bounded, and is exactly silent after the notes.

use crate::common::*;
use acid_core::{MotionPatch, Patch, Shape, Synth, Waveform};
use analysis::{all_finite, peak};

/// Everything on at once, as hard as it goes.
fn everything(waveform: Waveform) -> Patch {
    let mut patch = Patch {
        waveform,
        tuning_semitones: 12.0,
        accent: 1.0,
        accent_velocity: 0.0,
        volume: 1.0,
        ..Patch::default()
    };
    patch.filter.cutoff_hz = f32::INFINITY;
    patch.filter.resonance = 1.0;
    patch.filter.env_mod = 1.0;
    patch.follow.cutoff = 2.0;
    patch.follow.resonance = 0.5;
    patch.follow.velocity_octaves = 3.0;
    for (motion, shape) in patch.motions.iter_mut().zip([Shape::Random, Shape::Up]) {
        *motion = MotionPatch {
            shape,
            beats: 0.0,
            cutoff_octaves: 5.0,
            resonance: 1.0,
            env_mod: -1.0,
            decay: 1.0,
            drive: 1.0,
        };
    }
    patch.mutate.octave = 1.0;
    patch.mutate.slide = 0.5;
    patch.mutate.bars = 0;
    patch.drive.amount = 1.0;
    patch.drive.tone_hz = f32::NAN;
    patch.drive.accent = 1.0;
    patch
}

#[test]
fn extreme_settings_stay_bounded_and_end_in_exact_silence() {
    for sample_rate in [8_000.0, SR, 192_000.0] {
        for waveform in [Waveform::Saw, Waveform::Square] {
            let mut synth = Synth::new(sample_rate);
            synth.set_patch(&everything(waveform));
            synth.set_transport(999.0, Some(-7.3));
            for key in [0, 24, 60, 100, 127, 12, 90, 127] {
                synth.note_on(key, 1.0);
                let signal = render(&mut synth, 0.15);
                assert!(all_finite(&signal), "{sample_rate} {waveform:?} {key}");
                let loudest = peak(&signal);
                println!("{sample_rate} {waveform:?} {key}: {loudest}");
                assert!(loudest < 3.0, "{sample_rate} {waveform:?} {key}: {loudest}");
            }
            synth.sustain_pedal(true);
            synth.note_off(127);
            assert!(synth.is_active(), "the pedal holds");
            synth.release_all();
            render(&mut synth, 0.2);
            assert!(!synth.is_active(), "{sample_rate} {waveform:?}");
            let silence = render(&mut synth, 0.5);
            assert!(silence.iter().all(|&s| s == 0.0));
        }
    }
}

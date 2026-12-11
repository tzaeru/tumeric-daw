//! Extreme settings on both chip models: the output stays finite and bounded, and is exactly
//! silent after the notes.

use crate::common::*;
use analysis::{all_finite, peak};
use chip_core::{EnvelopePatch, FrameRate, Model, Patch, SweepMode, Waveform};

/// Everything on at once, as hard as it goes.
fn everything(model: Model) -> Patch {
    let mut patch = Patch::default();
    for (i, oscillator) in patch.oscillators.iter_mut().enumerate() {
        oscillator.enabled = true;
        oscillator.waveform = Waveform::ALL[(i * 3 + 1) % Waveform::ALL.len()];
        oscillator.ring = true;
        oscillator.sync = i == 1;
        oscillator.filtered = true;
        oscillator.coarse_semitones = [0, 24, -24][i];
        oscillator.envelope = EnvelopePatch {
            attack: 0,
            decay: 0,
            sustain: 15,
            release: 3,
        };
    }
    let filter = &mut patch.filter;
    filter.model = model;
    filter.resonance = 15;
    filter.band_pass = true;
    filter.envelope_amount = 2047.0;
    filter.lfo_depth = 2047.0;
    filter.lfo_hz = 20.0;
    let tricks = &mut patch.tricks;
    tricks.frame_rate = FrameRate::Smooth;
    tricks.sweep.mode = SweepMode::Up;
    tricks.sweep.depth = 1.0;
    tricks.sweep.hz = 20.0;
    tricks.vibrato.cents = 200.0;
    tricks.vibrato.delay = 0.0;
    tricks.slide.semitones = 24.0;
    tricks.drum.enabled = true;
    tricks.drum.drop_semitones = 48.0;
    patch
}

#[test]
fn extreme_settings_stay_bounded_and_end_in_exact_silence() {
    for model in [Model::Mos6581, Model::Mos8580] {
        for cutoff in [0.0, 100.0, 2047.0] {
            let mut patch = everything(model);
            patch.filter.cutoff = cutoff;
            let mut synth = synth_with(&patch);
            for key in [0, 24, 60, 100, 127, 12, 90, 127] {
                synth.note_on(key, 1.0);
            }
            let signal = render(&mut synth, 1.0);
            assert!(all_finite(&signal), "{model:?} {cutoff}");
            // Eight notes of three oscillators through the strongest resonance on both
            // outputs: the worst case measured is 2.4 (+7.6 dBFS) on the 8580.
            assert!(peak(&signal) < 3.0, "{model:?} {cutoff}: {}", peak(&signal));
            // Long after the release every voice has stopped and the output is exactly zero,
            // not a denormal tail from the filter or the DC blocker.
            synth.release_all();
            render(&mut synth, 1.0);
            assert_eq!(synth.active_voices(), 0, "{model:?} {cutoff}");
            render(&mut synth, 0.1);
            let silence = render(&mut synth, 1.0);
            assert!(silence.iter().all(|&s| s == 0.0), "{model:?} {cutoff}");
        }
    }
}

//! Extreme and nonsense settings stay finite.

use crate::common::*;
use fm_core::{InputMode, Patch, PitchMode, Waveform};

#[test]
fn extreme_and_nonsense_settings_stay_finite() {
    let waveforms = Waveform::ALL;
    for (index, waveform) in waveforms.into_iter().enumerate() {
        let mut patch = Patch::default();
        for chain in &mut patch.chains {
            chain.enabled = true;
            chain.transpose_semitones = 24;
            for modulator in [&mut chain.mod_a, &mut chain.mod_b] {
                modulator.enabled = true;
            }
            let modes = [
                InputMode::Parallel,
                InputMode::FirstIntoSecond,
                InputMode::SecondIntoFirst,
            ];
            for (slot, input) in [&mut chain.carrier_input, &mut chain.mod_a_input]
                .into_iter()
                .enumerate()
            {
                input.sources = [true, true];
                input.mode = modes[(index + slot) % modes.len()];
                input.stack = 10.0;
                input.balance = 0.0;
                input.depths = depths(10.0, 4.0, 1.0, 1.0);
            }
            for (slot, operator) in chain.operators_mut().into_iter().enumerate() {
                operator.waveform = waveforms[(index + slot) % waveforms.len()];
                operator.shape = 1.0;
                operator.feedback = 2.0;
                operator.coarse = 16;
                operator.fine = 1.0;
            }
            chain.mod_b.operator.pitch_mode = PitchMode::Fixed;
            chain.mod_b.operator.fixed_hz = 10_000.0;
        }
        patch.chains[0].carrier.waveform = waveform;
        for channel in &mut patch.mixer.channels {
            channel.eq.low_db = 12.0;
            channel.eq.mid_db = 12.0;
            channel.eq.high_db = 12.0;
        }
        patch.mixer.master_gain = 2.0;

        let mut synth = synth_with(&patch, SR);
        for key in [0, 21, 60, 108, 127] {
            synth.note_on(key, 1.0);
        }
        let mut take = render(&mut synth, 0.3);
        synth.pitch_bend(1.0);
        render_more(&mut synth, &mut take, 0.2);
        let signal = take.mono();
        assert!(analysis::all_finite(&signal), "{waveform:?}");
        assert!(
            analysis::peak(&signal) < 500.0,
            "{waveform:?}: {}",
            analysis::peak(&signal)
        );
    }

    // Nonsense values (NaN, infinities, negative frequencies) are clamped.
    let mut patch = sine_patch();
    let carrier = &mut patch.chains[0].carrier;
    carrier.level = f32::NAN;
    carrier.shape = f32::INFINITY;
    carrier.fixed_hz = -5.0;
    carrier.envelope.attack = f32::NAN;
    patch.chains[0].mod_a.enabled = true;
    patch.chains[0].carrier_input.depths = depths(f32::NAN, f32::INFINITY, -1.0, 99.0);
    patch.chains[0].carrier_input.balance = f32::NAN;
    patch.chains[0].carrier_input.stack = f32::INFINITY;
    patch.mixer.channels[0].pan = f32::NAN;
    patch.mixer.channels[0].eq.mid_hz = 0.0;
    let mut synth = synth_with(&patch, SR);
    synth.note_on(69, f32::INFINITY);
    synth.pitch_bend(f32::NAN);
    let take = render(&mut synth, 0.2);
    assert!(analysis::all_finite(&take.left) && analysis::all_finite(&take.right));
}

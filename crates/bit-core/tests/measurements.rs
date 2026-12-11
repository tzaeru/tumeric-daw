//! The whole effect under hostile input, swept settings and broken sample rates.

use analysis::{all_finite, noise};
use bit_core::{BitSfx, NormalizeMode, Settings};

const SR: f32 = 48_000.0;

fn normalize(mode: NormalizeMode, breadth: f32, strength: f32) -> Settings {
    let mut settings = Settings::default();
    settings.normalize.enabled = true;
    settings.normalize.mode = mode;
    settings.normalize.breadth = breadth;
    settings.normalize.strength = strength;
    settings
}

fn bittify(bits: f32, strength: f32) -> Settings {
    let mut settings = Settings::default();
    settings.bittify.enabled = true;
    settings.bittify.bits = bits;
    settings.bittify.strength = strength;
    settings
}

fn tone(low_pass_hz: f32, high_pass_hz: f32) -> Settings {
    let mut settings = Settings::default();
    settings.tone.enabled = true;
    settings.tone.low_pass_hz = low_pass_hz;
    settings.tone.high_pass_hz = high_pass_hz;
    settings
}

fn everything_on() -> Settings {
    let mut settings = normalize(NormalizeMode::PeakKeep, 6.0, 0.8);
    settings.bittify = bittify(5.0, 1.0).bittify;
    settings.tone = tone(3_000.0, 40.0).tone;
    settings.mix = 0.7;
    settings.output_gain = 1.5;
    settings
}

#[test]
fn output_stays_finite_under_hostile_input_sweeps_and_sample_rates() {
    let mut input = noise(4.0, 48_000, 3);
    input[1_000] = f32::NAN;
    input[2_000] = f32::INFINITY;
    input[3_000] = f32::NEG_INFINITY;
    input[4_000] = 1e30;
    let mut processor = BitSfx::new(SR);
    let mut settings = everything_on();
    let mut output = Vec::with_capacity(input.len());
    for (i, &sample) in input.iter().enumerate() {
        let sweep = (i as f32 / 4_800.0).sin() * 0.5 + 0.5;
        settings.normalize.breadth = 1.0 + 63.0 * sweep;
        settings.normalize.mode = if i % 9_000 < 4_500 {
            NormalizeMode::PeakKeep
        } else {
            NormalizeMode::Hold
        };
        settings.bittify.bits = 1.0 + 15.0 * (1.0 - sweep);
        settings.tone.low_pass_hz = 200.0 + 19_800.0 * sweep;
        settings.tone.high_pass_hz = 5.0 + 1_995.0 * (1.0 - sweep);
        settings.rate.enabled = i % 7_000 < 5_000;
        settings.rate.rate_hz = 50.0 + 47_950.0 * sweep;
        let mut frame = [sample];
        processor.process_frame(&mut frame, &settings);
        output.push(frame[0]);
    }
    assert!(all_finite(&output));

    // Tiny, zero and NaN sample rates do not panic either.
    for rate in [0.0f32, 1.0, 2.0, f32::NAN, -1.0] {
        let mut sfx = BitSfx::new(SR);
        sfx.set_sample_rate(rate);
        let mut settings = Settings::default();
        settings.tone.enabled = true;
        for _ in 0..64 {
            let mut frame = [0.1f32, -0.1];
            sfx.process_frame(&mut frame, &settings);
            assert!(all_finite(&frame), "rate {rate}: {frame:?}");
        }
    }
}

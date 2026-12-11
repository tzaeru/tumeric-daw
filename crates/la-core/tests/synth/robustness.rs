//! Extremes and nonsense values: the output stays finite, bounded and free of denormals.

use crate::common::*;
use la_core::{Patch, PcmWave, Source, Structure, Wave};

/// Everything at once and at its limits.
fn extreme(variant: usize) -> Patch {
    let mut patch = Patch::default();
    for (index, partial) in patch.partials.iter_mut().enumerate() {
        let slot = index + variant;
        partial.enabled = true;
        partial.wave.source = if slot.is_multiple_of(2) {
            Source::Synth
        } else {
            Source::Pcm
        };
        partial.wave.wave = if slot.is_multiple_of(3) {
            Wave::Saw
        } else {
            Wave::Square
        };
        partial.wave.pcm = PcmWave::ALL[slot % PcmWave::ALL.len()];
        partial.wave.pulse_width = 1.0;
        partial.wave.pulse_width_velocity = -1.0;
        partial.wave.pulse_width_lfo = 1.0;
        partial.pitch.coarse = if slot.is_multiple_of(2) { 36 } else { -36 };
        partial.pitch.key_follow = 2.0;
        partial.pitch.vibrato_cents = 200.0;
        partial.pitch.envelope.depth = if slot.is_multiple_of(2) { 36.0 } else { -36.0 };
        partial.pitch.envelope.decay = 0.3;
        partial.tvf.cutoff_hz = if slot.is_multiple_of(2) {
            20.0
        } else {
            20_000.0
        };
        partial.tvf.resonance = 1.0;
        partial.tvf.key_follow = 2.0;
        partial.tvf.velocity = 1.0;
        partial.tvf.envelope_octaves = if slot.is_multiple_of(2) { 8.0 } else { -8.0 };
        partial.tvf.envelope.decay = 0.05;
        partial.tva.time_key_follow = 1.0;
    }
    patch.structures = [Structure::Ring, Structure::RingDry];
    patch.common.volume = 2.0;
    patch.common.vintage = (variant % 2) as f32;
    patch.common.lfo_rate_hz = 20.0;
    patch.common.lfo_delay = 0.0;
    patch
}

/// Values no host should send: NaN, infinities and far out of range.
fn nonsense() -> Patch {
    let mut patch = square();
    let partial = &mut patch.partials[0];
    partial.tva.level = f32::NAN;
    partial.tva.pan = f32::INFINITY;
    partial.tva.envelope.attack = f32::NAN;
    partial.tva.envelope.release = -3.0;
    partial.tvf.cutoff_hz = -5.0;
    partial.tvf.resonance = f32::NAN;
    partial.tvf.envelope_octaves = f32::NEG_INFINITY;
    partial.pitch.coarse = i32::MAX;
    partial.pitch.fine_cents = f32::NAN;
    partial.pitch.key_follow = f32::INFINITY;
    partial.wave.pulse_width = 9.0;
    patch.common.volume = f32::NAN;
    patch.common.lfo_rate_hz = f32::INFINITY;
    patch.common.portamento = f32::NAN;
    patch.common.vintage = -1.0;
    patch
}

#[test]
fn extreme_and_nonsense_settings_stay_finite_and_bounded() {
    for (variant, patch) in (0..4).map(extreme).chain([nonsense()]).enumerate() {
        let mut synth = synth_with(&patch);
        synth.pitch_bend(f32::NAN);
        synth.note_on(200, f32::INFINITY);
        for key in [0, 21, 60, 108, 127] {
            synth.note_on(key, 1.0);
        }
        let mut take = render(&mut synth, 0.3);
        synth.pitch_bend(1.0);
        render_more(&mut synth, &mut take, 0.3);
        synth.release_all();
        render_more(&mut synth, &mut take, 1.0);
        for channel in [&take.left, &take.right] {
            assert!(analysis::all_finite(channel), "variant {variant}");
            let peak = analysis::peak(channel);
            // +6 dB of master, five keys, every partial at full resonance and ringing: within
            // 3.5 dB of full scale.
            assert!(peak < 1.5, "variant {variant}: peak {peak}");
            assert!(
                !channel.iter().any(|s| s.is_subnormal()),
                "variant {variant}: denormal"
            );
        }
    }
}

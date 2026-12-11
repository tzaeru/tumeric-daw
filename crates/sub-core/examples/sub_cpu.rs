//! Measures the worst case the synth is built for: 16 voices of every wave with detune, the
//! sub, noise, drive, a moving 24 dB low-pass, Phantom and both LFOs, at 48 kHz; then without
//! each part.
//!
//! `cargo run -p sub-core --example sub_cpu --profile fast`

use std::time::Instant;

use sub_core::{DriveCurve, LfoRoute, LfoTarget, LfoWave, MAX_VOICES, Patch, Synth};

const SAMPLE_RATE: f32 = 48_000.0;
const SECONDS: f32 = 10.0;
const BLOCK: usize = 256;

fn main() {
    let mut patch = Patch::default();
    let source = &mut patch.source;
    source.sine = 0.5;
    source.triangle = 0.3;
    source.saw = 0.5;
    source.square = 0.3;
    source.noise = 0.1;
    source.sub = 0.5;
    source.harmonics = 0.7;
    source.detune_cents = 10.0;
    patch.drive.amount = 0.3;
    patch.drive.curve = DriveCurve::Warm;
    patch.low_pass.envelope_octaves = 3.0;
    patch.low_pass.envelope.sustain = 0.3;
    patch.phantom.amount = 0.7;
    patch.lfos[0].routes[0] = LfoRoute {
        target: LfoTarget::Pitch,
        depth: 0.01,
    };
    patch.lfos[1].wave = LfoWave::Drift;
    patch.lfos[1].routes = [
        LfoRoute {
            target: LfoTarget::Cutoff,
            depth: 0.2,
        },
        LfoRoute {
            target: LfoTarget::PulseWidth,
            depth: 0.3,
        },
    ];

    let without = |change: fn(&mut Patch)| {
        let mut changed = patch;
        change(&mut changed);
        changed
    };
    let cases = [
        ("everything", patch),
        ("no detune", without(|p| p.source.detune_cents = 0.0)),
        ("no harmonic sine", without(|p| p.source.sine = 0.0)),
        ("no drive", without(|p| p.drive.amount = 0.0)),
        ("no phantom", without(|p| p.phantom.amount = 0.0)),
        (
            "no lfos",
            without(|p| {
                p.lfos
                    .iter_mut()
                    .for_each(|lfo| lfo.routes = Default::default())
            }),
        ),
        (
            "a bare saw",
            without(|p| {
                *p = Patch::default();
            }),
        ),
    ];

    for (name, patch) in cases {
        let mut synth = Synth::new(SAMPLE_RATE);
        synth.set_patch(&patch);
        for voice in 0..MAX_VOICES {
            synth.note_on(28 + 3 * voice as u8, 0.8);
        }
        let frames = (SECONDS * SAMPLE_RATE) as usize;
        let (mut left, mut right) = (vec![0.0f32; BLOCK], vec![0.0f32; BLOCK]);
        let started = Instant::now();
        for _ in 0..frames / BLOCK {
            synth.render(&mut left, &mut right);
        }
        let elapsed = started.elapsed().as_secs_f32();
        println!(
            "{name:>18}: {:5.1} % of one core for {MAX_VOICES} voices, {:4.2} % per voice",
            100.0 * elapsed / SECONDS,
            100.0 * elapsed / SECONDS / MAX_VOICES as f32
        );
    }
}

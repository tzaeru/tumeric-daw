//! Measures the worst case the synth is built for: 16 voices of three stiff strings each,
//! vibrato on, sympathetic strings and the body on, at 48 kHz; then without each part. Then
//! the cost of a note-on burst: sixteen low, stiff triple-course notes on one sample, at 48
//! and 192 kHz.
//!
//! `cargo run -p pluck-core --example pluck_cpu --profile fast`

use std::time::Instant;

use pluck_core::{Body, MAX_VOICES, Patch, SympatheticSet, Synth};

const SAMPLE_RATE: f32 = 48_000.0;
const SECONDS: f32 = 10.0;
const BLOCK: usize = 256;

fn main() {
    let mut patch = Patch::default();
    patch.string.courses = 3;
    patch.string.detune = 4.0;
    patch.string.spread = 0.5;
    patch.string.stiffness = 4e-4;
    patch.string.decay = 20.0;
    patch.release.let_ring = true;
    patch.pitch.vibrato_cents = 10.0;
    patch.pitch.vibrato_delay = 0.0;
    patch.body.body = Body::Box;
    patch.body.amount = 0.8;
    patch.sympathetic.amount = 0.8;
    patch.sympathetic.set = SympatheticSet::Pentatonic;

    let without = |change: fn(&mut Patch)| {
        let mut changed = patch;
        change(&mut changed);
        changed
    };
    let cases = [
        ("everything", patch),
        ("no stiffness", without(|p| p.string.stiffness = 0.0)),
        ("no vibrato", without(|p| p.pitch.vibrato_cents = 0.0)),
        (
            "no sympathetic strings",
            without(|p| p.sympathetic.amount = 0.0),
        ),
        ("no body", without(|p| p.body.amount = 0.0)),
        (
            "bare strings",
            without(|p| {
                p.string.stiffness = 0.0;
                p.pitch.vibrato_cents = 0.0;
                p.body.amount = 0.0;
                p.sympathetic.amount = 0.0;
            }),
        ),
    ];
    for (label, patch) in cases {
        let mut synth = Synth::new(SAMPLE_RATE);
        synth.set_patch(&patch);
        let (mut left, mut right) = (vec![0.0f32; BLOCK], vec![0.0f32; BLOCK]);
        let blocks = (SECONDS * SAMPLE_RATE) as usize / BLOCK;
        let started = Instant::now();
        for block in 0..blocks {
            // Every half second, strike all sixteen notes again so every voice stays busy.
            if block % (SAMPLE_RATE as usize / 2 / BLOCK) == 0 {
                for key in 0..MAX_VOICES as u8 {
                    synth.note_on(40 + 2 * key, 0.8);
                }
            }
            synth.render(&mut left, &mut right);
        }
        let elapsed = started.elapsed().as_secs_f64();
        assert_eq!(synth.active_voices(), MAX_VOICES);
        println!(
            "{label}: {:.3} s for {SECONDS} s of audio, {:.1} % of one core",
            elapsed,
            100.0 * elapsed / SECONDS as f64
        );
    }
    for sample_rate in [48_000.0, 192_000.0] {
        let mut soft = patch;
        soft.excitation.hardness = 0.0;
        soft.excitation.position = 0.5;
        note_on_burst("the softest pluck, velocity 0.3", &soft, 0.3, sample_rate);
        note_on_burst("the init pluck, velocity 0.8", &patch, 0.8, sample_rate);
    }
}

/// Times sixteen note-ons on one sample (E1 up, so the strings are long, on three stiff strings
/// each), after the voices have played, and compares the worst with a 64-sample buffer.
fn note_on_burst(label: &str, patch: &Patch, velocity: f32, sample_rate: f32) {
    let mut synth = Synth::new(sample_rate);
    let mut patch = *patch;
    patch.string.stiffness = 0.002;
    synth.set_patch(&patch);
    let (mut left, mut right) = (vec![0.0f32; BLOCK], vec![0.0f32; BLOCK]);
    let mut times = Vec::new();
    for round in 0..30 {
        for key in 0..MAX_VOICES as u8 {
            synth.note_off(28 + key + (round % 2) as u8);
        }
        synth.render(&mut left, &mut right);
        let started = Instant::now();
        for key in 0..MAX_VOICES as u8 {
            synth.note_on(28 + key + ((round + 1) % 2) as u8, velocity);
        }
        times.push(started.elapsed().as_secs_f64() * 1e6);
        for _ in 0..8 {
            synth.render(&mut left, &mut right);
        }
    }
    times.sort_by(f64::total_cmp);
    let buffer = 64.0 / sample_rate as f64 * 1e6;
    println!(
        "16 note-ons at {} kHz, {label}: median {:.0} µs, worst {:.0} µs (a 64-sample buffer is {buffer:.0} µs)",
        sample_rate / 1000.0,
        times[times.len() / 2],
        times[times.len() - 1]
    );
}

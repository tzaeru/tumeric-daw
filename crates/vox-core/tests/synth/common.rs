//! Rendering and measuring helpers shared by the tests.

use vox_core::Synth;

pub const SR: f32 = 48_000.0;
/// Render in blocks like a host would.
const BLOCK: usize = 64;
/// No word takes longer than this.
const LONGEST: f32 = 6.0;

pub fn seconds_to_samples(seconds: f32) -> usize {
    (seconds * SR).round() as usize
}

pub fn render(synth: &mut Synth, seconds: f32) -> Vec<f32> {
    let length = seconds_to_samples(seconds);
    let (mut left, mut right) = (vec![0.0; length], vec![0.0; length]);
    for (l, r) in left.chunks_mut(BLOCK).zip(right.chunks_mut(BLOCK)) {
        synth.render(l, r);
    }
    assert_eq!(left, right, "the voice is mono");
    left
}

pub fn render_until_idle(synth: &mut Synth) -> Vec<f32> {
    let mut out = Vec::new();
    while !synth.is_idle() && out.len() < seconds_to_samples(LONGEST) {
        out.extend(render(synth, 0.01));
    }
    out
}

/// How long the signal is above -50 dBFS, first to last, in seconds.
pub fn sounding_seconds(signal: &[f32]) -> f32 {
    let loud = |sample: &f32| sample.abs() > 0.003;
    let first = signal.iter().position(loud).unwrap_or(0);
    let last = signal.iter().rposition(loud).unwrap_or(0);
    (last - first) as f32 / SR
}

//! Rendering helpers shared by the tests.

use acid_core::{Patch, Synth};

pub const SR: f32 = 48_000.0;
/// Render in blocks like a host would.
const BLOCK: usize = 64;

pub fn synth_with(patch: &Patch) -> Synth {
    let mut synth = Synth::new(SR);
    synth.set_patch(patch);
    synth
}

/// `seconds` of output (left and right are the same).
pub fn render(synth: &mut Synth, seconds: f32) -> Vec<f32> {
    let len = (seconds * synth.sample_rate()).round() as usize;
    let mut left = vec![0.0; len];
    let mut right = vec![0.0; len];
    for (l, r) in left.chunks_mut(BLOCK).zip(right.chunks_mut(BLOCK)) {
        synth.render(l, r);
    }
    assert_eq!(left, right, "mono duplicated to stereo");
    left
}

/// Plays 16ths of `key` at 150 BPM from `beats` on, each held for half its step, and returns
/// each step's sound.
pub fn sixteenths(patch: &Patch, key: u8, beats: f64, steps: usize) -> Vec<Vec<f32>> {
    let mut synth = synth_with(patch);
    synth.set_transport(150.0, Some(beats));
    (0..steps)
        .map(|_| {
            synth.note_on(key, 0.8);
            let mut step = render(&mut synth, 0.05);
            synth.note_off(key);
            step.extend(render(&mut synth, 0.05));
            step
        })
        .collect()
}

//! Rendering helpers shared by the tests.

use chip_core::{Patch, Synth};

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

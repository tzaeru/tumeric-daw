//! Rendering helpers shared by the tests.

use pluck_core::{Patch, Synth};

pub const SR: f32 = 48_000.0;
/// Render in blocks like a host would.
const BLOCK: usize = 64;

/// The init patch with velocity sensitivity off, so every note is at the reference level.
pub fn plain() -> Patch {
    let mut patch = Patch::default();
    patch.excitation.velocity = 0.0;
    patch
}

pub fn synth_with(patch: &Patch) -> Synth {
    let mut synth = Synth::new(SR);
    synth.set_patch(patch);
    synth
}

pub fn seconds_to_samples(seconds: f32) -> usize {
    (seconds * SR).round() as usize
}

/// Stereo output.
pub struct Take {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

impl Take {
    /// The two channels' average.
    pub fn mono(&self) -> Vec<f32> {
        self.left
            .iter()
            .zip(&self.right)
            .map(|(l, r)| 0.5 * (l + r))
            .collect()
    }
}

pub fn render(synth: &mut Synth, seconds: f32) -> Take {
    let mut take = Take {
        left: Vec::new(),
        right: Vec::new(),
    };
    render_more(synth, &mut take, seconds);
    take
}

pub fn render_more(synth: &mut Synth, take: &mut Take, seconds: f32) {
    let length = seconds_to_samples(seconds);
    let (mut left, mut right) = (vec![0.0; length], vec![0.0; length]);
    for (l, r) in left.chunks_mut(BLOCK).zip(right.chunks_mut(BLOCK)) {
        synth.render(l, r);
    }
    take.left.extend(left);
    take.right.extend(right);
}

/// Plays `key` from the start, lets go after `hold` seconds and returns `seconds` of the mono
/// output.
pub fn play(patch: &Patch, key: u8, velocity: f32, hold: f32, seconds: f32) -> Vec<f32> {
    let mut synth = synth_with(patch);
    synth.note_on(key, velocity);
    let mut take = render(&mut synth, hold.min(seconds));
    synth.note_off(key);
    render_more(&mut synth, &mut take, (seconds - hold).max(0.0));
    take.mono()
}

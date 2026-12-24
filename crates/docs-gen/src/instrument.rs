//! Playing notes on the synths and the sampler, the same way for each.

use crate::signals::SR;

/// What the synths and the sampler share: notes in, stereo out.
pub trait Instrument {
    fn note_on(&mut self, key: u8, velocity: f32);
    fn note_off(&mut self, key: u8);
    fn render(&mut self, left: &mut [f32], right: &mut [f32]);
}

macro_rules! instruments {
    ($($synth:ty),*) => {$(
        impl Instrument for $synth {
            fn note_on(&mut self, key: u8, velocity: f32) {
                self.note_on(key, velocity);
            }
            fn note_off(&mut self, key: u8) {
                self.note_off(key);
            }
            fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
                self.render(left, right);
            }
        }
    )*};
}

instruments!(
    acid_synth::acid_core::Synth,
    chip_core::Synth,
    fm_core::Synth,
    hybrid_synth::hybrid_core::Synth,
    la_core::Synth,
    pluck_synth::pluck_core::Synth,
    sampler_core::Sampler,
    sub_synth::sub_core::Synth,
    vox_core::Synth
);

/// A note: key, velocity, and start and length in seconds.
pub type Note = (u8, f32, f32, f32);

/// Plays `notes` on `synth` and returns `seconds` of its left and right output, each stretch
/// between events rendered whole or, with `block`, in blocks of that many frames.
pub fn play(
    synth: &mut impl Instrument,
    notes: &[Note],
    seconds: f32,
    block: Option<usize>,
) -> [Vec<f32>; 2] {
    let mut events: Vec<(usize, bool, u8, f32)> = notes
        .iter()
        .flat_map(|&(key, velocity, start, length)| {
            [
                ((start * SR) as usize, true, key, velocity),
                (((start + length) * SR) as usize, false, key, 0.0),
            ]
        })
        .collect();
    events.sort_by_key(|event| (event.0, event.1));
    let total = (seconds * SR) as usize;
    let (mut left, mut right) = (vec![0.0; total], vec![0.0; total]);
    let mut position = 0;
    for (at, on, key, velocity) in events.into_iter().chain([(total, false, 0, 0.0)]) {
        let at = at.min(total);
        let (l, r) = (&mut left[position..at], &mut right[position..at]);
        match block {
            Some(block) => {
                for (l, r) in l.chunks_mut(block).zip(r.chunks_mut(block)) {
                    synth.render(l, r);
                }
            }
            None => synth.render(l, r),
        }
        position = at;
        if at < total {
            if on {
                synth.note_on(key, velocity);
            } else {
                synth.note_off(key);
            }
        }
    }
    [left, right]
}

/// The two channels summed and scaled by `gain`.
pub fn mix([left, right]: [Vec<f32>; 2], gain: f32) -> Vec<f32> {
    left.iter()
        .zip(&right)
        .map(|(l, r)| (l + r) * gain)
        .collect()
}

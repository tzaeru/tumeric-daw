//! Input diffusion: a chain of Schroeder allpasses that smears each input click into a dense
//! burst before it reaches the tank, without colouring the spectrum.

use crate::allpass::Allpass;

/// Allpass lengths in ms at size scale 1, per channel; the two channels differ a little so
/// the tank receives decorrelated bursts.
pub(super) const LENGTHS_MS: [[f32; STAGES]; 2] =
    [[4.77, 3.59, 12.73, 9.31], [4.49, 3.83, 12.07, 9.89]];
const GAINS: [f32; STAGES] = [0.75, 0.75, 0.625, 0.625];
pub(super) const STAGES: usize = 4;

#[derive(Clone, Debug)]
pub(super) struct Diffuser {
    stages: [Allpass; STAGES],
}

impl Diffuser {
    pub fn new(max_delay: usize) -> Self {
        Self {
            stages: std::array::from_fn(|_| Allpass::new(max_delay)),
        }
    }

    /// `lengths` in samples.
    pub fn process(&mut self, input: f32, lengths: &[f32; STAGES]) -> f32 {
        let mut x = input;
        for ((stage, &length), &gain) in self.stages.iter_mut().zip(lengths).zip(&GAINS) {
            x = stage.process(x, length, gain);
        }
        x
    }

    pub fn clear(&mut self) {
        for stage in &mut self.stages {
            stage.clear();
        }
    }
}

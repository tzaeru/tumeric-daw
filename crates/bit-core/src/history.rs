use crate::LATENCY;

const LEN: usize = 128;
const MASK: usize = LEN - 1;
const _: () = assert!(LEN.is_power_of_two() && LEN > LATENCY);

/// The most recent input samples of one channel. The processor reads `LATENCY` frames behind
/// the newest one, which gives Normalize its lookahead and the dry path its delay.
#[derive(Clone)]
pub(crate) struct History {
    samples: [f32; LEN],
    newest: usize,
}

impl History {
    pub fn new() -> Self {
        Self {
            samples: [0.0; LEN],
            newest: 0,
        }
    }

    pub fn push(&mut self, sample: f32) {
        self.newest = (self.newest + 1) & MASK;
        self.samples[self.newest] = sample;
    }

    /// The sample pushed `age` frames ago; age 0 is the newest.
    pub fn get(&self, age: usize) -> f32 {
        self.samples[self.newest.wrapping_sub(age) & MASK]
    }
}

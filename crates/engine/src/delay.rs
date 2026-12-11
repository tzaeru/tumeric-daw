//! The delay lines that make up for plugin latency on the audio thread. [`crate::latency`]
//! decides, on the main thread, how long each one is.

/// The longest a track, a sidechain or an effect's input is held back, in seconds. Chains
/// that differ by more stay that much apart.
pub const MAX_COMPENSATION_SECONDS: f64 = 1.0;

/// [`MAX_COMPENSATION_SECONDS`] in frames.
pub(crate) fn reach(sample_rate: f64) -> usize {
    (MAX_COMPENSATION_SECONDS * sample_rate).ceil() as usize
}

/// The last frames of a stereo signal, to be read back any number of frames late.
pub(crate) struct History {
    left: Vec<f32>,
    right: Vec<f32>,
    /// Where the next frame goes.
    next: usize,
    reach: usize,
}

impl History {
    /// Keeps enough to read a block of up to `max_block` frames up to `reach` frames late.
    /// Main thread only.
    pub fn new(reach: usize, max_block: usize) -> Self {
        let size = (reach + max_block).max(1);
        Self {
            left: vec![0.0; size],
            right: vec![0.0; size],
            next: 0,
            reach,
        }
    }

    /// Adds a block, of at most the `max_block` this was made for.
    pub fn push(&mut self, left: &[f32], right: &[f32]) {
        let size = self.left.len();
        let frames = left.len().min(right.len()).min(size);
        let first = frames.min(size - self.next);
        for (line, block) in [(&mut self.left, left), (&mut self.right, right)] {
            line[self.next..self.next + first].copy_from_slice(&block[..first]);
            line[..frames - first].copy_from_slice(&block[first..frames]);
        }
        self.next = (self.next + frames) % size;
    }

    /// Copies out the last pushed block as it was `delay` frames earlier: frame for frame what
    /// was pushed that long before. A delay beyond the reach is the reach.
    pub fn read(&self, delay: usize, left: &mut [f32], right: &mut [f32]) {
        let size = self.left.len();
        let frames = left.len().min(right.len()).min(size);
        let back = (delay.min(self.reach) + frames).min(size);
        let start = (self.next + size - back) % size;
        let first = frames.min(size - start);
        for (line, block) in [(&self.left, left), (&self.right, right)] {
            block[..first].copy_from_slice(&line[start..start + first]);
            block[first..frames].copy_from_slice(&line[..frames - first]);
        }
    }
}

/// A stereo delay of a fixed length, in place.
pub(crate) struct Hold {
    left: Vec<f32>,
    right: Vec<f32>,
    next: usize,
}

impl Hold {
    /// Main thread only.
    pub fn new(frames: usize) -> Self {
        Self {
            left: vec![0.0; frames],
            right: vec![0.0; frames],
            next: 0,
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let length = self.left.len();
        if length == 0 {
            return;
        }
        for (line, block) in [(&mut self.left, &mut *left), (&mut self.right, &mut *right)] {
            let mut next = self.next;
            for sample in block.iter_mut() {
                std::mem::swap(&mut line[next], sample);
                next = (next + 1) % length;
            }
        }
        self.next = (self.next + left.len().min(right.len())) % length;
    }
}

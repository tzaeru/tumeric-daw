//! Plugins with nothing to do rest. In a big song most tracks are silent at any one time, and
//! a reverb costs as much on silence as on sound.
//!
//! A plugin rests once nothing has gone in and nothing has come out for a while, its tail is
//! over and it does not ask to go on. It then gets only a block now and then, so that what
//! happens inside it (knobs turned in its editor, say) still comes through. The first block
//! with anything in it wakes it, so nothing is lost or late. See also
//! [`host::AudioProcessor::may_rest`].

/// How long all must have been silent, in seconds: longer than any latency worth having, so
/// that sound on its way through a plugin still comes out.
const SETTLED_SECONDS: f64 = 2.0;
/// A resting plugin still gets a block this often, in seconds.
const TURN_SECONDS: f64 = 0.05;

pub(crate) struct Rest {
    /// Frames since something last went in or came out.
    silent: u64,
    /// Frames since the plugin last got a block.
    missed: u64,
    /// Where in the turn its rest begins, 0 to 1, so that plugins resting together do not all
    /// have their turn in the same block.
    offset: f64,
}

impl Rest {
    /// `key` tells the plugins apart.
    pub fn new(key: u64) -> Self {
        const GOLDEN: f64 = 0.618_033_988_749_895;
        Self {
            silent: 0,
            missed: 0,
            offset: (key as f64 * GOLDEN).fract(),
        }
    }

    /// Whether to leave the plugin out of a block of `frames` in which nothing goes in.
    pub fn skips(&mut self, frames: usize, sample_rate: f64) -> bool {
        if (self.silent as f64) < SETTLED_SECONDS * sample_rate {
            return false;
        }
        self.missed += frames as u64;
        if self.missed as f64 >= TURN_SECONDS * sample_rate {
            self.missed = 0;
            return false;
        }
        true
    }

    /// The plugin got a block of `frames`; `silent` says that nothing went in or came out.
    pub fn heard(&mut self, frames: usize, sample_rate: f64, silent: bool) {
        if silent {
            self.silent = self.silent.saturating_add(frames as u64);
        } else {
            self.silent = 0;
            self.missed = (self.offset * TURN_SECONDS * sample_rate) as u64;
        }
    }
}

//! What the plugin, its background loader and its editor share.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};

use sampler_core::{BackgroundLoader, KitMailbox, LoadedKit};

use crate::params::SamplerParams;

#[derive(Default)]
pub struct Shared {
    /// Loads kits on its own thread and hands them to the audio thread.
    pub loader: BackgroundLoader,
    /// Keys the editor plays.
    pub audition: Audition,
}

impl Shared {
    pub fn mailbox(&self) -> &KitMailbox {
        self.loader.mailbox()
    }

    /// Loads the current kit on this thread. Not for the audio thread.
    pub fn load(&self, params: &SamplerParams) -> Arc<LoadedKit> {
        self.loader.load_now(&params.kit())
    }

    /// After an edit or a state load: loads the current kit on the loader thread, so decoding a
    /// new file never holds up the caller. Nothing happens when the kit is unchanged.
    pub fn request_load(&self, params: &SamplerParams) {
        self.loader.request(params.kit());
    }

    /// Loads the kit again, reading `file` anew.
    pub fn reload(&self, params: &SamplerParams, file: &str) {
        self.loader.reload(params.kit(), file);
    }

    /// The latest loaded kit, for the editor: file problems, lengths and waveforms.
    pub fn latest(&self) -> Arc<LoadedKit> {
        self.loader.latest()
    }
}

/// Note-ons and note-offs from the editor's keys, as bit sets the audio thread swaps out each
/// block.
#[derive(Default)]
pub struct Audition {
    press: [AtomicU64; 2],
    release: [AtomicU64; 2],
    velocity: AtomicU8,
}

impl Audition {
    pub fn press(&self, key: u8, velocity: u8) {
        self.velocity
            .store(velocity.clamp(1, 127), Ordering::Relaxed);
        Self::set(&self.press, key);
    }

    pub fn release(&self, key: u8) {
        Self::set(&self.release, key);
    }

    fn set(bits: &[AtomicU64; 2], key: u8) {
        let key = key.min(127) as usize;
        bits[key / 64].fetch_or(1 << (key % 64), Ordering::AcqRel);
    }

    /// For the audio thread: every key pressed since the last call with its velocity (0..1),
    /// then every key released, with `None` for the velocity.
    pub fn take(&self, mut key: impl FnMut(u8, Option<f32>)) {
        let velocity = self.velocity.load(Ordering::Relaxed) as f32 / 127.0;
        for (bits, velocity) in [(&self.press, Some(velocity)), (&self.release, None)] {
            for (half, bits) in bits.iter().enumerate() {
                let mut keys = bits.swap(0, Ordering::AcqRel);
                while keys != 0 {
                    let bit = keys.trailing_zeros();
                    keys &= keys - 1;
                    key((half * 64) as u8 + bit as u8, velocity);
                }
            }
        }
    }
}

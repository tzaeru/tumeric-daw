//! The editor's speaker check: plays the output through a small speaker's bass roll-off while it
//! is on, and only while the editor is open.
//!
//! It is not a parameter, so nothing saves it. The editor counts every frame it draws (nih-plug's
//! egui editor redraws continuously while open); once the audio thread has seen no new frame for
//! `EDITOR_GONE_SECONDS`, the editor has closed and the check switches itself off, so it cannot
//! be left thinning the bass after the window is gone.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// How long without an editor frame before the check switches off.
const EDITOR_GONE_SECONDS: f32 = 0.5;

/// Shared between the editor and the audio thread.
#[derive(Debug, Default)]
pub struct SpeakerCheck {
    on: AtomicBool,
    editor_frames: AtomicU32,
}

impl SpeakerCheck {
    pub fn is_on(&self) -> bool {
        self.on.load(Ordering::Relaxed)
    }

    pub fn set(&self, on: bool) {
        self.on.store(on, Ordering::Relaxed);
    }

    /// The editor drew a frame.
    pub fn editor_frame(&self) {
        self.editor_frames.fetch_add(1, Ordering::Relaxed);
    }
}

/// The audio thread's view: switches the check off once the editor stops drawing.
#[derive(Debug, Default)]
pub(crate) struct Watchdog {
    last_frame: u32,
    samples_without_frame: u32,
}

impl Watchdog {
    /// Whether the check is on for the next `samples` samples.
    pub fn check(&mut self, check: &SpeakerCheck, samples: usize, sample_rate: f32) -> bool {
        let frame = check.editor_frames.load(Ordering::Relaxed);
        if frame != self.last_frame {
            self.last_frame = frame;
            self.samples_without_frame = 0;
        } else {
            self.samples_without_frame = self.samples_without_frame.saturating_add(samples as u32);
        }
        if check.is_on() && self.samples_without_frame as f32 > EDITOR_GONE_SECONDS * sample_rate {
            check.set(false);
        }
        check.is_on()
    }
}

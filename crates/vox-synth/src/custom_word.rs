//! The custom word: the text `Word::Custom` says, persisted with the plugin's state as
//! `custom-word`, and what it parses to, for the audio thread.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError, TryLockError};

use nih_plug::params::persist::PersistentField;
use vox_core::Utterance;

/// The editor and a restored state write the text; `process` reads the parsed utterance with
/// [`changed_since`](Self::changed_since), which never waits.
pub struct CustomWord {
    current: Mutex<Current>,
    /// Counts changes, so that `process` takes the lock only after one. Written under the lock.
    generation: AtomicU64,
}

struct Current {
    text: String,
    utterance: Utterance,
}

impl Default for CustomWord {
    /// Nothing typed yet: says nothing.
    fn default() -> Self {
        Self {
            current: Mutex::new(Current {
                text: String::new(),
                utterance: Utterance::default(),
            }),
            generation: AtomicU64::new(1),
        }
    }
}

impl CustomWord {
    pub fn text(&self) -> String {
        self.lock().text.clone()
    }

    /// Takes a new text. Not for the audio thread.
    pub fn set_text(&self, text: &str) {
        let utterance = Utterance::parse(text);
        let mut current = self.lock();
        if current.text == text {
            return;
        }
        text.clone_into(&mut current.text);
        current.utterance = utterance;
        self.generation.fetch_add(1, Ordering::Release);
    }

    /// The utterance and its generation. Waits for the lock: not for the audio thread.
    pub fn current(&self) -> (u64, Utterance) {
        let current = self.lock();
        (self.generation.load(Ordering::Acquire), current.utterance)
    }

    /// The utterance and its generation if it changed after generation `seen`, unless the
    /// editor holds the lock this very moment (then ask again next block). Never waits or
    /// allocates.
    pub fn changed_since(&self, seen: u64) -> Option<(u64, Utterance)> {
        if self.generation.load(Ordering::Acquire) == seen {
            return None;
        }
        let current = match self.current.try_lock() {
            Ok(current) => current,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => return None,
        };
        Some((self.generation.load(Ordering::Acquire), current.utterance))
    }

    fn lock(&self) -> MutexGuard<'_, Current> {
        self.current.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A restored state sets the text, which parses it and tells `process`.
impl PersistentField<'_, String> for CustomWord {
    fn set(&self, text: String) {
        self.set_text(&text);
    }

    fn map<F, R>(&self, f: F) -> R
    where
        F: Fn(&String) -> R,
    {
        f(&self.lock().text)
    }
}

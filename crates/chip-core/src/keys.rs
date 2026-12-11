//! Voice allocation in poly mode, and the keys held in mono and arpeggio modes.

use crate::controls::Controls;
use crate::voice::Voice;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Allocation {
    Fresh(usize),
    Retrigger(usize),
}

/// Which voice plays a new note:
/// 1. a voice already playing the key is retriggered, so repeated notes never stack;
/// 2. otherwise a free voice starts fresh;
/// 3. otherwise the quietest released voice is stolen,
/// 4. or failing that the oldest held one.
///
/// Stolen voices are retriggered rather than restarted, so stealing does not click.
pub(crate) fn allocate(voices: &[Voice], key: u8, controls: &Controls) -> Allocation {
    if let Some(index) = voices.iter().position(|v| v.is_active() && v.key() == key) {
        return Allocation::Retrigger(index);
    }
    if let Some(index) = voices.iter().position(|v| !v.is_active()) {
        return Allocation::Fresh(index);
    }
    let quietest_released = voices
        .iter()
        .enumerate()
        .filter(|(_, v)| !v.is_held())
        .min_by(|(_, a), (_, b)| a.loudness(controls).total_cmp(&b.loudness(controls)))
        .map(|(index, _)| index);
    let oldest = || {
        voices
            .iter()
            .enumerate()
            .min_by_key(|(_, v)| v.age())
            .map_or(0, |(index, _)| index)
    };
    Allocation::Retrigger(quietest_released.unwrap_or_else(oldest))
}

/// Keys held down, in the order they were pressed.
#[derive(Clone, Copy, Debug)]
pub(crate) struct KeyStack {
    keys: [u8; 128],
    len: usize,
}

impl Default for KeyStack {
    fn default() -> Self {
        Self {
            keys: [0; 128],
            len: 0,
        }
    }
}

impl KeyStack {
    pub fn press(&mut self, key: u8) {
        self.lift(key);
        if self.len < self.keys.len() {
            self.keys[self.len] = key;
            self.len += 1;
        }
    }

    pub fn lift(&mut self, key: u8) {
        if let Some(index) = self.keys[..self.len].iter().position(|&k| k == key) {
            self.keys.copy_within(index + 1..self.len, index);
            self.len -= 1;
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn newest(&self) -> Option<u8> {
        self.len.checked_sub(1).map(|index| self.keys[index])
    }

    pub fn lowest(&self) -> Option<u8> {
        self.keys[..self.len].iter().copied().min()
    }

    /// The lowest held key above `key`, or failing that the lowest held key: the next step of
    /// an arpeggio going up.
    pub fn above(&self, key: u8) -> Option<u8> {
        let held = &self.keys[..self.len];
        held.iter()
            .copied()
            .filter(|&held| held > key)
            .min()
            .or_else(|| self.lowest())
    }
}

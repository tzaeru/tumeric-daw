//! Which voice plays a new note in Poly.
//!
//! 1. A voice already playing the key is retriggered, so repeated notes never stack.
//! 2. Otherwise a free voice starts fresh.
//! 3. Otherwise the quietest released voice is stolen,
//! 4. or failing that the oldest held one.
//!
//! Stolen voices are retriggered rather than restarted (see `Voice::retrigger`), so stealing
//! does not click.

use crate::controls::Controls;
use crate::voice::Voice;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Allocation {
    Fresh(usize),
    Retrigger(usize),
}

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

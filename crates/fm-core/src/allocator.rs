//! Which voice plays a new note.
//!
//! 1. A voice already playing the key is retriggered, so repeated notes never stack.
//! 2. Otherwise a free voice starts fresh.
//! 3. Otherwise the quietest released voice is stolen,
//! 4. or failing that the oldest held one.
//!
//! Stolen voices are retriggered rather than restarted (see `PlayingVoice::retrigger`), so stealing
//! does not click.

use crate::voices::PlayingVoice;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Allocation {
    Fresh(usize),
    Retrigger(usize),
}

pub(crate) fn allocate<V: PlayingVoice>(voices: &[V], key: u8) -> Allocation {
    if let Some(index) = voices
        .iter()
        .position(|v| v.note().is_active() && v.note().key() == key)
    {
        return Allocation::Retrigger(index);
    }
    if let Some(index) = voices.iter().position(|v| !v.note().is_active()) {
        return Allocation::Fresh(index);
    }
    let quietest_released = voices
        .iter()
        .enumerate()
        .filter(|(_, v)| !v.note().is_held())
        .min_by(|(_, a), (_, b)| a.loudness().total_cmp(&b.loudness()))
        .map(|(index, _)| index);
    let oldest = || {
        voices
            .iter()
            .enumerate()
            .min_by_key(|(_, v)| v.note().age())
            .map_or(0, |(index, _)| index)
    };
    Allocation::Retrigger(quietest_released.unwrap_or_else(oldest))
}

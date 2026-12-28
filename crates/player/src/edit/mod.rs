//! Song editing operations: plain functions on [`song::Song`] and its parts, so every
//! change the views make is unit-tested without a GUI or an engine.

pub mod arrangement;
pub mod automation;
pub mod chains;
pub mod insert;
pub mod notes;
pub mod patterns;
pub mod tempo;
pub mod tracks;
pub mod wiring;

pub use tracks::PluginRef;

/// Sets `field` to `value` and returns whether that changed it.
fn assign<T: PartialEq>(field: &mut T, value: T) -> bool {
    let changed = *field != value;
    *field = value;
    changed
}

/// Keeps the items `keep` accepts and returns whether any went.
fn keep_only<T>(items: &mut Vec<T>, keep: impl FnMut(&T) -> bool) -> bool {
    let before = items.len();
    items.retain(keep);
    items.len() != before
}

/// Removes item `index` and returns whether there was one.
fn remove_at<T>(items: &mut Vec<T>, index: usize) -> bool {
    let exists = index < items.len();
    if exists {
        items.remove(index);
    }
    exists
}

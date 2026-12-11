//! Lock-free hand-over of loaded kits to the audio thread, and of finished kits back.
//!
//! The loader [`send`](KitMailbox::send)s a kit; the audio thread [`take`](KitMailbox::take)s
//! it at the start of a block and [`retire`](KitMailbox::retire)s the kit it replaced. Retired
//! kits are dropped by the next `send` or [`collect`](KitMailbox::collect) on another thread,
//! so the audio thread never frees memory. Only one kit waits at a time: a newer send replaces
//! one the audio thread has not taken yet, and a kit older than one already sent is refused.

use std::ptr;
use std::sync::Arc;
use std::sync::atomic::{AtomicPtr, AtomicU64, Ordering};

use crate::loader::LoadedKit;

const RETIRED_SLOTS: usize = 8;

pub struct KitMailbox {
    incoming: AtomicPtr<LoadedKit>,
    retired: [AtomicPtr<LoadedKit>; RETIRED_SLOTS],
    /// The newest generation sent.
    newest: AtomicU64,
}

impl Default for KitMailbox {
    fn default() -> Self {
        Self {
            incoming: AtomicPtr::new(ptr::null_mut()),
            retired: std::array::from_fn(|_| AtomicPtr::new(ptr::null_mut())),
            newest: AtomicU64::new(0),
        }
    }
}

fn into_ptr(kit: Arc<LoadedKit>) -> *mut LoadedKit {
    Arc::into_raw(kit).cast_mut()
}

/// Takes back ownership of a pointer made by `into_ptr`.
///
/// # Safety
/// `pointer` must come from `into_ptr` and be owned by nobody else: every slot swaps it out
/// exactly once.
unsafe fn from_ptr(pointer: *mut LoadedKit) -> Option<Arc<LoadedKit>> {
    // SAFETY: see above.
    (!pointer.is_null()).then(|| unsafe { Arc::from_raw(pointer) })
}

impl KitMailbox {
    pub fn new() -> Self {
        Self::default()
    }

    /// Not for the audio thread: drops the kit it replaces and any retired kits. A kit older
    /// than one sent before is dropped instead; returns whether `kit` was taken. Senders take
    /// turns (the loader's lock), so the check and the hand-over cannot interleave.
    pub fn send(&self, kit: Arc<LoadedKit>) -> bool {
        let newest = self.newest.fetch_max(kit.generation, Ordering::AcqRel);
        let taken = kit.generation >= newest;
        if taken {
            let replaced = self.incoming.swap(into_ptr(kit), Ordering::AcqRel);
            // SAFETY: the swap made this thread the pointer's only owner.
            drop(unsafe { from_ptr(replaced) });
        }
        self.collect();
        taken
    }

    /// Not for the audio thread: drops the kits the audio thread has finished with.
    pub fn collect(&self) {
        for slot in &self.retired {
            let pointer = slot.swap(ptr::null_mut(), Ordering::AcqRel);
            // SAFETY: as in `send`.
            drop(unsafe { from_ptr(pointer) });
        }
    }

    /// For the audio thread: the kit sent since the last call, if any. Never allocates.
    pub fn take(&self) -> Option<Arc<LoadedKit>> {
        let pointer = self.incoming.swap(ptr::null_mut(), Ordering::AcqRel);
        // SAFETY: as in `send`.
        unsafe { from_ptr(pointer) }
    }

    /// For the audio thread: hands a kit back for dropping elsewhere. Gives it back when every
    /// slot is full, which only happens when nobody has collected for a while.
    pub fn retire(&self, kit: Arc<LoadedKit>) -> Result<(), Arc<LoadedKit>> {
        let pointer = into_ptr(kit);
        for slot in &self.retired {
            if slot
                .compare_exchange(
                    ptr::null_mut(),
                    pointer,
                    Ordering::AcqRel,
                    Ordering::Relaxed,
                )
                .is_ok()
            {
                return Ok(());
            }
        }
        // SAFETY: no slot took the pointer, so this thread still owns it.
        Err(unsafe { from_ptr(pointer) }.expect("the pointer is not null"))
    }
}

impl Drop for KitMailbox {
    fn drop(&mut self) {
        drop(self.take());
        self.collect();
    }
}

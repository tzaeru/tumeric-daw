//! The real-time path never allocates: notes, patch changes and rendering, counted by a global
//! allocator that tallies allocations made on the measuring thread.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use crate::common::*;
use pluck_core::{Body, Excitation, Patch, SympatheticSet, Synth};

struct Counting;

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if COUNTING.with(Cell::get) {
            ALLOCATIONS.with(|count| count.set(count.get() + 1));
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn allocations_during(run: impl FnOnce()) -> usize {
    ALLOCATIONS.with(|count| count.set(0));
    COUNTING.with(|counting| counting.set(true));
    run();
    COUNTING.with(|counting| counting.set(false));
    ALLOCATIONS.with(Cell::get)
}

#[test]
fn notes_patches_and_rendering_do_not_allocate() {
    let mut synth = Synth::new(SR);
    let mut patch = Patch::default();
    patch.sympathetic.amount = 0.6;
    patch.body.amount = 0.5;
    synth.set_patch(&patch);
    let (mut left, mut right) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    let mut variant = patch;
    variant.excitation.mode = Excitation::Strike;
    variant.string.courses = 3;
    variant.string.stiffness = 1e-3;
    variant.tremolo.enabled = true;
    variant.tremolo.sync = true;
    variant.body.body = Body::Harp;
    variant.sympathetic.set = SympatheticSet::Pentatonic;
    variant.sympathetic.root = 2;
    variant.release.let_ring = true;
    variant.pitch.vibrato_cents = 20.0;

    let count = allocations_during(|| {
        for round in 0..40 {
            // Twenty keys on sixteen voices: stealing and restriking too.
            for key in 40..60 {
                synth.note_on(key + round % 5, 0.8);
            }
            synth.pitch_bend(0.3);
            synth.sustain_pedal(round % 2 == 0);
            synth.set_tempo(90.0 + round as f32);
            synth.render(&mut left, &mut right);
            for key in 40..60 {
                synth.note_off(key);
            }
            patch.string.decay = 0.5 + round as f32 * 0.1;
            patch.string.damping = round as f32 / 40.0;
            synth.set_patch(if round % 7 == 3 { &variant } else { &patch });
            synth.render(&mut left, &mut right);
        }
        synth.release_all();
        synth.reset();
        synth.render(&mut left, &mut right);
    });
    assert_eq!(count, 0, "allocations on the audio path");
}

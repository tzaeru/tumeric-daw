//! The real-time path never allocates: notes, patch changes and rendering, counted by a global
//! allocator that tallies allocations made on the measuring thread.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use crate::common::*;
use la_core::{Patch, PcmWave, Structure, Synth, VoiceMode};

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
    synth.set_patch(&patch);
    let (mut left, mut right) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    let mut variant = patch;
    variant.partials[2].enabled = true;
    variant.partials[3].enabled = true;
    variant.partials[3].wave.source = la_core::Source::Pcm;
    variant.partials[3].wave.pcm = PcmWave::Choir;
    variant.structures = [Structure::RingDry, Structure::Ring];
    variant.common.vintage = 0.7;
    variant.common.mode = VoiceMode::Legato;

    let count = allocations_during(|| {
        for round in 0..40 {
            for key in 40..60 {
                synth.note_on(key + round % 5, 0.8);
            }
            synth.pitch_bend(0.3);
            synth.sustain_pedal(round % 2 == 0);
            synth.render(&mut left, &mut right);
            for key in 40..60 {
                synth.note_off(key);
            }
            patch.partials[0].tvf.cutoff_hz = 200.0 + round as f32 * 50.0;
            patch.partials[0].tva.envelope.decay1 = 0.1 + round as f32 * 0.01;
            synth.set_patch(if round % 7 == 3 { &variant } else { &patch });
            synth.render(&mut left, &mut right);
        }
        synth.release_all();
        synth.reset();
        synth.render(&mut left, &mut right);
    });
    assert_eq!(count, 0, "allocations on the audio path");
}

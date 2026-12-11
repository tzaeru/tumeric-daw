//! The real-time path never allocates: notes, patch changes and rendering, counted by a global
//! allocator that tallies allocations made on the measuring thread.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use crate::common::*;
use sub_core::{DriveCurve, LfoRoute, LfoTarget, LfoWave, Patch, Synth, VoiceMode};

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
    let patch = Patch::default();
    synth.set_patch(&patch);
    let (mut left, mut right) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    let mut variant = patch;
    variant.source.sine = 1.0;
    variant.source.sub = 0.5;
    variant.source.noise = 0.2;
    variant.source.detune_cents = 12.0;
    variant.drive.amount = 0.4;
    variant.drive.curve = DriveCurve::Warm;
    variant.phantom.amount = 0.8;
    variant.voice.mode = VoiceMode::Legato;
    variant.voice.glide = 0.1;
    variant.lfos[0].wave = LfoWave::Drift;
    variant.lfos[0].sync = true;
    variant.lfos[0].routes[0] = LfoRoute {
        target: LfoTarget::Cutoff,
        depth: 0.3,
    };
    variant.lfos[1].key_sync = false;
    variant.lfos[1].routes[1] = LfoRoute {
        target: LfoTarget::Harmonics,
        depth: 0.5,
    };
    let count = allocations_during(|| {
        for round in 0..4 {
            synth.set_patch(if round % 2 == 0 { &variant } else { &patch });
            synth.set_tempo(100.0 + round as f32);
            synth.set_speaker_check(round % 2 == 0);
            synth.pitch_bend(0.3);
            for key in [28, 40, 47, 52] {
                synth.note_on(key + round, 0.8);
            }
            synth.render(&mut left, &mut right);
            synth.sustain_pedal(true);
            synth.note_off(28 + round);
            synth.sustain_pedal(false);
            synth.render(&mut left, &mut right);
            synth.release_all();
            synth.render(&mut left, &mut right);
        }
        synth.reset();
        synth.render(&mut left, &mut right);
    });
    assert_eq!(count, 0);
}

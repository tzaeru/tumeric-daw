//! The audio-thread calls never allocate or free: counted with a global allocator that tallies
//! calls made on the measuring thread.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use crate::common::*;
use sampler_core::{KitMailbox, LoopRegion, Mode, Sampler, Zone};

struct Counting;

thread_local! {
    static WATCHING: Cell<bool> = const { Cell::new(false) };
    static CALLS: Cell<usize> = const { Cell::new(0) };
}

fn count() {
    if WATCHING.with(Cell::get) {
        CALLS.with(|c| c.set(c.get() + 1));
    }
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        count();
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count();
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

#[test]
fn playing_swapping_kits_and_stretching_never_allocate() {
    let tone = sine(220.0, 1.0, 44_100);
    let other = sine(330.0, 1.0, 22_050);
    let zones = vec![
        all_keys("tone"),
        Zone {
            mode: Mode::Gate,
            loop_region: Some(LoopRegion {
                start: 0.2,
                end: 0.7,
            }),
            choke: 1,
            ..zone("other", 61)
        },
        Zone {
            sample_bpm: Some(90.0),
            choke: 1,
            ..zone("tone", 62)
        },
        Zone {
            loop_region: Some(LoopRegion {
                start: 0.1,
                end: 0.3537,
            }),
            ..zone("tone", 63)
        },
    ];
    let mut sampler = Sampler::new(HOST_RATE);
    let _ = sampler.replace_kit(kit(
        zones.clone(),
        &[("tone", tone.clone()), ("other", other)],
    ));
    let mailbox = KitMailbox::new();
    let next = kit(zones, &[("tone", tone)]);
    let generation = next.generation;
    mailbox.send(next);

    let mut left = vec![0.0; 256];
    let mut right = vec![0.0; 256];
    WATCHING.with(|w| w.set(true));
    drop(std::hint::black_box(vec![0u8; 16]));
    assert_eq!(
        CALLS.with(|c| c.replace(0)),
        2,
        "the counter sees allocations"
    );
    for block in 0..400 {
        sampler.set_tempo(Some(100.0 + block as f64 * 0.1));
        sampler.set_tune((block % 7) as f32 * 0.1);
        if block % 3 == 0 {
            sampler.note_on(30 + (block % 50) as u8, 0.7);
            sampler.note_on(61 + (block % 2) as u8, 1.0);
        }
        if block % 5 == 0 {
            sampler.note_off(61);
            sampler.note_off(30 + (block % 50) as u8);
        }
        if block == 150 {
            sampler.sync_kit(&mailbox);
        }
        if block == 200 {
            // More notes at once than there are voice slots.
            for key in 20..120 {
                sampler.note_on(key, 0.9);
            }
        }
        if block % 40 == 1 {
            sampler.note_on(63, 1.0);
        }
        if block % 40 == 20 {
            sampler.note_off(63);
        }
        sampler.sync_kit(&mailbox);
        sampler.render(&mut left, &mut right);
    }
    sampler.release_all();
    sampler.render(&mut left, &mut right);
    WATCHING.with(|w| w.set(false));

    assert_eq!(CALLS.with(Cell::get), 0, "allocations on the audio path");
    assert_eq!(sampler.kit().generation, generation, "the new kit arrived");
    assert!(analysis::all_finite(&left));
}

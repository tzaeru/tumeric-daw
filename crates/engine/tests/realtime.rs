//! The audio path must not touch the heap. A counting allocator watches `Engine::process`
//! while the handle throws every kind of command at it, probing, restarts, sidechains, a late
//! plugin and the master bus included, on a song whose notes note lanes move and scale.
//!
//! Plugins have their own allocator inside their shared library, so this checks the engine,
//! the host layer and clack; nih-plug's `assert_process_allocs` checks the plugins.

mod common;

use common::*;
use song::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};

struct CountingAllocator;

static HEAP_CALLS: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static WATCHING: Cell<bool> = const { Cell::new(false) };
}

fn note_call() {
    if WATCHING.with(Cell::get) {
        HEAP_CALLS.fetch_add(1, Ordering::Relaxed);
    }
}

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note_call();
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        note_call();
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note_call();
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

/// Heap calls made by `f` on this thread.
fn heap_calls(f: impl FnOnce()) -> usize {
    HEAP_CALLS.store(0, Ordering::Relaxed);
    WATCHING.with(|w| w.set(true));
    f();
    WATCHING.with(|w| w.set(false));
    HEAP_CALLS.load(Ordering::Relaxed)
}

fn busy_song() -> Song {
    let notes = (0..8).map(|i| note(i * 48, 40, 60 + i as u8)).collect();
    let mut synth = with_pattern(instrument_track(1, 1), 384, notes);
    synth.effects = vec![gain_slot(2), gain_slot(3)];
    let gain = param_id(host::fixture::GAIN_ID, "Gain");
    let lane = synth.patterns[0].lane_mut(ParamTarget {
        slot: SlotId(2),
        param_id: gain,
    });
    lane.insert(AutomationPoint {
        tick: 0,
        value: 0.25,
        curve: Curve::Linear,
    });
    lane.insert(AutomationPoint {
        tick: 192,
        value: 0.1,
        curve: Curve::Step,
    });
    lane.insert(AutomationPoint {
        tick: 300,
        value: 0.2,
        curve: Curve::Step,
    });
    // Notes moved both ways, so keys retrigger, and scaled.
    synth.patterns[0].note_lane_mut(NoteTarget::Timing).points = [(0, -30.0), (192, 40.0)]
        .map(|(tick, value)| AutomationPoint {
            tick,
            value,
            curve: Curve::Linear,
        })
        .to_vec();
    synth.patterns[0].note_lane_mut(NoteTarget::Velocity).points = vec![AutomationPoint {
        tick: 0,
        value: 1.5,
        curve: Curve::Step,
    }];

    let mut noise = signal_track(2, SignalKind::Noise, 0.2, SignalGate::Notes);
    // A late plugin: the other tracks wait for it, and so does the input of a sidechained
    // plugin while it listens here.
    let late = PluginSlot::new(SlotId(7), host::fixture::LATE_ID);
    noise.effects = vec![gain_slot(4), late];
    let sweep = signal_track(
        3,
        SignalKind::Sweep {
            start_hz: 50.0,
            end_hz: 5000.0,
            seconds: 0.5,
        },
        0.1,
        SignalGate::Playing,
    );

    // The synth listens to the sweep, listed after it, so the tracks render reordered.
    synth.effects.push(PluginSlot {
        sidechain: Some(Sidechain::new(TrackId(3))),
        ..PluginSlot::new(SlotId(6), host::fixture::KEY_ID)
    });

    let mut song = song_with(vec![synth, noise, sweep], 0);
    song.master.effects = vec![PluginSlot {
        sidechain: Some(Sidechain::post_fader(TrackId(2))),
        ..gain_slot(5)
    }];
    song.master.volume_db = -3.0;
    song.arrangement[0].repeats = 8;
    song.loop_region = Some(LoopRegion {
        start: 96,
        end: 480,
    });
    // Tempo steps inside the loop: blocks split at each.
    song.tempo_changes = [(200, 90.0), (336, 150.0)]
        .map(|(tick, bpm)| TempoChange { tick, bpm })
        .to_vec();
    song
}

#[test]
fn engine_process_never_touches_the_heap() {
    let mut song = busy_song();
    let (mut handle, mut engine) = engine::create(config());
    assert!(handle.sync(&song).unwrap().errors.is_empty());
    let (mut left, mut right) = (vec![0.0; 1024], vec![0.0; 1024]);
    let mut interleaved = vec![0.0; 2 * 700];
    // Warm up: first process calls start the plugins.
    engine.process(&mut left, &mut right);
    handle.poll();

    let level = param_id(host::fixture::SINE_ID, "Level");
    let mut probe = Vec::with_capacity(engine::PROBE_FRAMES);
    let mut restarts = 0;
    let mut total = 0;
    for step in 0..400 {
        // Main-thread work, not counted.
        match step % 20 {
            0 => handle.play().unwrap(),
            1 => handle.set_probe(Some(TrackId(1 + step % 3))).unwrap(),
            2 => {
                // A tempo map edit while playing: the old map is retired, not freed.
                song.tempo_changes[0].bpm = 80.0 + (step % 40) as f64;
                handle.sync(&song).unwrap();
            }
            3 => handle.note_on(TrackId(2), 64, 1.0).unwrap(),
            4 => handle.restart_plugin(SlotId(1 + step % 5)).unwrap(),
            5 => handle
                .set_param(SlotId(1), level, 0.3 + (step % 7) as f64 * 0.05)
                .unwrap(),
            6 => {
                // An effect moves to the master bus and back, its plugin along.
                let noise = &mut song.tracks[1].effects;
                match noise.iter().position(|s| s.id == SlotId(4)) {
                    Some(index) => song.master.effects.push(noise.remove(index)),
                    None => {
                        let master = &mut song.master.effects;
                        let index = master.iter().position(|s| s.id == SlotId(4)).unwrap();
                        noise.insert(0, master.remove(index));
                    }
                }
                handle.sync(&song).unwrap();
            }
            7 => handle.note_off(TrackId(2), 64).unwrap(),
            8 => handle.set_probe(None).unwrap(),
            9 => handle.seek(200).unwrap(),
            10 => {
                // The synth's sidechain moves between tracks, taps and off: the render order
                // follows.
                let key = &mut song.tracks[0].effects[2].sidechain;
                *key = match key.map(|s| (s.track.0, s.tap)) {
                    Some((3, SidechainTap::PreFader)) => Some(Sidechain::post_fader(TrackId(3))),
                    Some((3, _)) => Some(Sidechain::new(TrackId(2))),
                    Some(_) => None,
                    None => Some(Sidechain::new(TrackId(3))),
                };
                handle.sync(&song).unwrap();
            }
            11 => {
                song.tracks[0].effects.swap(0, 1);
                song.tracks[1].pan = -song.tracks[1].pan + 0.5;
                song.tracks[2].effects.push(gain_slot(10 + step));
                song.master.effects.insert(0, gain_slot(1000 + step));
                song.master.volume_db = -song.master.volume_db;
                handle.sync(&song).unwrap();
            }
            13 => {
                song.tracks[2].effects.clear();
                song.tracks[0].effects[1].bypass = !song.tracks[0].effects[1].bypass;
                song.master.effects.remove(0);
                song.master.effects[0].bypass = !song.master.effects[0].bypass;
                handle.sync(&song).unwrap();
            }
            12 => {
                // Cables come and go: a bus, a send, notes for another track, a solo.
                let (turn, tracks) = (step / 20, &mut song.tracks);
                let through = turn % 2 == 0;
                tracks[1].output = through.then_some(TrackId(3));
                tracks[1].sends = match through {
                    true => Vec::new(),
                    false => vec![AuxSend::new(TrackId(3))],
                };
                tracks[0].plays = match turn % 3 {
                    0 => vec![TrackId(2)],
                    _ => Vec::new(),
                };
                tracks[2].solo = turn % 3 == 1;
                song.validate().unwrap();
                handle.sync(&song).unwrap();
            }
            15 => handle.set_loop_enabled(step % 40 == 15).unwrap(),
            17 => handle.stop().unwrap(),
            19 => handle.all_notes_off().unwrap(),
            _ => {}
        }
        let block = 64 + (step as usize * 37) % 960;
        total += heap_calls(|| {
            engine.process(&mut left[..block], &mut right[..block]);
            engine.process_interleaved(&mut interleaved, 2);
        });
        restarts += handle
            .poll()
            .iter()
            .filter(|e| matches!(e, engine::EngineEvent::PluginRestarted { .. }))
            .count();
        probe.clear();
        handle.read_probe(&mut probe);
    }
    assert_eq!(total, 0, "Engine::process allocated or freed {total} times");
    assert!(
        handle.master_meter().max_peak() > 0.0,
        "the engine did make sound"
    );
    assert!(restarts >= 10, "plugins restarted ({restarts})");
}

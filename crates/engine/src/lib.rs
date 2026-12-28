//! Real-time playback: tracks of CLAP plugins or test signals, a sample-accurate sequencer,
//! live notes, metering and offline rendering. Independent of any audio driver.
//!
//! [`create`] returns a pair connected by lock-free queues:
//! - [`EngineHandle`] stays on the main (GUI) thread. It owns the plugin instances, turns
//!   [`Song`](song::Song) edits into commands ([`EngineHandle::sync`]), sends live notes and
//!   transport changes, and reads meters, the playhead, the scope ring and the live notes
//!   played while the transport ran ([`PlayedNote`]).
//! - [`Engine`] goes to the audio thread (a cpal callback, or an offline loop) and renders
//!   with [`Engine::process`]. It never allocates, locks or does I/O: new tracks and plugins
//!   arrive fully prepared, and removed ones travel back to the handle to be freed.
//!
//! ```no_run
//! # fn main() -> anyhow::Result<()> {
//! let song = song::Song::load("song.ron")?;
//! let (mut handle, mut engine) = engine::create(engine::EngineConfig::new(48_000.0));
//! handle.sync(&song)?;
//! handle.play()?;
//! // In the audio callback:
//! let mut buffer = vec![0.0; 2 * 512];
//! engine.process_interleaved(&mut buffer, 2);
//! // In the GUI loop:
//! for event in handle.poll() { println!("{event:?}"); }
//! # Ok(()) }
//! ```
//!
//! [`offline`] renders whole songs, seamless loops of them, or scripted sessions to buffers on
//! one thread; [`wav`] writes them, with loop points. Relative paths in a song refer to its
//! file's folder: [`song_files`] loads songs and resolves them.

mod command;
mod delay;
mod engine;
mod handle;
mod latency;
mod meter;
pub mod offline;
mod rest;
mod routing;
pub mod signal;
pub mod song_files;
mod track;
pub mod wav;

pub use delay::MAX_COMPENSATION_SECONDS;
pub use engine::{Engine, PlayedNote};
pub use handle::{EngineEvent, EngineHandle, Playhead, SlotError, StateErrors, SyncReport};
pub use meter::{MeterReading, PROBE_FRAMES, ProbeFrame, SCOPE_FRAMES};
pub use track::{MAX_EFFECTS, TRACK_EVENTS};

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64};

/// Tracks the engine can hold; the audio thread's track list is allocated with this capacity.
pub const MAX_TRACKS: usize = 128;
const COMMAND_QUEUE: usize = 4096;
const RETIRE_QUEUE: usize = 1024;
/// Live notes reported back between two polls of the handle.
const PLAYED_QUEUE: usize = 1024;

#[derive(Clone, Debug)]
pub struct EngineConfig {
    pub sample_rate: f64,
    /// Largest block rendered at once; plugins are activated with this maximum. Longer
    /// driver buffers are split.
    pub max_block: usize,
    /// Linear automation ramps step every this many samples.
    pub ramp_interval: u32,
    /// Directories searched for plugin bundles before the standard CLAP paths, e.g. the
    /// workspace `target/bundled`.
    pub plugin_dirs: Vec<PathBuf>,
}

impl EngineConfig {
    /// 512-sample blocks and 64-sample automation steps at `sample_rate`.
    pub fn new(sample_rate: f64) -> Self {
        Self {
            sample_rate,
            max_block: 512,
            ramp_interval: 64,
            plugin_dirs: Vec::new(),
        }
    }
}

/// Atomics the audio thread publishes for the handle.
#[derive(Default)]
pub(crate) struct Status {
    pub position: AtomicU64,
    pub playing: AtomicBool,
    pub process_errors: AtomicU32,
    /// Blocks that plugins were left out of, resting (see [`rest`]).
    pub rested_blocks: AtomicU64,
    pub dropped_events: AtomicU32,
    /// Blocks silenced for NaN or infinite samples, and the slot id behind the last one
    /// (`u32::MAX` for a test signal).
    pub invalid_output: AtomicU32,
    pub invalid_slot: AtomicU32,
    /// The longest tail a plugin still reported after the last block, in frames.
    pub tail_frames: AtomicU64,
    /// The bits of the `f64` ticks played since the transport last started.
    pub elapsed_ticks: AtomicU64,
}

/// Creates a connected handle and engine. Keep the handle on the thread that will own the
/// plugins (the GUI thread); move the engine to the audio thread.
pub fn create(config: EngineConfig) -> (EngineHandle, Engine) {
    let config = EngineConfig {
        max_block: config.max_block.max(1),
        ..config
    };
    let (command_tx, command_rx) = rtrb::RingBuffer::new(COMMAND_QUEUE);
    let (retired_tx, retired_rx) = rtrb::RingBuffer::new(RETIRE_QUEUE);
    let (scope_tx, scope_rx) = rtrb::RingBuffer::new(SCOPE_FRAMES);
    let (probe_tx, probe_rx) = rtrb::RingBuffer::new(PROBE_FRAMES);
    let (played_tx, played_rx) = rtrb::RingBuffer::new(PLAYED_QUEUE);
    let status = Arc::new(Status::default());
    let master_meter = Arc::new(meter::Meter::default());
    let engine = Engine::new(engine::EngineParts {
        sample_rate: config.sample_rate,
        max_block: config.max_block,
        ramp_interval: config.ramp_interval,
        commands: command_rx,
        retired: retired_tx,
        status: status.clone(),
        master_meter: master_meter.clone(),
        scope: scope_tx,
        probe: probe_tx,
        played: played_tx,
    });
    let handle = EngineHandle::new(handle::HandleParts {
        config,
        commands: command_tx,
        retired: retired_rx,
        status,
        master_meter,
        scope: scope_rx,
        probe: probe_rx,
        played: played_rx,
    });
    (handle, engine)
}

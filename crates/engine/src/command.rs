//! Messages between `EngineHandle` (main thread) and `Engine` (audio thread).

use crate::delay::Hold;
use crate::routing::Routing;
use crate::track::{Mix, SlotRuntime, SourceRuntime, TrackRuntime};
use host::AudioProcessor;
use song::{Sidechain, SlotId, Song, Timing, TrackId};

/// An effect chain: a track's, or the master bus's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Chain {
    Track(TrackId),
    Master,
}

/// The song the audio thread sequences, with its tempo map built on the main thread.
pub(crate) struct SongMirror {
    pub song: Song,
    pub timing: Timing,
}

/// Main thread to audio thread. Anything heap-allocated arrives boxed and fully prepared, so
/// the audio thread only moves pointers.
pub(crate) enum Command {
    /// A new song to sequence. `tempo_only`: its events are the old song's at another tempo
    /// (or tempo map), so sounding notes carry on.
    SetSong {
        song: Box<SongMirror>,
        tempo_only: bool,
    },
    AddTrack(Box<TrackRuntime>),
    RemoveTrack(TrackId),
    SetSource {
        track: TrackId,
        source: Box<SourceRuntime>,
    },
    InsertEffect {
        chain: Chain,
        index: usize,
        slot: Box<SlotRuntime>,
    },
    RemoveEffect {
        chain: Chain,
        slot: SlotId,
    },
    MoveEffect {
        chain: Chain,
        slot: SlotId,
        index: usize,
    },
    /// Moves an effect, processor and all, to the end of another chain.
    TransferEffect {
        from: Chain,
        to: Chain,
        slot: SlotId,
    },
    SetMix {
        track: TrackId,
        mix: Mix,
    },
    /// The master fader's linear gain.
    SetMasterGain(f32),
    SetBypass {
        slot: SlotId,
        bypass: bool,
    },
    /// What a slot's sidechain input listens to.
    SetSidechain {
        slot: SlotId,
        sidechain: Option<Sidechain>,
    },
    /// The delay of a track's own sound in front of its effects, or none (see
    /// [`crate::latency`]). What the track had comes back in `Retired::Hold`.
    SetSourceDelay {
        track: TrackId,
        hold: Option<Box<Hold>>,
    },
    /// How late the sidechain of the slot whose instance is `key` hears its track, in frames.
    SetKeyDelay {
        key: u64,
        frames: usize,
    },
    /// The delay in front of the slot whose instance is `key`, or none. What the slot had
    /// comes back in `Retired::Hold`.
    SetInputDelay {
        key: u64,
        hold: Option<Box<Hold>>,
    },
    /// The cables between the tracks, and the order to render them in. What was there comes
    /// back in `Retired::Routing` to be freed.
    SetRouting(Box<Routing>),
    Play,
    Stop,
    Seek(u64),
    SetLoopEnabled(bool),
    /// Swaps the processor of the slot whose instance is `key` with `processor`, for
    /// restarting a plugin. The previous contents travel back in `Retired::Processor`.
    ReplaceProcessor {
        slot: SlotId,
        key: u64,
        processor: Box<Option<AudioProcessor>>,
    },
    /// Copies one track's pre- and post-chain audio to the probe ring, or none.
    SetProbe(Option<TrackId>),
    Note {
        track: TrackId,
        key: u8,
        velocity: f32,
        on: bool,
        /// Report it back as a [`PlayedNote`](crate::PlayedNote) when the transport plays.
        report: bool,
    },
    AllNotesOff,
}

/// Audio thread to main thread: objects removed from playback, to be deactivated and freed
/// where allocation is allowed. Their processors have already stopped processing.
pub(crate) enum Retired {
    Song(Box<SongMirror>),
    Track(Box<TrackRuntime>),
    Source(Box<SourceRuntime>),
    Slot(Box<SlotRuntime>),
    Routing(Box<Routing>),
    Hold(Box<Hold>),
    /// What `Command::ReplaceProcessor` took out of a slot (stopped), or the whole box if the
    /// slot no longer exists.
    Processor {
        key: u64,
        processor: Box<Option<AudioProcessor>>,
    },
}

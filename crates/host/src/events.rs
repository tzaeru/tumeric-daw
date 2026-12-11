//! Event types crossing the host API: what the engine sends a plugin per block, and what a
//! plugin reports back to the main thread.

use clack_extensions::log::LogSeverity;

/// A timed event for one `AudioProcessor::process` call. `time` is the sample offset within
/// the block. Events must be sorted by time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PluginEvent {
    NoteOn {
        time: u32,
        key: u8,
        velocity: f32,
    },
    NoteOff {
        time: u32,
        key: u8,
        velocity: f32,
    },
    /// Sets a parameter to a CLAP plain value.
    Param {
        time: u32,
        param_id: u32,
        value: f64,
    },
}

impl PluginEvent {
    pub fn time(&self) -> u32 {
        match *self {
            PluginEvent::NoteOn { time, .. }
            | PluginEvent::NoteOff { time, .. }
            | PluginEvent::Param { time, .. } => time,
        }
    }
}

/// Musical position handed to plugins with each block, for tempo-synced effects.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Transport {
    pub playing: bool,
    /// The tempo of the whole block: blocks are split where the tempo changes.
    pub bpm: f64,
    /// Position at the start of the block.
    pub beats: f64,
    pub seconds: f64,
    pub beats_per_bar: u16,
    pub looping: Option<TransportLoop>,
}

/// The active loop as `(start, end)` on both timelines. Across tempo changes the seconds
/// do not follow from the beats and the current tempo, so both are given.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TransportLoop {
    pub beats: (f64, f64),
    pub seconds: (f64, f64),
}

/// What a plugin said with its last block about sounding on once its input falls silent
/// (its process status and the CLAP tail extension), for deciding when a render may end.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tail {
    /// Nothing beyond what its output shows: it is done once that is silent.
    #[default]
    None,
    /// It may sound for up to this many samples after its input falls silent, as an echo
    /// or reverb does.
    Samples(u32),
    /// It sounds on for as long as it keeps saying so, as held or releasing voices do.
    Open,
}

/// Something a plugin did that the main thread may want to react to, from
/// `PluginInstance::poll`.
#[derive(Clone, Debug, PartialEq)]
pub enum HostEvent {
    /// The plugin changed a parameter itself, typically because its editor was used.
    ParamChanged {
        param_id: u32,
        value: f64,
        /// The value the host knew before (for undo).
        previous: f64,
    },
    /// The user grabbed a control in the plugin's editor; useful for recording automation.
    GestureBegin {
        param_id: u32,
    },
    GestureEnd {
        param_id: u32,
    },
    /// The parameter list or ranges changed; `PluginInstance::params` has been refreshed.
    ParamsRescanned,
    LatencyChanged {
        samples: u32,
    },
    /// The plugin's state changed in a way its parameters do not show.
    StateDirty,
    /// The plugin asked to be deactivated and reactivated, e.g. after a port change.
    RestartRequested,
    GuiClosed,
    Log {
        severity: LogSeverity,
        message: String,
    },
}

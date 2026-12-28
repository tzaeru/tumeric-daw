//! The clack host callbacks. Plugins may call these from any thread, so everything a plugin can
//! reach from the audio thread is an atomic flag the main thread polls later.

use crate::log::{LogLine, LogQueue};
use crate::timer::Timers;
use clack_extensions::audio_ports::{AudioPortRescanFlags, HostAudioPorts, HostAudioPortsImpl};
use clack_extensions::gui::{GuiSize, HostGui, HostGuiImpl};
use clack_extensions::latency::{HostLatency, HostLatencyImpl};
use clack_extensions::log::{HostLog, HostLogImpl, LogSeverity};
use clack_extensions::note_ports::{
    HostNotePorts, HostNotePortsImpl, NoteDialects, NotePortRescanFlags,
};
use clack_extensions::params::{
    HostParams, HostParamsImplMainThread, HostParamsImplShared, ParamClearFlags, ParamRescanFlags,
};
use clack_extensions::state::{HostState, HostStateImpl};
use clack_extensions::timer::{HostTimer, HostTimerImpl, TimerId};
use clack_host::prelude::*;
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

pub struct Handlers;

impl HostHandlers for Handlers {
    type Shared<'a> = Shared;
    type MainThread<'a> = MainThread;
    type AudioProcessor<'a> = ();

    fn declare_extensions(builder: &mut HostExtensions<Self>, _shared: &Shared) {
        builder
            .register::<HostLog>()
            .register::<HostGui>()
            .register::<HostTimer>()
            .register::<HostParams>()
            .register::<HostLatency>()
            .register::<HostState>()
            .register::<HostAudioPorts>()
            .register::<HostNotePorts>();
    }
}

pub fn host_info() -> HostInfo {
    HostInfo::new(
        "Tumeric Music Maker",
        "Tumeric",
        "https://github.com/tzaeru/tumeric-daw",
        env!("CARGO_PKG_VERSION"),
    )
    .expect("host info strings contain no NUL bytes")
}

/// Thread-safe callback state. Unless it says otherwise, a field is set by the plugin and
/// consumed by `PluginInstance::poll` on the main thread.
#[derive(Default)]
pub struct Shared {
    pub callback_requested: AtomicBool,
    pub restart_requested: AtomicBool,
    pub flush_requested: AtomicBool,
    /// For the audio thread, which may be leaving out a plugin with nothing to do.
    pub process_requested: AtomicBool,
    /// Set by the host while the plugin's editor is open.
    pub gui_open: AtomicBool,
    pub gui_closed: AtomicBool,
    /// A requested editor size packed by `GuiSize::pack_to_u64`, or 0.
    pub gui_resize: AtomicU64,
    /// The largest editor that fits the screen, packed the same way, or 0 when unknown.
    pub gui_limit: AtomicU64,
    pub log: LogQueue,
}

impl Shared {
    /// Forgets a previous editor's close and resize requests and the screen it was on, before a
    /// new editor opens.
    pub fn reset_gui(&self) {
        self.gui_closed.store(false, Ordering::Release);
        self.gui_resize.store(0, Ordering::Release);
        self.gui_limit.store(0, Ordering::Release);
    }
}

impl SharedHandler<'_> for Shared {
    fn request_restart(&self) {
        self.restart_requested.store(true, Ordering::Release);
    }

    fn request_process(&self) {
        self.process_requested.store(true, Ordering::Release);
    }

    fn request_callback(&self) {
        self.callback_requested.store(true, Ordering::Release);
    }
}

impl HostLogImpl for Shared {
    fn log(&self, severity: LogSeverity, message: &str) {
        self.log.push(LogLine::new(severity, message));
    }
}

impl HostParamsImplShared for Shared {
    fn request_flush(&self) {
        self.flush_requested.store(true, Ordering::Release);
    }
}

impl HostGuiImpl for Shared {
    fn resize_hints_changed(&self) {}

    /// Refuses sizes larger than the screen: the editor then stays as it is.
    fn request_resize(&self, new_size: GuiSize) -> Result<(), HostError> {
        let limit = self.gui_limit.load(Ordering::Acquire);
        if limit != 0 {
            let limit = GuiSize::unpack_from_u64(limit);
            if new_size.width > limit.width || new_size.height > limit.height {
                return Err(HostError::Message("the editor would not fit the screen"));
            }
        }
        self.gui_resize
            .store(new_size.pack_to_u64().max(1), Ordering::Release);
        Ok(())
    }

    fn request_show(&self) -> Result<(), HostError> {
        Ok(())
    }

    fn request_hide(&self) -> Result<(), HostError> {
        Ok(())
    }

    fn closed(&self, _was_destroyed: bool) {
        self.gui_closed.store(true, Ordering::Release);
    }
}

/// Main-thread-only callback state.
#[derive(Default)]
pub struct MainThread {
    /// Accumulated `ParamRescanFlags` bits.
    pub params_rescan: Cell<u32>,
    pub latency_changed: Cell<bool>,
    pub state_dirty: Cell<bool>,
    pub ports_changed: Cell<bool>,
    pub timers: RefCell<Timers>,
}

impl MainThreadHandler<'_> for MainThread {}

impl HostParamsImplMainThread for MainThread {
    fn rescan(&self, flags: ParamRescanFlags) {
        self.params_rescan
            .set(self.params_rescan.get() | flags.bits());
    }

    fn clear(&self, _param_id: ClapId, _flags: ParamClearFlags) {}
}

impl HostLatencyImpl for MainThread {
    fn changed(&self) {
        self.latency_changed.set(true);
    }
}

impl HostStateImpl for MainThread {
    fn mark_dirty(&self) {
        self.state_dirty.set(true);
    }
}

impl HostAudioPortsImpl for MainThread {
    fn is_rescan_flag_supported(&self, _flag: AudioPortRescanFlags) -> bool {
        true
    }

    fn rescan(&self, _flags: AudioPortRescanFlags) {
        self.ports_changed.set(true);
    }
}

impl HostNotePortsImpl for MainThread {
    fn supported_dialects(&self) -> NoteDialects {
        NoteDialects::CLAP | NoteDialects::MIDI
    }

    fn rescan(&self, _flags: NotePortRescanFlags) {
        self.ports_changed.set(true);
    }
}

impl HostTimerImpl for MainThread {
    fn register_timer(&self, period_ms: u32) -> Result<TimerId, HostError> {
        Ok(self
            .timers
            .borrow_mut()
            .register(Duration::from_millis(period_ms as u64)))
    }

    fn unregister_timer(&self, timer_id: TimerId) -> Result<(), HostError> {
        if self.timers.borrow_mut().unregister(timer_id) {
            Ok(())
        } else {
            Err(HostError::Message("unknown timer id"))
        }
    }
}

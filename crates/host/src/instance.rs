//! The main-thread half of a plugin instance.

use crate::bundle::PluginDescriptor;
use crate::events::HostEvent;
use crate::handlers::{Handlers, MainThread, Shared, host_info};
use crate::info::{AudioPort, NotePort, ParamInfo, PluginKind, Ports};
use crate::processor::{AudioProcessor, NoteDialect, ParamChange, ProcessorParts, Report};
use crate::window::{ParentWindow, WindowEvent};
use anyhow::{Result, anyhow, bail};
use clack_extensions::audio_ports::{AudioPortFlags, AudioPortInfoBuffer, PluginAudioPorts};
use clack_extensions::gui::{GuiConfiguration, GuiSize, PluginGui};
use clack_extensions::latency::PluginLatency;
use clack_extensions::note_ports::{NoteDialects, NotePortInfoBuffer, PluginNotePorts};
use clack_extensions::params::{ParamInfoBuffer, ParamRescanFlags, PluginParams};
use clack_extensions::state::PluginState;
use clack_extensions::tail::PluginTail;
use clack_extensions::timer::PluginTimer;
use clack_host::events::event_types::ParamValueEvent;
use clack_host::prelude::*;
use std::ffi::CString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// Capacity of the main-thread to audio-thread parameter queue, per instance.
const PARAM_QUEUE: usize = 1024;

#[derive(Clone, Copy, Default)]
struct Extensions {
    params: Option<PluginParams>,
    state: Option<PluginState>,
    gui: Option<PluginGui>,
    latency: Option<PluginLatency>,
    audio_ports: Option<PluginAudioPorts>,
    note_ports: Option<PluginNotePorts>,
    timer: Option<PluginTimer>,
    tail: Option<PluginTail>,
}

struct Activation {
    changes: rtrb::Producer<ParamChange>,
    reports: rtrb::Consumer<Report>,
}

struct Editor {
    window: Option<ParentWindow>,
    resizable: bool,
}

/// How long closing an editor waits for it to take its window down.
const EDITOR_CLOSE_TIMEOUT: Duration = Duration::from_secs(1);

/// A plugin instance, owned by the thread that created it (its "main thread").
///
/// Everything here is main-thread only; the instance is not `Send`. Audio runs through the
/// [`AudioProcessor`] returned by [`activate`](Self::activate), which may move to another
/// thread. Call [`poll`](Self::poll) regularly (e.g. every GUI frame) so the plugin's
/// main-thread requests, editor window and timers are serviced.
pub struct PluginInstance {
    instance: clack_host::plugin::PluginInstance<Handlers>,
    descriptor: PluginDescriptor,
    bundle_path: PathBuf,
    ext: Extensions,
    ports: Ports,
    params: Vec<ParamInfo>,
    values: Vec<f64>,
    active: Option<Activation>,
    editor: Option<Editor>,
}

impl PluginInstance {
    pub(crate) fn new(
        entry: &PluginEntry,
        descriptor: PluginDescriptor,
        bundle_path: PathBuf,
    ) -> Result<Self> {
        let id = CString::new(descriptor.id.as_str())?;
        let instance = clack_host::plugin::PluginInstance::<Handlers>::new(
            |_| Shared::default(),
            |_| MainThread::default(),
            entry,
            &id,
            &host_info(),
        )
        .map_err(|e| anyhow!("could not create plugin {:?}: {e}", descriptor.id))?;
        let shared = instance.plugin_shared_handle();
        let ext = Extensions {
            params: shared.get_extension(),
            state: shared.get_extension(),
            gui: shared.get_extension(),
            latency: shared.get_extension(),
            audio_ports: shared.get_extension(),
            note_ports: shared.get_extension(),
            timer: shared.get_extension(),
            tail: shared.get_extension(),
        };
        let mut this = Self {
            instance,
            descriptor,
            bundle_path,
            ext,
            ports: Ports::default(),
            params: Vec::new(),
            values: Vec::new(),
            active: None,
            editor: None,
        };
        this.ports = this.read_ports();
        this.rescan_params();
        Ok(this)
    }

    pub fn descriptor(&self) -> &PluginDescriptor {
        &self.descriptor
    }

    pub fn bundle_path(&self) -> &Path {
        &self.bundle_path
    }

    pub fn ports(&self) -> &Ports {
        &self.ports
    }

    pub fn kind(&self) -> PluginKind {
        self.ports.kind()
    }

    /// Whether the plugin has a sidechain input (an audio input besides the main one).
    pub fn has_sidechain(&self) -> bool {
        self.ports.sidechain().is_some()
    }

    // ---- Parameters -------------------------------------------------------------------

    pub fn params(&self) -> &[ParamInfo] {
        &self.params
    }

    pub fn param(&self, param_id: u32) -> Option<&ParamInfo> {
        self.params.iter().find(|p| p.id == param_id)
    }

    /// Finds a parameter by numeric id or by name (case-insensitive), as typed on a command
    /// line.
    pub fn find_param(&self, id_or_name: &str) -> Option<&ParamInfo> {
        let query = id_or_name.trim();
        if let Ok(id) = query.parse::<u32>()
            && let Some(param) = self.param(id)
        {
            return Some(param);
        }
        self.params
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(query))
            .or_else(|| {
                self.params.iter().find(|p| {
                    let path = format!("{}/{}", p.module, p.name);
                    path.eq_ignore_ascii_case(query)
                })
            })
    }

    /// The last known value: set by [`set_param`](Self::set_param), reported by the plugin, or
    /// read when the parameters were scanned.
    pub fn param_value(&self, param_id: u32) -> Option<f64> {
        let index = self.params.iter().position(|p| p.id == param_id)?;
        Some(self.values[index])
    }

    /// Re-reads every parameter value from the plugin.
    pub fn refresh_param_values(&mut self) {
        let Some(params) = self.ext.params else {
            return;
        };
        let handle = self.instance.plugin_handle();
        for (info, value) in self.params.iter().zip(&mut self.values) {
            if let Some(id) = ClapId::from_raw(info.id)
                && let Some(v) = params.get_value(&handle, id)
            {
                *value = v;
            }
        }
    }

    /// Sets a parameter to a plain value (clamped to its range). An active plugin receives it
    /// at the start of its next block; an inactive one immediately through a parameter flush.
    pub fn set_param(&mut self, param_id: u32, value: f64) -> Result<()> {
        let info = self.param(param_id).ok_or_else(|| {
            anyhow!(
                "{} has no parameter with id {param_id}",
                self.descriptor.name
            )
        })?;
        let value = info.clamp(value);
        match &mut self.active {
            Some(active) => active
                .changes
                .push(ParamChange { param_id, value })
                .map_err(|_| anyhow!("parameter queue is full; is the audio thread running?"))?,
            None => {
                self.flush_inactive(&[ParamChange { param_id, value }]);
            }
        }
        self.store_value(param_id, value);
        Ok(())
    }

    /// The plugin's display text for `value`, e.g. `"-6.0 dB"`.
    pub fn value_to_text(&mut self, param_id: u32, value: f64) -> Option<String> {
        let params = self.ext.params?;
        let id = ClapId::from_raw(param_id)?;
        let mut buffer = [0u8; 256];
        let handle = self.instance.plugin_handle();
        let text = params.value_to_text(&handle, id, value, &mut buffer).ok()?;
        Some(String::from_utf8_lossy(text).into_owned())
    }

    /// Parses display text such as `"-6 dB"` into a plain value, if the plugin supports it.
    pub fn text_to_value(&mut self, param_id: u32, text: &str) -> Option<f64> {
        let params = self.ext.params?;
        let id = ClapId::from_raw(param_id)?;
        let text = CString::new(text).ok()?;
        let handle = self.instance.plugin_handle();
        params.text_to_value(&handle, id, &text)
    }

    /// Interprets command-line input for a parameter: a number inside the parameter's range is
    /// taken as a plain value; anything else goes through the plugin's text parser.
    pub fn parse_param_value(&mut self, param_id: u32, input: &str) -> Result<f64> {
        let info = self
            .param(param_id)
            .cloned()
            .ok_or_else(|| anyhow!("no parameter {param_id}"))?;
        let input = input.trim();
        if let Ok(number) = input.parse::<f64>()
            && (info.min..=info.max).contains(&number)
        {
            return Ok(number);
        }
        self.text_to_value(param_id, input).ok_or_else(|| {
            anyhow!(
                "{:?} is not a value for {:?}: give a plain value in {}..={} or text the plugin understands",
                input,
                info.name,
                info.min,
                info.max
            )
        })
    }

    // ---- State ------------------------------------------------------------------------

    /// Whether the plugin has the state extension, so [`save_state`](Self::save_state) can
    /// work.
    pub fn can_save_state(&self) -> bool {
        self.ext.state.is_some()
    }

    /// The plugin's complete state as opaque bytes, for storing in a song.
    pub fn save_state(&mut self) -> Result<Vec<u8>> {
        let state = self
            .ext
            .state
            .ok_or_else(|| anyhow!("{} cannot save state", self.descriptor.name))?;
        let mut bytes = Vec::new();
        state
            .save(&self.instance.plugin_handle(), &mut bytes)
            .map_err(|e| anyhow!("{} failed to save its state: {e}", self.descriptor.name))?;
        Ok(bytes)
    }

    /// Restores state from [`save_state`](Self::save_state) and re-reads parameter values.
    pub fn load_state(&mut self, bytes: &[u8]) -> Result<()> {
        let state = self
            .ext
            .state
            .ok_or_else(|| anyhow!("{} cannot load state", self.descriptor.name))?;
        let mut reader = bytes;
        state
            .load(&self.instance.plugin_handle(), &mut reader)
            .map_err(|e| anyhow!("{} rejected the saved state: {e}", self.descriptor.name))?;
        self.refresh_param_values();
        Ok(())
    }

    /// Processing latency in samples, for delay compensation. Meaningful once activated.
    pub fn latency(&mut self) -> u32 {
        match self.ext.latency {
            Some(latency) => latency.get(&self.instance.plugin_handle()),
            None => 0,
        }
    }

    // ---- Activation ---------------------------------------------------------------------

    pub fn is_active(&self) -> bool {
        self.active.is_some()
    }

    /// Prepares the plugin for audio at `sample_rate` with blocks of at most `max_frames`,
    /// returning the processor to move to the audio thread.
    pub fn activate(&mut self, sample_rate: f64, max_frames: u32) -> Result<AudioProcessor> {
        if self.active.is_some() {
            bail!("{} is already active", self.descriptor.name);
        }
        self.ports = self.read_ports();
        let config = PluginAudioConfiguration {
            sample_rate,
            min_frames_count: 1,
            max_frames_count: max_frames.max(1),
        };
        let processor = self
            .instance
            .activate(|_, _| (), config)
            .map_err(|e| anyhow!("{} failed to activate: {e}", self.descriptor.name))?;
        let (changes_tx, changes_rx) = rtrb::RingBuffer::new(PARAM_QUEUE);
        let (reports_tx, reports_rx) = rtrb::RingBuffer::new(PARAM_QUEUE);
        let dialect = match self.ports.note_inputs.first() {
            Some(port) if port.accepts_clap_notes => NoteDialect::Clap,
            Some(port) if port.accepts_midi => NoteDialect::Midi,
            _ => NoteDialect::None,
        };
        self.active = Some(Activation {
            changes: changes_tx,
            reports: reports_rx,
        });
        Ok(AudioProcessor::new(ProcessorParts {
            processor,
            ports: self.ports.clone(),
            dialect,
            changes: changes_rx,
            reports: reports_tx,
            max_frames: max_frames.max(1) as usize,
            tail: self.ext.tail,
        }))
    }

    /// Takes back the processor from [`activate`](Self::activate) and deactivates the
    /// plugin. Call [`AudioProcessor::stop_processing`] on the audio thread first.
    pub fn deactivate(&mut self, processor: AudioProcessor) {
        let (processor, unheard) = processor.into_stopped();
        self.instance.deactivate(processor);
        if let Some(mut active) = self.active.take() {
            self.apply_reports(&mut active.reports, &mut Vec::new());
        }
        // Changes no block picked up; the plugin's saved state would miss them.
        if !unheard.is_empty() {
            for change in &unheard {
                self.store_value(change.param_id, change.value);
            }
            self.flush_inactive(&unheard);
        }
    }

    // ---- Main-thread servicing ------------------------------------------------------------

    /// Services the plugin's main-thread requests, its editor window and timers, and returns
    /// what happened. Cheap when nothing did; call it every GUI frame.
    pub fn poll(&mut self) -> Vec<HostEvent> {
        let mut events = Vec::new();
        if self.take_flag(|s| &s.callback_requested) {
            self.instance.call_on_main_thread_callback();
        }
        if self.take_flag(|s| &s.flush_requested) && self.active.is_none() {
            // An inactive plugin's editor changed something; flushing collects the changes.
            events.extend(self.flush_inactive(&[]));
        }
        if self.take_flag(|s| &s.restart_requested) {
            events.push(HostEvent::RestartRequested);
        }

        if let Some(mut active) = self.active.take() {
            self.apply_reports(&mut active.reports, &mut events);
            self.active = Some(active);
        }

        let (rescan, latency_changed, dirty, ports_changed) = self.instance.access_handler(|m| {
            (
                ParamRescanFlags::from_bits_truncate(m.params_rescan.replace(0)),
                m.latency_changed.replace(false),
                m.state_dirty.replace(false),
                m.ports_changed.replace(false),
            )
        });
        if rescan.intersects(ParamRescanFlags::INFO | ParamRescanFlags::ALL) {
            self.rescan_params();
            events.push(HostEvent::ParamsRescanned);
        } else if rescan.intersects(ParamRescanFlags::VALUES | ParamRescanFlags::TEXT) {
            self.refresh_param_values();
            events.push(HostEvent::ParamsRescanned);
        }
        if latency_changed {
            let samples = self.latency();
            events.push(HostEvent::LatencyChanged { samples });
        }
        if dirty {
            events.push(HostEvent::StateDirty);
        }
        if ports_changed {
            events.push(HostEvent::RestartRequested);
        }

        self.tick_timers();
        self.poll_editor(&mut events);

        self.instance.access_shared_handler(|s| {
            s.log.drain(|line| {
                events.push(HostEvent::Log {
                    severity: line.severity(),
                    message: line.message().to_owned(),
                })
            })
        });
        events
    }

    // ---- Editor -------------------------------------------------------------------------

    pub fn has_gui(&mut self) -> bool {
        let Some(gui) = self.ext.gui else {
            return false;
        };
        let handle = self.instance.plugin_handle();
        [false, true]
            .into_iter()
            .any(|is_floating| gui.is_api_supported(&handle, window_api(is_floating)))
    }

    pub fn is_gui_open(&self) -> bool {
        self.editor.is_some()
    }

    /// The X11 id of the window holding the embedded editor, e.g. for screenshots. `None` for
    /// a floating editor, and on Windows and macOS.
    pub fn gui_window_id(&self) -> Option<u32> {
        self.editor.as_ref()?.window.as_ref()?.x11_id()
    }

    /// Opens the plugin's editor: embedded in a new window titled `title` when the plugin
    /// supports that (all nih-plug plugins), otherwise as the plugin's own floating window.
    pub fn open_gui(&mut self, title: &str) -> Result<()> {
        if self.editor.is_some() {
            return Ok(());
        }
        let gui = self
            .ext
            .gui
            .ok_or_else(|| anyhow!("{} has no editor", self.descriptor.name))?;
        // A close or resize the last editor asked for must not hit this one.
        self.instance.access_shared_handler(|s| s.reset_gui());
        let handle = self.instance.plugin_handle();
        let (embedded, floating) = (window_api(false), window_api(true));

        if gui.is_api_supported(&handle, embedded) {
            let connection = ParentWindow::connect()?;
            gui.create(&handle, embedded)
                .map_err(|e| anyhow!("editor creation failed: {e}"))?;
            let monitor = connection.monitor();
            if let Some(scale) = connection.scale() {
                scale_editor(scale, monitor, |scale| {
                    // Plugins that scale themselves, or not at all, refuse.
                    gui.set_scale(&handle, scale).ok()?;
                    gui.get_size(&handle)
                });
            }
            let size = gui.get_size(&handle).unwrap_or(GuiSize {
                width: 640,
                height: 480,
            });
            let resizable = gui.can_resize(&handle);
            let window =
                match ParentWindow::open(connection, title, size.width, size.height, resizable) {
                    Ok(window) => window,
                    Err(e) => {
                        gui.destroy(&handle);
                        return Err(e);
                    }
                };
            // SAFETY: the window outlives the editor: `close_gui` destroys the editor before
            // dropping the window.
            if let Err(e) = unsafe { gui.set_parent(&handle, window.clap_window()) } {
                gui.destroy(&handle);
                return Err(anyhow!("editor refused its parent window: {e}"));
            }
            let _ = gui.show(&handle);
            self.editor = Some(Editor {
                window: Some(window),
                resizable,
            });
            if let Some((width, height)) = monitor {
                let limit = GuiSize { width, height }.pack_to_u64();
                self.instance
                    .access_shared_handler(|s| s.gui_limit.store(limit, Ordering::Release));
            }
        } else if gui.is_api_supported(&handle, floating) {
            gui.create(&handle, floating)
                .map_err(|e| anyhow!("editor creation failed: {e}"))?;
            if let Ok(title) = CString::new(title) {
                gui.suggest_title(&handle, &title);
            }
            if let Err(e) = gui.show(&handle) {
                gui.destroy(&handle);
                return Err(anyhow!("editor could not be shown: {e}"));
            }
            self.editor = Some(Editor {
                window: None,
                resizable: false,
            });
        } else {
            bail!(
                "{} has no {:?} editor",
                self.descriptor.name,
                ParentWindow::API
            );
        }
        self.set_gui_open(true);
        Ok(())
    }

    fn set_gui_open(&self, open: bool) {
        self.instance
            .access_shared_handler(|s| s.gui_open.store(open, Ordering::Release));
    }

    /// Destroys the editor, then its window once the editor's own window has gone from it.
    pub fn close_gui(&mut self) {
        let Some(editor) = self.editor.take() else {
            return;
        };
        self.set_gui_open(false);
        if let Some(gui) = self.ext.gui {
            gui.destroy(&self.instance.plugin_handle());
        }
        if let Some(window) = &editor.window {
            window.wait_for_children(EDITOR_CLOSE_TIMEOUT);
        }
    }

    // ---- Internals ----------------------------------------------------------------------

    /// Reads and clears one of the flags plugins set from any thread.
    fn take_flag(&self, flag: fn(&Shared) -> &AtomicBool) -> bool {
        self.instance
            .access_shared_handler(|s| flag(s).swap(false, Ordering::AcqRel))
    }

    fn poll_editor(&mut self, events: &mut Vec<HostEvent>) {
        let Some(gui) = self.ext.gui else { return };
        if self.editor.is_none() {
            return;
        }
        let closed_by_plugin = self.take_flag(|s| &s.gui_closed);
        let requested = self
            .instance
            .access_shared_handler(|s| s.gui_resize.swap(0, Ordering::AcqRel));
        let window_events = match self.editor.as_mut().and_then(|e| e.window.as_mut()) {
            Some(window) => window.poll(),
            None => Vec::new(),
        };
        if closed_by_plugin || window_events.contains(&WindowEvent::CloseRequested) {
            self.close_gui();
            events.push(HostEvent::GuiClosed);
            return;
        }
        let handle = self.instance.plugin_handle();
        let Some(editor) = self.editor.as_mut() else {
            return;
        };
        let Some(window) = editor.window.as_mut() else {
            return;
        };
        if requested != 0 {
            let size = GuiSize::unpack_from_u64(requested);
            window.resize(size.width, size.height);
            let _ = gui.set_size(&handle, size);
        }
        for event in window_events {
            if let WindowEvent::Resized(width, height) = event {
                let wanted = GuiSize { width, height };
                if editor.resizable {
                    let size = gui.adjust_size(&handle, wanted).unwrap_or(wanted);
                    let _ = gui.set_size(&handle, size);
                    if size != wanted {
                        window.resize(size.width, size.height);
                    }
                } else if let Some(size) = gui.get_size(&handle)
                    && size != wanted
                {
                    window.resize(size.width, size.height);
                }
            }
        }
    }

    fn tick_timers(&mut self) {
        let Some(timer) = self.ext.timer else { return };
        let due = self
            .instance
            .access_handler(|m| m.timers.borrow_mut().due(Instant::now()));
        let handle = self.instance.plugin_handle();
        for id in due {
            timer.on_timer(&handle, id);
        }
    }

    fn apply_reports(&mut self, reports: &mut rtrb::Consumer<Report>, events: &mut Vec<HostEvent>) {
        while let Ok(report) = reports.pop() {
            events.push(match report {
                Report::Value { param_id, value } => self.changed(param_id, value),
                Report::GestureBegin { param_id } => HostEvent::GestureBegin { param_id },
                Report::GestureEnd { param_id } => HostEvent::GestureEnd { param_id },
            });
        }
    }

    /// Stores a value the plugin reported and makes its event.
    fn changed(&mut self, param_id: u32, value: f64) -> HostEvent {
        let previous = self.store_value(param_id, value).unwrap_or(value);
        HostEvent::ParamChanged {
            param_id,
            value,
            previous,
        }
    }

    /// Stores a parameter's value, returning the one it replaces.
    fn store_value(&mut self, param_id: u32, value: f64) -> Option<f64> {
        let index = self.params.iter().position(|p| p.id == param_id)?;
        Some(std::mem::replace(&mut self.values[index], value))
    }

    /// Sends parameter changes to an inactive plugin, and records what it reports back.
    fn flush_inactive(&mut self, changes: &[ParamChange]) -> Vec<HostEvent> {
        let mut reported = Vec::new();
        let Some(params) = self.ext.params else {
            return reported;
        };
        let input: Vec<ParamValueEvent> = changes
            .iter()
            .filter_map(|c| {
                Some(ParamValueEvent::new(
                    0,
                    ClapId::from_raw(c.param_id)?,
                    Pckn::match_all(),
                    c.value,
                ))
            })
            .collect();
        let mut output = EventBuffer::new();
        let Some(mut handle) = self.instance.inactive_plugin_handle() else {
            return reported;
        };
        params.flush(
            &mut handle,
            &InputEvents::from_buffer(&input),
            &mut output.as_output(),
        );
        for event in output.iter() {
            if let Some(e) = event.as_event::<ParamValueEvent>()
                && let Some(id) = e.param_id()
            {
                reported.push(self.changed(id.get(), e.value()));
            }
        }
        reported
    }

    fn rescan_params(&mut self) {
        self.params.clear();
        if let Some(params) = self.ext.params {
            let handle = self.instance.plugin_handle();
            let mut buffer = ParamInfoBuffer::new();
            for index in 0..params.count(&handle) {
                if let Some(info) = params.get_info(&handle, index, &mut buffer) {
                    self.params.push(ParamInfo::from_clack(&info));
                }
            }
        }
        self.values = self.params.iter().map(|p| p.default).collect();
        self.refresh_param_values();
    }

    fn read_ports(&mut self) -> Ports {
        let handle = self.instance.plugin_handle();
        let mut ports = Ports::default();
        if let Some(audio) = self.ext.audio_ports {
            let mut buffer = AudioPortInfoBuffer::new();
            for is_input in [true, false] {
                for index in 0..audio.count(&handle, is_input) {
                    let Some(info) = audio.get(&handle, index, is_input, &mut buffer) else {
                        continue;
                    };
                    let port = AudioPort {
                        id: info.id.get(),
                        name: String::from_utf8_lossy(info.name).into_owned(),
                        channels: info.channel_count,
                        is_main: info.flags.contains(AudioPortFlags::IS_MAIN),
                    };
                    if is_input {
                        &mut ports.audio_inputs
                    } else {
                        &mut ports.audio_outputs
                    }
                    .push(port);
                }
            }
        }
        if let Some(notes) = self.ext.note_ports {
            let mut buffer = NotePortInfoBuffer::new();
            for is_input in [true, false] {
                for index in 0..notes.count(&handle, is_input) {
                    let Some(info) = notes.get(&handle, index, is_input, &mut buffer) else {
                        continue;
                    };
                    let port = NotePort {
                        id: info.id.get(),
                        name: String::from_utf8_lossy(info.name).into_owned(),
                        accepts_clap_notes: info.supported_dialects.contains(NoteDialects::CLAP),
                        accepts_midi: info.supported_dialects.contains(NoteDialects::MIDI),
                    };
                    if is_input {
                        &mut ports.note_inputs
                    } else {
                        &mut ports.note_outputs
                    }
                    .push(port);
                }
            }
        }
        ports
    }
}

/// The part of the monitor's height an editor may take: the rest is for its title bar and the
/// desktop's panel.
const EDITOR_HEIGHT_SHARE: f64 = 0.94;

/// Draws an editor at the desktop's `scale`, or smaller if it would not fit the monitor. `set`
/// tries a scale and returns the editor's size at it, or `None` if the plugin refuses.
fn scale_editor(
    scale: f64,
    monitor: Option<(u32, u32)>,
    mut set: impl FnMut(f64) -> Option<GuiSize>,
) {
    let scale = scale.clamp(0.5, 8.0);
    let (Some(size), Some((width, height))) = (set(scale), monitor) else {
        return;
    };
    let fit = (f64::from(width) / f64::from(size.width.max(1)))
        .min(f64::from(height) * EDITOR_HEIGHT_SHARE / f64::from(size.height.max(1)));
    if fit < 1.0 {
        set((scale * fit).max(0.5));
    }
}

/// The platform's windowing API, which is the one editors are asked for.
fn window_api(is_floating: bool) -> GuiConfiguration<'static> {
    GuiConfiguration {
        api_type: ParentWindow::API,
        is_floating,
    }
}

impl Drop for PluginInstance {
    fn drop(&mut self) {
        if self.active.is_some() {
            DROPPED_WHILE_ACTIVE.fetch_add(1, Ordering::Relaxed);
        }
        self.close_gui();
    }
}

static DROPPED_WHILE_ACTIVE: AtomicUsize = AtomicUsize::new(0);

/// How many plugin instances this process dropped while still active, i.e. without their
/// processor being handed back to [`PluginInstance::deactivate`]. A diagnostic for hosts'
/// shutdown order; it should stay 0.
pub fn dropped_while_active() -> usize {
    DROPPED_WHILE_ACTIVE.load(Ordering::Relaxed)
}

/// Convenience for error messages: `"Name (id)"`.
impl std::fmt::Debug for PluginInstance {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.descriptor.name, self.descriptor.id)
    }
}

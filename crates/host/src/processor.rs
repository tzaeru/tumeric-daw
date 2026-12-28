//! The audio-thread half of a plugin instance.

use crate::events::{PluginEvent, Tail, Transport};
use crate::handlers::Handlers;
use crate::info::{AudioPort, Ports};
use clack_extensions::tail::{PluginTail, TailLength};
use clack_host::events::event_types::{
    MidiEvent, NoteOffEvent, NoteOnEvent, ParamGestureBeginEvent, ParamGestureEndEvent,
    ParamValueEvent, TransportEvent, TransportFlags,
};
use clack_host::events::{EventFlags, Match};
use clack_host::prelude::*;
use clack_host::utils::{BeatTime, SecondsTime};
use std::fmt;
use std::sync::atomic::Ordering;

/// Maximum events per block going into a plugin, and the room set aside for those it sends
/// back. Further events for a plugin are dropped rather than growing a buffer on the audio
/// thread.
pub const EVENT_CAPACITY: usize = 2048;

/// A main-thread parameter change on its way to the audio thread.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ParamChange {
    pub param_id: u32,
    pub value: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoteDialect {
    Clap,
    Midi,
    None,
}

/// Why a block could not be processed. Carries no heap data so it is cheap on the audio thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessError {
    /// More frames than the `max_frames` given at activation.
    BlockTooLarge {
        frames: usize,
        max_frames: usize,
    },
    StartFailed,
    PluginFailed,
}

impl fmt::Display for ProcessError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProcessError::BlockTooLarge { frames, max_frames } => {
                write!(
                    f,
                    "block of {frames} frames exceeds the activated maximum of {max_frames}"
                )
            }
            ProcessError::StartFailed => f.write_str("plugin refused to start processing"),
            ProcessError::PluginFailed => f.write_str("plugin reported a processing error"),
        }
    }
}

impl std::error::Error for ProcessError {}

/// One audio port's channels, each `max_frames` long, laid out back to back.
struct PortBuffer {
    channels: usize,
    data: Vec<f32>,
}

impl PortBuffer {
    /// Copies a stereo signal in (channels `max` apart), each channel times its gain; a mono
    /// port gets the average.
    fn fill(&mut self, left: &[f32], right: &[f32], [gain_left, gain_right]: [f32; 2], max: usize) {
        let frames = left.len();
        match self.channels {
            0 => {}
            1 => {
                for (out, (l, r)) in self.data.iter_mut().zip(left.iter().zip(right.iter())) {
                    *out = 0.5 * (l * gain_left + r * gain_right);
                }
            }
            _ => {
                let (out_left, rest) = self.data.split_at_mut(max);
                for (channel, input, gain) in [
                    (&mut out_left[..frames], left, gain_left),
                    (&mut rest[..frames], right, gain_right),
                ] {
                    if gain == 1.0 {
                        channel.copy_from_slice(input);
                    } else {
                        for (out, sample) in channel.iter_mut().zip(input) {
                            *out = sample * gain;
                        }
                    }
                }
            }
        }
    }
}

/// A signal for a plugin's sidechain input: two channels, each scaled by its gain on the way
/// in (a track's fader and pan, say), so the caller needs no buffer of its own.
#[derive(Clone, Copy, Debug)]
pub struct Key<'a> {
    pub left: &'a [f32],
    pub right: &'a [f32],
    pub gains: [f32; 2],
}

/// A signal below this level (-120 dBFS) counts as silent.
pub const SILENCE: f32 = 1e-6;

impl<'a> Key<'a> {
    /// Whether anything can be heard on it.
    pub fn is_silent(&self) -> bool {
        let quiet = |samples: &[f32], gain: f32| {
            gain == 0.0 || samples.iter().all(|s| (s * gain).abs() <= SILENCE)
        };
        quiet(self.left, self.gains[0]) && quiet(self.right, self.gains[1])
    }

    /// `left` and `right` as they are.
    pub fn new(left: &'a [f32], right: &'a [f32]) -> Self {
        Self {
            left,
            right,
            gains: [1.0, 1.0],
        }
    }

    /// `left` and `right` times `gains`.
    pub fn scaled(self, gains: [f32; 2]) -> Self {
        Self { gains, ..self }
    }
}

/// Processes audio for an activated plugin. Created by `PluginInstance::activate` on the main
/// thread, then moved to the audio thread. It does not allocate, lock or block.
///
/// Before handing it back to `PluginInstance::deactivate`, call
/// [`stop_processing`](Self::stop_processing) on the audio thread.
pub struct AudioProcessor {
    processor: PluginAudioProcessor<Handlers>,
    input_ports: AudioPorts,
    output_ports: AudioPorts,
    inputs: Vec<PortBuffer>,
    outputs: Vec<PortBuffer>,
    main_input: Option<usize>,
    main_output: Option<usize>,
    sidechain_input: Option<usize>,
    dialect: NoteDialect,
    events_in: EventBuffer,
    events_out: EventBuffer,
    changes: rtrb::Consumer<ParamChange>,
    /// Parameter changes and gestures the plugin made itself, on their way to the main thread.
    reports: rtrb::Producer<Report>,
    max_frames: usize,
    steady_time: u64,
    tail_extension: Option<PluginTail>,
    tail: Tail,
    /// The plugin asked with its last block to be processed on, whatever it puts out.
    goes_on: bool,
}

/// What the plugin did on the audio thread, for the main thread to turn into
/// [`HostEvent`](crate::HostEvent)s.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Report {
    Value { param_id: u32, value: f64 },
    GestureBegin { param_id: u32 },
    GestureEnd { param_id: u32 },
}

pub(crate) struct ProcessorParts {
    pub processor: StoppedPluginAudioProcessor<Handlers>,
    pub ports: Ports,
    pub dialect: NoteDialect,
    pub changes: rtrb::Consumer<ParamChange>,
    pub reports: rtrb::Producer<Report>,
    pub max_frames: usize,
    pub tail: Option<PluginTail>,
}

impl AudioProcessor {
    pub(crate) fn new(parts: ProcessorParts) -> Self {
        let buffers = |ports: &[AudioPort]| -> Vec<PortBuffer> {
            ports
                .iter()
                .map(|p| PortBuffer {
                    channels: p.channels as usize,
                    data: vec![0.0; p.channels as usize * parts.max_frames],
                })
                .collect()
        };
        let inputs = buffers(&parts.ports.audio_inputs);
        let outputs = buffers(&parts.ports.audio_outputs);
        let channel_count = |b: &[PortBuffer]| b.iter().map(|p| p.channels).sum::<usize>();
        Self {
            input_ports: AudioPorts::with_capacity(channel_count(&inputs), inputs.len()),
            output_ports: AudioPorts::with_capacity(channel_count(&outputs), outputs.len()),
            main_input: Ports::main_index(&parts.ports.audio_inputs),
            main_output: Ports::main_index(&parts.ports.audio_outputs),
            sidechain_input: parts.ports.sidechain_index(),
            inputs,
            outputs,
            processor: parts.processor.into(),
            dialect: parts.dialect,
            events_in: EventBuffer::with_capacity(EVENT_CAPACITY),
            events_out: EventBuffer::with_capacity(EVENT_CAPACITY),
            changes: parts.changes,
            reports: parts.reports,
            max_frames: parts.max_frames,
            steady_time: 0,
            tail_extension: parts.tail,
            tail: Tail::None,
            goes_on: true,
        }
    }

    /// What the plugin said about its tail with the last block it processed.
    pub fn tail(&self) -> Tail {
        self.tail
    }

    /// Whether the plugin can go without blocks while nothing goes in and nothing comes out:
    /// it did not ask to go on, its editor is closed (it may show what the audio thread
    /// does), it has not asked to be processed, and no parameter change waits for it.
    pub fn may_rest(&mut self) -> bool {
        let asked = self.processor.access_shared_handler(|shared| {
            shared.process_requested.swap(false, Ordering::AcqRel)
                || shared.gui_open.load(Ordering::Acquire)
        });
        !self.goes_on && !asked && self.changes.is_empty()
    }

    /// Lets a block of `frames` pass without the plugin.
    pub fn skip(&mut self, frames: usize) {
        self.steady_time += frames as u64;
    }

    /// Processes one block in place: `left`/`right` are the input for effects (ignored by
    /// instruments) and receive the output. Mono plugins get the average of both channels and
    /// their output is copied to both.
    ///
    /// `events` must be sorted by time and fall within the block. Parameter changes made on the
    /// main thread since the last block are applied at its start. A sidechain input, if the
    /// plugin has one, gets silence; see [`process_keyed`](Self::process_keyed).
    pub fn process(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        events: &[PluginEvent],
        transport: Option<&Transport>,
    ) -> Result<ProcessStatus, ProcessError> {
        self.process_keyed(left, right, None, events, transport)
    }

    /// Whether the plugin has a sidechain input for [`process_keyed`](Self::process_keyed).
    pub fn has_sidechain(&self) -> bool {
        self.sidechain_input.is_some()
    }

    /// [`process`](Self::process) with `key` (channels at least as long as the block) on the
    /// plugin's sidechain input: its first audio input besides the main one. `None`, or a
    /// plugin without such an input, leaves it silent. A mono sidechain gets the average.
    pub fn process_keyed(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        key: Option<Key>,
        events: &[PluginEvent],
        transport: Option<&Transport>,
    ) -> Result<ProcessStatus, ProcessError> {
        let frames = left.len().min(right.len());
        if frames > self.max_frames {
            self.tail = Tail::None;
            return Err(ProcessError::BlockTooLarge {
                frames,
                max_frames: self.max_frames,
            });
        }
        if frames == 0 {
            return Ok(ProcessStatus::Continue);
        }
        let max = self.max_frames;
        self.goes_on = true;

        for port in &mut self.inputs {
            port.data.fill(0.0);
        }
        if let Some(port) = self.main_input.and_then(|i| self.inputs.get_mut(i)) {
            port.fill(&left[..frames], &right[..frames], [1.0, 1.0], max);
        }
        if let Some(key) = key
            && let Some(port) = self.sidechain_input.and_then(|i| self.inputs.get_mut(i))
        {
            let frames = frames.min(key.left.len()).min(key.right.len());
            port.fill(&key.left[..frames], &key.right[..frames], key.gains, max);
        }

        self.events_in.clear();
        self.events_out.clear();
        self.queue_main_thread_changes();
        let transport = transport.map(transport_event);
        if self.events_in.is_empty() && events.first().is_some_and(|e| e.time() > 0) {
            // nih-plug applies the first event of a block at sample 0 whatever its time (it
            // only checks the events after it for splitting). Leading with a transport event,
            // which it handles without side effects, keeps the real first event on its sample.
            let lead = transport.unwrap_or_else(|| TransportEvent {
                flags: TransportFlags::empty(),
                ..transport_event(&Transport::default())
            });
            self.events_in.push(&lead);
        }
        for event in events {
            self.push_event(event);
        }

        let Self {
            processor,
            input_ports,
            output_ports,
            inputs,
            outputs,
            events_in,
            events_out,
            steady_time,
            ..
        } = self;
        // A plugin that fails has no tail to wait for.
        let Ok(started) = processor.ensure_processing_started() else {
            self.tail = Tail::None;
            return Err(ProcessError::StartFailed);
        };
        let ins = input_ports.with_input_buffers(inputs.iter_mut().map(|port| AudioPortBuffer {
            latency: 0,
            channels: AudioPortBufferType::f32_input_only(port.data.chunks_exact_mut(max).map(
                |c| InputChannel {
                    buffer: &mut c[..frames],
                    is_constant: false,
                },
            )),
        }));
        let mut outs =
            output_ports.with_output_buffers(outputs.iter_mut().map(|port| AudioPortBuffer {
                latency: 0,
                channels: AudioPortBufferType::f32_output_only(
                    port.data.chunks_exact_mut(max).map(|c| &mut c[..frames]),
                ),
            }));
        let Ok(status) = started.process(
            &ins,
            &mut outs,
            &events_in.as_input(),
            &mut events_out.as_output(),
            Some(*steady_time),
            transport.as_ref(),
        ) else {
            self.tail = Tail::None;
            return Err(ProcessError::PluginFailed);
        };
        *steady_time += frames as u64;
        self.tail = match (status, self.tail_extension) {
            // It only asks to be processed while its output is audible.
            (ProcessStatus::ContinueIfNotQuiet | ProcessStatus::Sleep, _) | (_, None) => Tail::None,
            (ProcessStatus::Continue | ProcessStatus::Tail, Some(extension)) => {
                match extension.get(&started.plugin_handle()) {
                    TailLength::Finite(samples) => Tail::Samples(samples),
                    TailLength::Infinite => Tail::Open,
                }
            }
        };

        // nih-plug asks to go on while a tail with an end lasts, too.
        self.goes_on = status == ProcessStatus::Continue && !matches!(self.tail, Tail::Samples(_));

        let port = self.main_output.and_then(|i| self.outputs.get(i));
        let is_effect = self.main_input.is_some();
        write_output(
            port,
            is_effect,
            max,
            &mut left[..frames],
            &mut right[..frames],
        );
        self.report_outputs();
        Ok(status)
    }

    /// Ends continuous processing. Call on the audio thread before sending the processor back.
    pub fn stop_processing(&mut self) {
        self.processor.ensure_processing_stopped();
    }

    /// The stopped processor, and the parameter changes that came after its last block.
    pub(crate) fn into_stopped(
        mut self,
    ) -> (StoppedPluginAudioProcessor<Handlers>, Vec<ParamChange>) {
        let unheard = std::iter::from_fn(|| self.changes.pop().ok()).collect();
        (self.processor.into_stopped(), unheard)
    }

    fn queue_main_thread_changes(&mut self) {
        while let Ok(change) = self.changes.pop() {
            let Some(id) = ClapId::from_raw(change.param_id) else {
                continue;
            };
            if self.events_in.len() as usize >= EVENT_CAPACITY {
                break;
            }
            self.events_in.push(&ParamValueEvent::new(
                0,
                id,
                Pckn::match_all(),
                change.value,
            ));
        }
    }

    fn push_event(&mut self, event: &PluginEvent) {
        if self.events_in.len() as usize >= EVENT_CAPACITY {
            return;
        }
        let (time, key, velocity, on) = match *event {
            PluginEvent::NoteOn {
                time,
                key,
                velocity,
            } => (time, key, velocity, true),
            PluginEvent::NoteOff {
                time,
                key,
                velocity,
            } => (time, key, velocity, false),
            PluginEvent::Param {
                time,
                param_id,
                value,
            } => {
                if let Some(id) = ClapId::from_raw(param_id) {
                    self.events_in
                        .push(&ParamValueEvent::new(time, id, Pckn::match_all(), value));
                }
                return;
            }
        };
        let pckn = Pckn::new(0u16, 0u16, key as u16, Match::All);
        let midi_velocity = (velocity * 127.0).round().clamp(0.0, 127.0) as u8;
        match (self.dialect, on) {
            (NoteDialect::Clap, true) => {
                self.events_in
                    .push(&NoteOnEvent::new(time, pckn, velocity as f64));
            }
            (NoteDialect::Clap, false) => {
                self.events_in
                    .push(&NoteOffEvent::new(time, pckn, velocity as f64));
            }
            (NoteDialect::Midi, true) => {
                let data = [0x90, key & 0x7f, midi_velocity.max(1)];
                self.events_in.push(&MidiEvent::new(time, 0, data));
            }
            (NoteDialect::Midi, false) => {
                let data = [0x80, key & 0x7f, midi_velocity];
                self.events_in.push(&MidiEvent::new(time, 0, data));
            }
            (NoteDialect::None, _) => {}
        }
    }

    fn report_outputs(&mut self) {
        for event in self.events_out.iter() {
            let report = if let Some(e) = event.as_event::<ParamValueEvent>() {
                e.param_id().map(|id| Report::Value {
                    param_id: id.get(),
                    value: e.value(),
                })
            } else if let Some(e) = event.as_event::<ParamGestureBeginEvent>() {
                e.param_id()
                    .map(|id| Report::GestureBegin { param_id: id.get() })
            } else if let Some(e) = event.as_event::<ParamGestureEndEvent>() {
                e.param_id()
                    .map(|id| Report::GestureEnd { param_id: id.get() })
            } else {
                None
            };
            if let Some(report) = report {
                let _ = self.reports.push(report);
            }
        }
    }
}

/// Copies a plugin's main output port (channels `max` apart) into the host's buffers. With
/// no usable main output an effect passes its input on (the buffers already hold it) and an
/// instrument is silent.
fn write_output(
    port: Option<&PortBuffer>,
    is_effect: bool,
    max: usize,
    left: &mut [f32],
    right: &mut [f32],
) {
    let frames = left.len().min(right.len());
    match port {
        Some(port) if port.channels >= 2 => {
            left[..frames].copy_from_slice(&port.data[..frames]);
            right[..frames].copy_from_slice(&port.data[max..max + frames]);
        }
        Some(port) if port.channels == 1 => {
            left[..frames].copy_from_slice(&port.data[..frames]);
            right[..frames].copy_from_slice(&port.data[..frames]);
        }
        _ if is_effect => {}
        _ => {
            left.fill(0.0);
            right.fill(0.0);
        }
    }
}

fn transport_event(t: &Transport) -> TransportEvent {
    let mut flags = TransportFlags::HAS_TEMPO
        | TransportFlags::HAS_BEATS_TIMELINE
        | TransportFlags::HAS_SECONDS_TIMELINE
        | TransportFlags::HAS_TIME_SIGNATURE;
    if t.playing {
        flags |= TransportFlags::IS_PLAYING;
    }
    let looping = t.looping.unwrap_or_default();
    if t.looping.is_some() {
        flags |= TransportFlags::IS_LOOP_ACTIVE;
    }
    let beats_per_bar = t.beats_per_bar.max(1) as f64;
    let bar = (t.beats / beats_per_bar).floor();
    TransportEvent {
        header: EventHeader::new_core(0, EventFlags::empty()),
        flags,
        song_pos_beats: BeatTime::from_float(t.beats),
        song_pos_seconds: SecondsTime::from_float(t.seconds),
        tempo: t.bpm,
        tempo_inc: 0.0,
        loop_start_beats: BeatTime::from_float(looping.beats.0),
        loop_end_beats: BeatTime::from_float(looping.beats.1),
        loop_start_seconds: SecondsTime::from_float(looping.seconds.0),
        loop_end_seconds: SecondsTime::from_float(looping.seconds.1),
        bar_start: BeatTime::from_float(bar * beats_per_bar),
        bar_number: bar as i32,
        time_signature_numerator: t.beats_per_bar,
        time_signature_denominator: 4,
    }
}

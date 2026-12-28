//! Audio-thread state of one track (its source, effect chain, buffers and held notes) and of
//! the master bus.

use crate::Status;
use crate::delay::{self, History, Hold};
use crate::meter::{Meter, MeterState};
use crate::rest::Rest;
use crate::routing::{NoteId, SoundCable};
use crate::signal::SignalSource;
use host::{AudioProcessor, Key, PluginEvent, Tail, Transport};
use song::{Audibility, ParamTarget, Sidechain, SidechainTap, SignalGate, SlotId, TrackId};
use std::sync::Arc;
use std::sync::atomic::Ordering;

/// Effects per track; the vector is allocated with this capacity so inserts never allocate.
pub const MAX_EFFECTS: usize = 32;
/// Note and parameter events per track per block; further events are dropped and counted.
pub const TRACK_EVENTS: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Mix {
    pub gain: f32,
    pub pan: f32,
    /// Some of its sound gets through the mutes and solos (see [`song::Audibility`]).
    pub heard: bool,
}

impl Mix {
    pub fn new(track: &song::Track, heard: &Audibility) -> Self {
        let sends = track.sends.iter().map(|send| Some(send.track));
        Self {
            gain: track.volume_gain(),
            pan: track.pan.clamp(-1.0, 1.0),
            heard: ([track.output].into_iter().chain(sends)).any(|to| heard.sound(track.id, to)),
        }
    }

    /// Balance law: the centre keeps both channels at unity.
    fn channel_gains(&self) -> [f32; 2] {
        let left = 1.0 - self.pan.max(0.0);
        let right = 1.0 + self.pan.min(0.0);
        [self.gain * left, self.gain * right]
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct TrackEvent {
    /// Sample offset within the current block.
    pub time: u32,
    pub kind: TrackEventKind,
    /// Its place in the queue, set by `push_event`: events that sort alike keep that order.
    order: u32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum TrackEventKind {
    NoteOn {
        key: u8,
        velocity: f32,
        origin: NoteOrigin,
    },
    NoteOff {
        key: u8,
        origin: NoteOrigin,
    },
    /// Ends whatever holds `key`: sequenced notes at a stop, seek or loop wrap, or every live
    /// note.
    Release {
        key: u8,
    },
    Param {
        target: ParamTarget,
        value: f64,
    },
}

/// Where a note comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoteOrigin {
    /// The GUI or MIDI.
    Live,
    /// The sequencer.
    Sequenced(NoteId),
}

impl TrackEvent {
    pub fn new(time: u32, kind: TrackEventKind) -> Self {
        Self {
            time,
            kind,
            order: 0,
        }
    }

    /// On one sample, sequenced notes end before parameters move and before the next notes
    /// start. Live notes are played in the order they came, so a key pressed and let go within
    /// one block still ends.
    fn sort_key(&self) -> (u32, u8, u32) {
        let rank = match self.kind {
            TrackEventKind::NoteOff { .. } | TrackEventKind::Release { .. } => 0,
            TrackEventKind::NoteOn {
                origin: NoteOrigin::Live,
                ..
            } => 0,
            TrackEventKind::Param { .. } => 1,
            TrackEventKind::NoteOn { .. } => 2,
        };
        (self.time, rank, self.order)
    }
}

/// What a note event does to the plugin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NoteAction {
    Nothing,
    On,
    Off,
    /// The key still sounds from an earlier sequenced note: end it, then start the new one.
    Retrigger,
}

/// Who holds each key: the sequenced note sounding on it (by where it is drawn) and how many
/// live notes. A sequenced note on a key that an earlier one still holds ends that one, as a
/// MIDI keyboard would; the earlier note's own off then ends nothing.
pub(crate) struct HeldKeys {
    sequenced: [Option<NoteId>; 128],
    live: [u16; 128],
}

impl HeldKeys {
    fn new() -> Self {
        Self {
            sequenced: [None; 128],
            live: [0; 128],
        }
    }

    fn any(&self) -> bool {
        self.sequenced.iter().any(Option::is_some) || self.live.iter().any(|&n| n > 0)
    }

    fn apply(&mut self, kind: &TrackEventKind) -> NoteAction {
        match *kind {
            TrackEventKind::NoteOn { key, origin, .. } => match origin {
                NoteOrigin::Live => {
                    let count = &mut self.live[key as usize & 127];
                    *count = count.saturating_add(1);
                    NoteAction::On
                }
                NoteOrigin::Sequenced(note) => {
                    let holder = &mut self.sequenced[key as usize & 127];
                    let action = if holder.is_some() {
                        NoteAction::Retrigger
                    } else {
                        NoteAction::On
                    };
                    *holder = Some(note);
                    action
                }
            },
            TrackEventKind::NoteOff { key, origin } => match origin {
                NoteOrigin::Live => {
                    let count = &mut self.live[key as usize & 127];
                    if *count == 0 {
                        // Its on never came (a mute kept it back) or was released already.
                        return NoteAction::Nothing;
                    }
                    *count -= 1;
                    NoteAction::Off
                }
                NoteOrigin::Sequenced(note) => {
                    let holder = &mut self.sequenced[key as usize & 127];
                    if *holder == Some(note) {
                        *holder = None;
                        NoteAction::Off
                    } else {
                        // A later note on the key took it over.
                        NoteAction::Nothing
                    }
                }
            },
            TrackEventKind::Release { .. } => NoteAction::Off,
            TrackEventKind::Param { .. } => NoteAction::Nothing,
        }
    }
}

/// A plugin in the chain. `processor` is `None` when the plugin failed to load: a missing
/// instrument is silent and a missing effect passes audio through.
pub(crate) struct SlotRuntime {
    /// Identifies the main-thread `PluginInstance` this processor belongs to.
    pub key: u64,
    pub id: SlotId,
    pub processor: Option<AudioProcessor>,
    pub bypass: bool,
    /// What the plugin's sidechain input gets.
    pub sidechain: Option<Sidechain>,
    /// How late the sidechain hears its track, in frames, to match the plugin's input (see
    /// [`crate::latency`]).
    pub key_delay: usize,
    /// Holds the input back in front of an effect whose key is later than it.
    pub input_delay: Option<Box<Hold>>,
    /// Frames since the plugin last had input: audio for an effect, notes for an instrument.
    quiet_frames: u64,
    rest: Rest,
}

// Always boxed in `TrackRuntime`, so the variant sizes do not matter.
#[allow(clippy::large_enum_variant)]
pub(crate) enum SourceRuntime {
    None,
    Instrument(SlotRuntime),
    Signal {
        source: SignalSource,
        gate: SignalGate,
        open: bool,
    },
}

pub(crate) struct BlockContext<'a> {
    pub playing: bool,
    pub sample_rate: f64,
    pub transport: &'a Transport,
    /// Where process errors, dropped events and silenced blocks are counted.
    pub status: &'a Status,
    /// The track whose pre-chain audio is kept for the probe.
    pub probe: Option<TrackId>,
    /// The cables that carry sound between the tracks and to the master bus.
    pub cables: &'a [SoundCable],
}

pub(crate) struct TrackRuntime {
    pub id: TrackId,
    pub source: Box<SourceRuntime>,
    /// Boxed so the audio thread can insert and remove effects without allocating or freeing.
    #[allow(clippy::vec_box)]
    pub effects: Vec<Box<SlotRuntime>>,
    pub mix: Mix,
    pub meter: Arc<Meter>,
    meter_state: MeterState,
    left: Vec<f32>,
    right: Vec<f32>,
    /// The chain's output of the last while: for cables and sidechains that hear this track
    /// late (see [`crate::latency`]).
    history: History,
    /// Holds the track's own sound back when what other tracks bring in is later.
    pub source_delay: Option<Box<Hold>>,
    scratch: [Vec<f32>; 2],
    /// A delayed key for the plugin being run.
    key_buffer: [Vec<f32>; 2],
    /// The source's output before the effects, kept only while this track is probed.
    pre_chain: [Vec<f32>; 2],
    events: Vec<TrackEvent>,
    plugin_events: Vec<PluginEvent>,
    held: HeldKeys,
}

impl TrackRuntime {
    /// Allocates everything the track will need. Main thread only.
    #[allow(clippy::vec_box)]
    pub fn new(
        id: TrackId,
        source: Box<SourceRuntime>,
        mut effects: Vec<Box<SlotRuntime>>,
        mix: Mix,
        sample_rate: f64,
        max_block: usize,
    ) -> Self {
        effects.reserve(MAX_EFFECTS.saturating_sub(effects.len()));
        Self {
            id,
            source,
            effects,
            mix,
            meter: Arc::new(Meter::default()),
            meter_state: MeterState::new(sample_rate),
            left: vec![0.0; max_block],
            right: vec![0.0; max_block],
            history: History::new(delay::reach(sample_rate), max_block),
            source_delay: None,
            scratch: [vec![0.0; max_block], vec![0.0; max_block]],
            key_buffer: [vec![0.0; max_block], vec![0.0; max_block]],
            pre_chain: [vec![0.0; max_block], vec![0.0; max_block]],
            events: Vec::with_capacity(TRACK_EVENTS),
            plugin_events: Vec::with_capacity(TRACK_EVENTS),
            held: HeldKeys::new(),
        }
    }

    /// Queues an event for the next block. Returns false (and drops it) when full.
    pub fn push_event(&mut self, mut event: TrackEvent) -> bool {
        if self.events.len() < self.events.capacity() {
            event.order = self.events.len() as u32;
            self.events.push(event);
            true
        } else {
            false
        }
    }

    /// Ends every sequenced note at the start of the next block (stop, seek, loop, edits).
    /// A key whose note-off does not fit the event queue stays held, to be released later.
    pub fn release_sequenced_notes(&mut self) {
        self.release(false);
    }

    pub fn release_live_notes(&mut self) {
        self.release(true);
    }

    fn release(&mut self, live: bool) {
        for key in 0..128usize {
            let held = if live {
                self.held.live[key] > 0
            } else {
                self.held.sequenced[key].is_some()
            };
            if !held {
                continue;
            }
            let kind = TrackEventKind::Release { key: key as u8 };
            if self.push_event(TrackEvent::new(0, kind)) {
                if live {
                    self.held.live[key] = 0;
                } else {
                    self.held.sequenced[key] = None;
                }
            }
        }
    }

    pub fn slots_mut(&mut self) -> impl Iterator<Item = &mut SlotRuntime> {
        let instrument = match &mut *self.source {
            SourceRuntime::Instrument(slot) => Some(slot),
            _ => None,
        };
        instrument
            .into_iter()
            .chain(self.effects.iter_mut().map(|b| &mut **b))
    }

    pub fn stop_processing(&mut self) {
        for slot in self.slots_mut() {
            slot.stop_processing();
        }
    }

    /// Runs the source and effect chain for `frames` samples into the track buffers, consuming
    /// the queued events. What other tracks send here joins in front of the effects. Cables and
    /// sidechains hear the tracks in `rendered`, already rendered this block; any other track
    /// is silence to them.
    pub fn render(
        &mut self,
        frames: usize,
        context: &BlockContext,
        rendered: &[Box<TrackRuntime>],
    ) {
        let probed = context.probe == Some(self.id);
        let Self {
            id,
            source,
            effects,
            left,
            right,
            history,
            source_delay,
            scratch,
            key_buffer,
            pre_chain,
            events,
            plugin_events,
            held,
            ..
        } = self;
        let (left, right) = (&mut left[..frames], &mut right[..frames]);
        events.sort_unstable_by_key(TrackEvent::sort_key);

        match &mut **source {
            SourceRuntime::None => {
                left.fill(0.0);
                right.fill(0.0);
                for event in events.iter() {
                    held.apply(&event.kind);
                }
            }
            SourceRuntime::Instrument(slot) => {
                plugin_events.clear();
                for event in events.iter() {
                    let time = event.time;
                    let (key, velocity) = match event.kind {
                        TrackEventKind::NoteOn { key, velocity, .. } => (key, velocity),
                        TrackEventKind::NoteOff { key, .. }
                        | TrackEventKind::Release { key, .. } => (key, 0.0),
                        TrackEventKind::Param { target, value } => {
                            if target.slot == slot.id {
                                let param = PluginEvent::Param {
                                    time,
                                    param_id: target.param_id,
                                    value,
                                };
                                push_plugin_event(plugin_events, param, context);
                            }
                            continue;
                        }
                    };
                    let on = PluginEvent::NoteOn {
                        time,
                        key,
                        velocity,
                    };
                    let off = PluginEvent::NoteOff {
                        time,
                        key,
                        velocity: 0.0,
                    };
                    match held.apply(&event.kind) {
                        NoteAction::Nothing => {}
                        NoteAction::On => push_plugin_event(plugin_events, on, context),
                        NoteAction::Off => push_plugin_event(plugin_events, off, context),
                        NoteAction::Retrigger => {
                            push_plugin_event(plugin_events, off, context);
                            push_plugin_event(plugin_events, on, context);
                        }
                    }
                }
                let key = sidechain_key(rendered, slot, key_buffer, frames);
                // An instrument with an audio input hears silence, not the track's last block.
                left.fill(0.0);
                right.fill(0.0);
                slot.run(left, right, key, plugin_events, scratch, context, true);
            }
            SourceRuntime::Signal { source, gate, open } => {
                let mut cursor = 0;
                for event in events.iter() {
                    let at = (event.time as usize).min(frames);
                    if at > cursor {
                        let notes_held = held.any();
                        let segment = (&mut left[cursor..at], &mut right[cursor..at]);
                        generate(source, *gate, open, context.playing, notes_held, segment);
                        cursor = at;
                    }
                    held.apply(&event.kind);
                }
                let notes_held = held.any();
                let segment = (&mut left[cursor..], &mut right[cursor..]);
                generate(source, *gate, open, context.playing, notes_held, segment);
                // A WAV file may hold anything.
                silence_non_finite(left, right, context, None);
            }
        }

        if let Some(hold) = source_delay {
            hold.process(left, right);
        }
        for cable in context.cables.iter().filter(|c| c.to == Some(*id)) {
            if let Some(from) = rendered.iter().find(|t| t.id == cable.from) {
                from.feed(cable, left, right, scratch);
            }
        }

        if probed {
            let [pre_left, pre_right] = pre_chain;
            pre_left[..frames].copy_from_slice(left);
            pre_right[..frames].copy_from_slice(right);
        }

        for effect in effects.iter_mut() {
            plugin_events.clear();
            for event in events.iter() {
                if let TrackEventKind::Param { target, value } = event.kind
                    && target.slot == effect.id
                {
                    plugin_events.push(PluginEvent::Param {
                        time: event.time,
                        param_id: target.param_id,
                        value,
                    });
                }
            }
            if let Some(hold) = &mut effect.input_delay {
                hold.process(left, right);
            }
            let key = sidechain_key(rendered, effect, key_buffer, frames);
            effect.run(left, right, key, plugin_events, scratch, context, false);
        }
        events.clear();
        history.push(left, right);
    }

    /// The last block's source output (valid only while probed) and effect chain output.
    pub fn probe_buffers(&self, frames: usize) -> ([&[f32]; 2], [&[f32]; 2]) {
        let [pre_left, pre_right] = &self.pre_chain;
        (
            [&pre_left[..frames], &pre_right[..frames]],
            [&self.left[..frames], &self.right[..frames]],
        )
    }

    /// The longest tail any of the track's plugins still reports, if the track is heard
    /// (see [`SlotRuntime::remaining_tail`]).
    pub fn remaining_tail(&mut self) -> u64 {
        if !self.mix.heard {
            return 0;
        }
        self.slots_mut()
            .map(|slot| slot.remaining_tail())
            .max()
            .unwrap_or(0)
    }

    /// The gains of the fader, balance, mute and solo, per channel.
    fn fader_gains(&self) -> [f32; 2] {
        if self.mix.heard {
            self.mix.channel_gains()
        } else {
            [0.0, 0.0]
        }
    }

    /// Adds the track's last block, through its fader and `cable`, to `left` and `right`. The
    /// track's own buffers keep the sound before the fader and the delay, for sidechains.
    fn feed(
        &self,
        cable: &SoundCable,
        left: &mut [f32],
        right: &mut [f32],
        scratch: &mut [Vec<f32>; 2],
    ) {
        if cable.gain == 0.0 {
            return;
        }
        let frames = left.len();
        let gains = self.mix.channel_gains().map(|gain| gain * cable.gain);
        let block = [&self.left[..frames], &self.right[..frames]];
        let block = late(block, &self.history, cable.delay, scratch);
        for ((from, to), gain) in block.into_iter().zip([left, right]).zip(gains) {
            for (sample, out) in from.iter().zip(to) {
                *out += *sample * gain;
            }
        }
    }

    /// Meters the last block after the fader, as late as `output` takes it to the mix.
    pub fn update_meter(&mut self, output: &SoundCable, frames: usize) {
        let gains = self.fader_gains();
        let block = [&self.left[..frames], &self.right[..frames]];
        let [left, right] = late(block, &self.history, output.delay, &mut self.scratch);
        self.meter_state
            .update_scaled(&self.meter, left, right, gains);
    }
}

/// The last `block` that went into `history` as it was `delay` frames earlier, by way of
/// `scratch`.
fn late<'a>(
    block: [&'a [f32]; 2],
    history: &History,
    delay: usize,
    scratch: &'a mut [Vec<f32>; 2],
) -> [&'a [f32]; 2] {
    if delay == 0 {
        return block;
    }
    let frames = block[0].len();
    let [left, right] = scratch;
    let (left, right) = (&mut left[..frames], &mut right[..frames]);
    history.read(delay, left, right);
    [left, right]
}

fn silent(left: &[f32], right: &[f32]) -> bool {
    let mut samples = left.iter().chain(right);
    samples.all(|s| s.abs() <= host::SILENCE)
}

impl SlotRuntime {
    pub fn new(
        key: u64,
        id: SlotId,
        processor: Option<AudioProcessor>,
        bypass: bool,
        sidechain: Option<Sidechain>,
    ) -> Self {
        Self {
            key,
            id,
            processor,
            bypass,
            sidechain,
            key_delay: 0,
            input_delay: None,
            quiet_frames: u64::MAX,
            rest: Rest::new(key),
        }
    }

    /// How many more frames the plugin said it may sound for: its reported tail less the
    /// frames its input has been silent, or `u64::MAX` while it keeps the tail open. Zero
    /// when bypassed, since its output is not heard.
    pub fn remaining_tail(&self) -> u64 {
        match self.processor.as_ref().map(AudioProcessor::tail) {
            _ if self.bypass => 0,
            Some(Tail::Samples(samples)) => (samples as u64).saturating_sub(self.quiet_frames),
            Some(Tail::Open) => u64::MAX,
            Some(Tail::None) | None => 0,
        }
    }

    /// Processes one block in place, with `key` on the plugin's sidechain input.
    #[allow(clippy::too_many_arguments)]
    pub fn run(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        key: Option<Key>,
        events: &[PluginEvent],
        scratch: &mut [Vec<f32>; 2],
        context: &BlockContext,
        is_instrument: bool,
    ) {
        let Some(processor) = self.processor.as_mut() else {
            if is_instrument {
                left.fill(0.0);
                right.fill(0.0);
            }
            return;
        };
        let frames = left.len();
        let input = if is_instrument {
            events
                .iter()
                .any(|e| matches!(e, PluginEvent::NoteOn { .. } | PluginEvent::NoteOff { .. }))
        } else {
            !silent(left, right)
        };
        self.quiet_frames = if input {
            0
        } else {
            self.quiet_frames.saturating_add(frames as u64)
        };
        let tail_over = match processor.tail() {
            Tail::None => true,
            Tail::Samples(samples) => samples as u64 <= self.quiet_frames,
            Tail::Open => false,
        };
        let idle = !input && tail_over && events.is_empty() && key.is_none_or(|k| k.is_silent());
        if idle && processor.may_rest() && self.rest.skips(frames, context.sample_rate) {
            processor.skip(frames);
            context.status.rested_blocks.fetch_add(1, Ordering::Relaxed);
            if is_instrument || !self.bypass {
                left.fill(0.0);
                right.fill(0.0);
            }
            return;
        }
        let transport = Some(context.transport);
        let bypassed = self.bypass;
        let result = if bypassed {
            // Still processed, so automation and notes keep the plugin in step; output discarded.
            let [scratch_left, scratch_right] = scratch;
            let (scratch_left, scratch_right) =
                (&mut scratch_left[..frames], &mut scratch_right[..frames]);
            scratch_left.copy_from_slice(left);
            scratch_right.copy_from_slice(right);
            if is_instrument {
                left.fill(0.0);
                right.fill(0.0);
            }
            let result =
                processor.process_keyed(scratch_left, scratch_right, key, events, transport);
            let quiet = idle && silent(scratch_left, scratch_right);
            self.rest.heard(frames, context.sample_rate, quiet);
            result
        } else {
            let result = processor.process_keyed(left, right, key, events, transport);
            let quiet = idle && silent(left, right);
            self.rest.heard(frames, context.sample_rate, quiet);
            result
        };
        if result.is_err() {
            context
                .status
                .process_errors
                .fetch_add(1, Ordering::Relaxed);
            // A bypassed effect passes its input even when it fails.
            if !bypassed {
                left.fill(0.0);
                right.fill(0.0);
            }
        } else if !bypassed {
            silence_non_finite(left, right, context, Some(self.id));
        }
    }

    pub fn stop_processing(&mut self) {
        if let Some(processor) = &mut self.processor {
            processor.stop_processing();
        }
    }
}

impl SourceRuntime {
    pub fn stop_processing(&mut self) {
        if let SourceRuntime::Instrument(slot) = self {
            slot.stop_processing();
        }
    }
}

/// The master bus: an effect chain over the sum of the tracks, then the fader.
pub(crate) struct MasterRuntime {
    /// Boxed so the audio thread can insert and remove effects without allocating or freeing.
    #[allow(clippy::vec_box)]
    pub effects: Vec<Box<SlotRuntime>>,
    pub gain: f32,
    scratch: [Vec<f32>; 2],
    /// A delayed key for the effect being run.
    key_buffer: [Vec<f32>; 2],
}

impl MasterRuntime {
    /// Allocates everything the bus will need. Main thread only.
    pub fn new(max_block: usize) -> Self {
        Self {
            effects: Vec::with_capacity(MAX_EFFECTS),
            gain: 1.0,
            scratch: [vec![0.0; max_block], vec![0.0; max_block]],
            key_buffer: [vec![0.0; max_block], vec![0.0; max_block]],
        }
    }

    /// Mixes what `tracks`, rendered this block, send to the bus into `left` and `right`, runs
    /// the chain on it, then applies the fader. Sidechains hear the tracks too.
    pub fn process(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        context: &BlockContext,
        tracks: &[Box<TrackRuntime>],
    ) {
        let frames = left.len();
        left.fill(0.0);
        right.fill(0.0);
        for cable in context.cables.iter().filter(|c| c.to.is_none()) {
            if let Some(from) = tracks.iter().find(|t| t.id == cable.from) {
                from.feed(cable, left, right, &mut self.scratch);
            }
        }
        for effect in self.effects.iter_mut() {
            let key = sidechain_key(tracks, effect, &mut self.key_buffer, frames);
            effect.run(left, right, key, &[], &mut self.scratch, context, false);
        }
        if self.gain != 1.0 {
            for sample in left.iter_mut().chain(right.iter_mut()) {
                *sample *= self.gain;
            }
        }
    }

    pub fn slots_mut(&mut self) -> impl Iterator<Item = &mut SlotRuntime> {
        self.effects.iter_mut().map(|b| &mut **b)
    }

    /// The longest tail a master effect still reports.
    pub fn remaining_tail(&self) -> u64 {
        self.effects
            .iter()
            .map(|slot| slot.remaining_tail())
            .max()
            .unwrap_or(0)
    }
}

/// What `slot`'s sidechain hears: its track's last block after its effects, the slot's
/// [`key_delay`](SlotRuntime::key_delay) late (then copied to `buffer`), and through its
/// fader if it listens there. `None` (silence) when the track is not among `tracks`.
fn sidechain_key<'a>(
    tracks: &'a [Box<TrackRuntime>],
    slot: &SlotRuntime,
    buffer: &'a mut [Vec<f32>; 2],
    frames: usize,
) -> Option<Key<'a>> {
    let sidechain = slot.sidechain?;
    let track = tracks.iter().find(|t| t.id == sidechain.track)?;
    let key = if slot.key_delay == 0 {
        Key::new(&track.left[..frames], &track.right[..frames])
    } else {
        let [left, right] = buffer;
        let (left, right) = (&mut left[..frames], &mut right[..frames]);
        track.history.read(slot.key_delay, left, right);
        Key::new(left, right)
    };
    Some(match sidechain.tap {
        SidechainTap::PreFader => key,
        SidechainTap::PostFader => key.scaled(track.fader_gains()),
    })
}

/// Silences a block holding NaN or infinite samples, so they never reach the next plugin,
/// the meters or the mixer, and counts it against `slot` (`None`: the track's signal).
fn silence_non_finite(
    left: &mut [f32],
    right: &mut [f32],
    context: &BlockContext,
    slot: Option<SlotId>,
) {
    if left.iter().chain(right.iter()).all(|s| s.is_finite()) {
        return;
    }
    left.fill(0.0);
    right.fill(0.0);
    let status = context.status;
    status.invalid_output.fetch_add(1, Ordering::Relaxed);
    status
        .invalid_slot
        .store(slot.map_or(u32::MAX, |s| s.0), Ordering::Relaxed);
}

/// Adds an event for a plugin, or counts it as dropped when the list is full: a retriggered
/// key takes two events, so a full block can hold more than the list's capacity.
fn push_plugin_event(events: &mut Vec<PluginEvent>, event: PluginEvent, context: &BlockContext) {
    if events.len() < events.capacity() {
        events.push(event);
    } else {
        context
            .status
            .dropped_events
            .fetch_add(1, Ordering::Relaxed);
    }
}

fn generate(
    source: &mut SignalSource,
    gate: SignalGate,
    open: &mut bool,
    playing: bool,
    notes_held: bool,
    (left, right): (&mut [f32], &mut [f32]),
) {
    let should_sound = match gate {
        SignalGate::Always => true,
        SignalGate::Playing => playing,
        SignalGate::Notes => notes_held,
    };
    if should_sound && !*open {
        source.reset();
    }
    *open = should_sound;
    if should_sound {
        source.fill(left, right);
    } else {
        left.fill(0.0);
        right.fill(0.0);
    }
}

//! The audio-thread half of the engine.

use crate::command::{Chain, Command, Retired, SongMirror};
use crate::meter::{Meter, MeterState, ProbeFrame, write_probe, write_scope};
use crate::routing::{NOWHERE, NoteCable, NoteId, Routing};
use crate::track::{
    BlockContext, MasterRuntime, NoteOrigin, SlotRuntime, TrackEvent, TrackEventKind, TrackRuntime,
};
use crate::{MAX_TRACKS, Status};
use host::{Transport, TransportLoop};
use song::Timing;
use song::sequence::{self, Bounds, EventKind};
use std::sync::Arc;
use std::sync::atomic::Ordering;

/// Retired objects kept on the audio thread while the return queue is full.
const PENDING_RETIRE: usize = 256;

/// A live note sent with `report` (see [`EngineHandle::note_on_reported`]), as the engine
/// played it while the transport ran: for recording what is played into a pattern.
///
/// [`EngineHandle::note_on_reported`]: crate::EngineHandle::note_on_reported
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayedNote {
    pub track: song::TrackId,
    pub key: u8,
    /// `None` for a note off.
    pub velocity: Option<f32>,
    /// Where it sounded in the song the engine plays, in ticks: the start of the block it
    /// was played in.
    pub tick: f64,
    /// Ticks the transport had played since it started, across loops and jumps: a note's
    /// length is the difference between its on's and its off's.
    pub elapsed: f64,
}

/// Renders audio. Owned by the audio callback (or an offline loop); [`process`](Self::process)
/// never allocates, locks or blocks.
pub struct Engine {
    sample_rate: f64,
    max_block: usize,
    ramp_interval: u32,
    commands: rtrb::Consumer<Command>,
    retired: rtrb::Producer<Retired>,
    pending_retire: Vec<Retired>,
    song: Option<Box<SongMirror>>,
    // Boxed so adding or removing a track moves a pointer: the allocation is made and freed
    // on the main thread. In render order: every track after those it hears.
    #[allow(clippy::vec_box)]
    tracks: Vec<Box<TrackRuntime>>,
    /// `route[i]` is the index in `tracks` of `song.tracks[i]`.
    route: Vec<u16>,
    routing: Box<Routing>,
    master: MasterRuntime,
    playing: bool,
    position: u64,
    /// Where playback started or last jumped: notes drawn before it do not play.
    segment_start: u64,
    loop_enabled: bool,
    status: Arc<Status>,
    master_meter: Arc<Meter>,
    master_meter_state: MeterState,
    scope: rtrb::Producer<[f32; 2]>,
    probe: rtrb::Producer<ProbeFrame>,
    probed_track: Option<song::TrackId>,
    played: rtrb::Producer<PlayedNote>,
    /// Ticks played since the transport last started.
    elapsed_ticks: f64,
    scratch: [Vec<f32>; 2],
}

pub(crate) struct EngineParts {
    pub sample_rate: f64,
    pub max_block: usize,
    pub ramp_interval: u32,
    pub commands: rtrb::Consumer<Command>,
    pub retired: rtrb::Producer<Retired>,
    pub status: Arc<Status>,
    pub master_meter: Arc<Meter>,
    pub scope: rtrb::Producer<[f32; 2]>,
    pub probe: rtrb::Producer<ProbeFrame>,
    pub played: rtrb::Producer<PlayedNote>,
}

impl Engine {
    pub(crate) fn new(parts: EngineParts) -> Self {
        Self {
            sample_rate: parts.sample_rate,
            max_block: parts.max_block,
            ramp_interval: parts.ramp_interval,
            commands: parts.commands,
            retired: parts.retired,
            pending_retire: Vec::with_capacity(PENDING_RETIRE),
            song: None,
            tracks: Vec::with_capacity(MAX_TRACKS),
            route: Vec::with_capacity(MAX_TRACKS),
            routing: Box::default(),
            master: MasterRuntime::new(parts.max_block),
            playing: false,
            position: 0,
            segment_start: 0,
            loop_enabled: true,
            status: parts.status,
            master_meter: parts.master_meter,
            master_meter_state: MeterState::new(parts.sample_rate),
            scope: parts.scope,
            probe: parts.probe,
            probed_track: None,
            played: parts.played,
            elapsed_ticks: 0.0,
            scratch: [vec![0.0; parts.max_block], vec![0.0; parts.max_block]],
        }
    }

    /// Renders `left.len()` frames of the master bus (its effects and fader included) into
    /// `left` and `right`, applying any pending commands first. Blocks of any length are split
    /// internally.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.flush_retired();
        self.apply_commands();
        let frames = left.len().min(right.len());
        let mut done = 0;
        while done < frames {
            // At or past the end: a tempo change, a moved loop or a seek can leave the
            // playhead beyond it, and looping playback must still wrap.
            if let Some((start, end)) = self.loop_samples()
                && self.position >= end
            {
                self.jump_to(start);
            }
            let count = self.block_frames(frames - done);
            self.render_block(
                &mut left[done..done + count],
                &mut right[done..done + count],
            );
            done += count;
        }
        self.status.position.store(self.position, Ordering::Release);
        self.status.playing.store(self.playing, Ordering::Release);
        let elapsed = self.elapsed_ticks.to_bits();
        self.status.elapsed_ticks.store(elapsed, Ordering::Release);
        let tails = self.tracks.iter_mut().map(|t| t.remaining_tail());
        let tracks_tail = tails.max().unwrap_or(0);
        let tail = tracks_tail.max(self.master.remaining_tail());
        self.status.tail_frames.store(tail, Ordering::Release);
    }

    /// Like [`process`](Self::process) for an interleaved buffer with `channels` channels, as
    /// audio drivers provide. Mono gets the average of left and right; channels beyond the
    /// second are silent.
    pub fn process_interleaved(&mut self, output: &mut [f32], channels: usize) {
        let channels = channels.max(1);
        let frames = output.len() / channels;
        let mut done = 0;
        while done < frames {
            let count = (frames - done).min(self.max_block);
            let mut scratch = std::mem::take(&mut self.scratch);
            {
                let [left, right] = &mut scratch;
                self.process(&mut left[..count], &mut right[..count]);
                let chunk = &mut output[done * channels..(done + count) * channels];
                for (frame, (l, r)) in chunk
                    .chunks_exact_mut(channels)
                    .zip(left.iter().zip(right.iter()))
                {
                    match frame {
                        [mono] => *mono = 0.5 * (l + r),
                        [a, b, rest @ ..] => {
                            *a = *l;
                            *b = *r;
                            rest.fill(0.0);
                        }
                        [] => {}
                    }
                }
            }
            self.scratch = scratch;
            done += count;
        }
    }

    /// How many of `remaining` frames to render as one block: at most `max_block`, ending at
    /// the loop end and at a tempo change, so every block has a single tempo.
    fn block_frames(&self, remaining: usize) -> usize {
        let mut count = remaining.min(self.max_block);
        if let Some((_, end)) = self.loop_samples()
            && self.position < end
        {
            count = count.min((end - self.position) as usize);
        }
        if self.playing
            && let Some(mirror) = &self.song
            && let Some(change) = mirror
                .timing
                .next_change_sample(self.position, self.sample_rate)
        {
            count = count.min((change - self.position) as usize);
        }
        count
    }

    fn render_block(&mut self, left: &mut [f32], right: &mut [f32]) {
        let frames = left.len();
        let start = self.position;
        let looping = match (self.loop_samples(), self.song.as_deref()) {
            (Some(_), Some(mirror)) => mirror.song.loop_region,
            _ => None,
        };
        let bounds = Bounds {
            from: self.segment_start,
            looping,
        };
        let Self {
            tracks,
            route,
            routing,
            status,
            song,
            sample_rate,
            ramp_interval,
            playing,
            ..
        } = self;
        if *playing && let Some(mirror) = song {
            let range = start..start + frames as u64;
            let SongMirror { song, timing } = &**mirror;
            let (rate, ramp) = (*sample_rate, *ramp_interval);
            sequence::events_within(song, timing, rate, range, ramp, &bounds, |event| {
                let time = (event.time - start) as u32;
                let origin = NoteOrigin::Sequenced(NoteId {
                    track: song.tracks[event.track].id,
                    tick: event.note,
                });
                let kind = match event.kind {
                    EventKind::NoteOn { key, velocity } => TrackEventKind::NoteOn {
                        key,
                        velocity,
                        origin,
                    },
                    EventKind::NoteOff { key } => TrackEventKind::NoteOff { key, origin },
                    EventKind::Param { target, value } => TrackEventKind::Param { target, value },
                };
                let sent = TrackEvent::new(time, kind);
                route_event(tracks, route, status, event.track, sent);
                let cables = routing.notes.iter();
                for cable in cables.filter(|c| c.source as usize == event.track) {
                    send_note(tracks, cable, status, sent);
                }
            });
        }

        let transport = self.transport(start);
        let context = BlockContext {
            playing: self.playing,
            sample_rate: self.sample_rate,
            transport: &transport,
            status: &self.status,
            probe: self.probed_track,
            cables: &self.routing.sound,
        };
        for index in 0..self.tracks.len() {
            let (rendered, rest) = self.tracks.split_at_mut(index);
            let track = &mut rest[0];
            track.render(frames, &context, rendered);
            if self.probed_track == Some(track.id) {
                let (pre, post) = track.probe_buffers(frames);
                write_probe(&mut self.probe, pre, post);
            }
        }
        for output in self.routing.sound.iter().filter(|c| c.output) {
            if let Some(track) = self.tracks.iter_mut().find(|t| t.id == output.from) {
                track.update_meter(output, frames);
            }
        }
        self.master.process(left, right, &context, &self.tracks);
        self.master_meter_state
            .update(&self.master_meter, left, right);
        write_scope(&mut self.scope, left, right);
        if self.playing {
            self.position += frames as u64;
            if let Some(mirror) = &self.song {
                let ticks = |sample: u64| {
                    mirror
                        .timing
                        .samples_to_ticks(sample as f64, self.sample_rate)
                };
                self.elapsed_ticks += ticks(self.position) - ticks(start);
            }
        }
    }

    /// The transport plugins see for a block starting at `position`.
    fn transport(&self, position: u64) -> Transport {
        let rate = self.sample_rate;
        let constant = Timing::default();
        let (timing, region) = match self.song.as_deref() {
            Some(mirror) => (&mirror.timing, mirror.song.loop_region),
            None => (&constant, None),
        };
        let beats = |ticks: f64| ticks / timing.ticks_per_beat as f64;
        Transport {
            playing: self.playing,
            bpm: timing.bpm_at_sample(position, rate),
            beats: beats(timing.samples_to_ticks(position as f64, rate)),
            seconds: position as f64 / rate,
            beats_per_bar: timing.beats_per_bar as u16,
            looping: region.filter(|_| self.loop_enabled).map(|r| {
                let (start, end) = (r.start as f64, r.end as f64);
                TransportLoop {
                    beats: (beats(start), beats(end)),
                    seconds: (timing.ticks_to_seconds(start), timing.ticks_to_seconds(end)),
                }
            }),
        }
    }

    /// The active loop as sample positions, while playing.
    fn loop_samples(&self) -> Option<(u64, u64)> {
        if !self.playing || !self.loop_enabled {
            return None;
        }
        let SongMirror { song, timing } = self.song.as_deref()?;
        let region = song.loop_region?;
        if region.end <= region.start {
            return None;
        }
        let samples = timing.loop_samples(region.start, region.end, self.sample_rate);
        Some((samples.start, samples.end))
    }

    /// Reports a live note while the transport plays, where it sounds: at the playhead, or
    /// at the loop start if the playhead is about to wrap. A full ring drops it.
    fn report_played(&mut self, track: song::TrackId, key: u8, velocity: Option<f32>) {
        let Some(mirror) = self.song.as_deref().filter(|_| self.playing) else {
            return;
        };
        let position = match self.loop_samples() {
            Some((start, end)) if self.position >= end => start,
            _ => self.position,
        };
        let _ = self.played.push(PlayedNote {
            track,
            key,
            velocity,
            tick: mirror
                .timing
                .samples_to_ticks(position as f64, self.sample_rate),
            elapsed: self.elapsed_ticks,
        });
    }

    /// Moves the playhead, ending sequenced notes and chasing automation to the new spot.
    fn jump_to(&mut self, position: u64) {
        for track in self.tracks.iter_mut() {
            track.release_sequenced_notes();
        }
        self.position = position;
        self.segment_start = position;
        if self.playing {
            self.chase_automation();
        }
    }

    fn chase_automation(&mut self) {
        let Self {
            tracks,
            route,
            status,
            song,
            position,
            sample_rate,
            ..
        } = self;
        let Some(mirror) = song else { return };
        let tick = mirror
            .timing
            .samples_to_ticks(*position as f64, *sample_rate)
            .floor() as u64;
        sequence::automation_at(&mirror.song, tick, |track, target, value| {
            let event = TrackEvent::new(0, TrackEventKind::Param { target, value });
            route_event(tracks, route, status, track, event);
        });
    }

    fn apply_commands(&mut self) {
        while let Ok(command) = self.commands.pop() {
            match command {
                Command::SetSong { song, tempo_only } => {
                    // The playhead keeps its musical position across a tempo change.
                    let rate = self.sample_rate;
                    let (position, segment_start) = match &self.song {
                        Some(old) if old.timing != song.timing => (
                            retime(self.position, &old.timing, &song.timing, rate),
                            retime(self.segment_start, &old.timing, &song.timing, rate),
                        ),
                        _ => (self.position, self.segment_start),
                    };
                    if let Some(old) = self.song.replace(song) {
                        self.retire(Retired::Song(old));
                    }
                    self.reroute();
                    if tempo_only {
                        self.position = position;
                        self.segment_start = segment_start;
                    } else {
                        self.jump_to(position);
                    }
                }
                Command::AddTrack(track) => {
                    if self.tracks.len() < self.tracks.capacity() {
                        self.tracks.push(track);
                        self.reroute();
                    } else {
                        self.retire(Retired::Track(track));
                    }
                }
                Command::RemoveTrack(id) => {
                    if let Some(index) = self.tracks.iter().position(|t| t.id == id) {
                        let mut track = self.tracks.remove(index);
                        track.stop_processing();
                        self.retire(Retired::Track(track));
                        self.reroute();
                    }
                }
                Command::SetSource { track, mut source } => match self.track_mut(track) {
                    Some(runtime) => {
                        runtime.release_sequenced_notes();
                        runtime.release_live_notes();
                        std::mem::swap(&mut runtime.source, &mut source);
                        source.stop_processing();
                        self.retire(Retired::Source(source));
                    }
                    None => self.retire(Retired::Source(source)),
                },
                Command::InsertEffect { chain, index, slot } => match self.chain_mut(chain) {
                    Some(effects) if effects.len() < effects.capacity() => {
                        let index = index.min(effects.len());
                        effects.insert(index, slot);
                    }
                    _ => self.retire(Retired::Slot(slot)),
                },
                Command::RemoveEffect { chain, slot } => {
                    let removed = self.chain_mut(chain).and_then(|effects| {
                        let index = effects.iter().position(|s| s.id == slot)?;
                        Some(effects.remove(index))
                    });
                    if let Some(mut slot) = removed {
                        slot.stop_processing();
                        self.retire(Retired::Slot(slot));
                    }
                }
                Command::MoveEffect { chain, slot, index } => {
                    if let Some(effects) = self.chain_mut(chain)
                        && let Some(from) = effects.iter().position(|s| s.id == slot)
                    {
                        let moved = effects.remove(from);
                        let index = index.min(effects.len());
                        effects.insert(index, moved);
                    }
                }
                Command::TransferEffect { from, to, slot } => self.transfer_effect(from, to, slot),
                Command::SetMix { track, mix } => {
                    if let Some(runtime) = self.track_mut(track) {
                        runtime.mix = mix;
                    }
                }
                Command::SetMasterGain(gain) => self.master.gain = gain,
                Command::SetBypass { slot, bypass } => {
                    for runtime in self.slots_mut().filter(|s| s.id == slot) {
                        runtime.bypass = bypass;
                    }
                }
                Command::SetSidechain { slot, sidechain } => {
                    for runtime in self.slots_mut().filter(|s| s.id == slot) {
                        runtime.sidechain = sidechain;
                    }
                }
                Command::SetSourceDelay { track, mut hold } => {
                    if let Some(runtime) = self.track_mut(track) {
                        std::mem::swap(&mut runtime.source_delay, &mut hold);
                    }
                    if let Some(hold) = hold {
                        self.retire(Retired::Hold(hold));
                    }
                }
                Command::SetKeyDelay { key, frames } => {
                    for runtime in self.slots_mut().filter(|s| s.key == key) {
                        runtime.key_delay = frames;
                    }
                }
                Command::SetInputDelay { key, mut hold } => {
                    if let Some(runtime) = self.slots_mut().find(|s| s.key == key) {
                        std::mem::swap(&mut runtime.input_delay, &mut hold);
                    }
                    if let Some(hold) = hold {
                        self.retire(Retired::Hold(hold));
                    }
                }
                Command::SetRouting(routing) => self.set_routing(routing),
                Command::Play => {
                    if !self.playing {
                        self.playing = true;
                        self.elapsed_ticks = 0.0;
                        self.segment_start = self.position;
                        self.chase_automation();
                    }
                }
                Command::Stop => {
                    self.playing = false;
                    for track in self.tracks.iter_mut() {
                        track.release_sequenced_notes();
                    }
                }
                Command::Seek(position) => self.jump_to(position),
                Command::SetLoopEnabled(enabled) => self.loop_enabled = enabled,
                Command::ReplaceProcessor {
                    slot,
                    key,
                    mut processor,
                } => {
                    let runtime = self.slots_mut().find(|s| s.id == slot && s.key == key);
                    if let Some(runtime) = runtime {
                        std::mem::swap(&mut runtime.processor, &mut *processor);
                        if let Some(old) = processor.as_mut() {
                            old.stop_processing();
                        }
                    }
                    self.retire(Retired::Processor { key, processor });
                }
                Command::SetProbe(track) => self.probed_track = track,
                Command::Note {
                    track,
                    key,
                    velocity,
                    on,
                    report,
                } => {
                    if report {
                        self.report_played(track, key, on.then_some(velocity));
                    }
                    let origin = NoteOrigin::Live;
                    let kind = if on {
                        TrackEventKind::NoteOn {
                            key,
                            velocity,
                            origin,
                        }
                    } else {
                        TrackEventKind::NoteOff { key, origin }
                    };
                    let event = TrackEvent::new(0, kind);
                    let queued = self.track_mut(track).map(|t| t.push_event(event));
                    if queued == Some(false) {
                        self.status.dropped_events.fetch_add(1, Ordering::Relaxed);
                    }
                    for cable in self.routing.notes.iter().filter(|c| c.from == track) {
                        send_note(&mut self.tracks, cable, &self.status, event);
                    }
                }
                Command::AllNotesOff => {
                    for track in self.tracks.iter_mut() {
                        track.release_sequenced_notes();
                        track.release_live_notes();
                    }
                }
            }
        }
    }

    fn track_mut(&mut self, id: song::TrackId) -> Option<&mut TrackRuntime> {
        self.tracks
            .iter_mut()
            .find(|t| t.id == id)
            .map(|b| &mut **b)
    }

    /// The effects of a track or of the master bus.
    #[allow(clippy::vec_box)]
    fn chain_mut(&mut self, chain: Chain) -> Option<&mut Vec<Box<SlotRuntime>>> {
        match chain {
            Chain::Track(id) => self.track_mut(id).map(|t| &mut t.effects),
            Chain::Master => Some(&mut self.master.effects),
        }
    }

    /// Moves an effect to the end of another chain. Only the box moves, into room every chain
    /// was allocated with (the handle checked there is some): the plugin processes on, state,
    /// tail and all.
    fn transfer_effect(&mut self, from: Chain, to: Chain, slot: song::SlotId) {
        if !self
            .chain_mut(to)
            .is_some_and(|effects| effects.len() < effects.capacity())
        {
            return;
        }
        let moved = self.chain_mut(from).and_then(|effects| {
            let index = effects.iter().position(|s| s.id == slot)?;
            Some(effects.remove(index))
        });
        let Some(moved) = moved else { return };
        match self.chain_mut(to) {
            Some(effects) => effects.push(moved),
            // Checked above; never freed here.
            None => self.retire(Retired::Slot(moved)),
        }
    }

    /// Every plugin slot: the tracks' and the master bus's.
    fn slots_mut(&mut self) -> impl Iterator<Item = &mut SlotRuntime> {
        self.tracks
            .iter_mut()
            .flat_map(|t| t.slots_mut())
            .chain(self.master.slots_mut())
    }

    /// Takes new cables into use and sorts the tracks into their render order; tracks it
    /// leaves out follow, in their order. What a pulled cable was playing ends.
    fn set_routing(&mut self, mut routing: Box<Routing>) {
        std::mem::swap(&mut self.routing, &mut routing);
        let mut next = 0;
        for id in &self.routing.order {
            if let Some(found) = self.tracks[next..].iter().position(|t| t.id == *id) {
                self.tracks[next..=next + found].rotate_right(1);
                next += 1;
            }
        }
        for pulled in &routing.notes {
            if self.routing.has_notes(pulled) {
                continue;
            }
            if let Some(track) = self.track_mut(pulled.to) {
                track.release_sequenced_notes();
                track.release_live_notes();
            }
        }
        self.reroute();
        self.retire(Retired::Routing(routing));
    }

    /// Finds the places of the song's tracks, and of the note cables' ends, anew.
    fn reroute(&mut self) {
        self.route.clear();
        for cable in &mut self.routing.notes {
            let tracks = self.song.iter().flat_map(|mirror| &mirror.song.tracks);
            cable.source = place(tracks.map(|t| t.id), cable.from);
            cable.target = place(self.tracks.iter().map(|t| t.id), cable.to);
        }
        let Some(mirror) = &self.song else { return };
        for track in mirror.song.tracks.iter().take(self.route.capacity()) {
            let index = self.tracks.iter().position(|t| t.id == track.id);
            self.route.push(index.map_or(NOWHERE, |i| i as u16));
        }
    }

    /// Sends an object back to the main thread to be freed there. Never frees here: if both
    /// the queue and the overflow list are full, the object is leaked instead.
    fn retire(&mut self, item: Retired) {
        if let Err(rtrb::PushError::Full(item)) = self.retired.push(item) {
            if self.pending_retire.len() < self.pending_retire.capacity() {
                self.pending_retire.push(item);
            } else {
                std::mem::forget(item);
            }
        }
    }

    fn flush_retired(&mut self) {
        while let Some(item) = self.pending_retire.pop() {
            if let Err(rtrb::PushError::Full(item)) = self.retired.push(item) {
                self.pending_retire.push(item);
                break;
            }
        }
    }
}

/// The sample on the `new` tempo map for playhead `position` on the `old` one: the first
/// tick not yet played moves to its sample on the new map, so no event is skipped or
/// repeated while there is at least one sample per tick.
fn retime(position: u64, old: &Timing, new: &Timing, sample_rate: f64) -> u64 {
    let played = old.samples_to_ticks(position as f64 - 0.5, sample_rate);
    let sample = new
        .ticks_to_samples(played.ceil().max(0.0), sample_rate)
        .round();
    if played.is_finite() && sample.is_finite() {
        sample as u64
    } else {
        position
    }
}

/// Where `id` is among `tracks`, or [`NOWHERE`].
fn place(mut tracks: impl Iterator<Item = song::TrackId>, id: song::TrackId) -> u16 {
    let index = tracks.position(|track| track == id);
    index.map_or(NOWHERE, |index| index as u16)
}

/// Passes a note on through `cable`: when it is closed, only its end.
fn send_note(
    tracks: &mut [Box<TrackRuntime>],
    cable: &NoteCable,
    status: &Status,
    event: TrackEvent,
) {
    let passes = match event.kind {
        TrackEventKind::NoteOn { .. } => cable.open,
        TrackEventKind::NoteOff { .. } => true,
        TrackEventKind::Release { .. } | TrackEventKind::Param { .. } => false,
    };
    if passes
        && let Some(track) = tracks.get_mut(cable.target as usize)
        && !track.push_event(event)
    {
        status.dropped_events.fetch_add(1, Ordering::Relaxed);
    }
}

fn route_event(
    tracks: &mut [Box<TrackRuntime>],
    route: &[u16],
    status: &Status,
    song_track: usize,
    event: TrackEvent,
) {
    let Some(&index) = route.get(song_track) else {
        return;
    };
    if let Some(track) = tracks.get_mut(index as usize)
        && !track.push_event(event)
    {
        status.dropped_events.fetch_add(1, Ordering::Relaxed);
    }
}

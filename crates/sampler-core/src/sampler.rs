//! The real-time engine: notes in, stereo out. Nothing here allocates, locks or frees memory
//! once constructed; kits arrive through a [`KitMailbox`].

use std::cmp::Ordering;
use std::sync::Arc;

use crate::loader::LoadedKit;
use crate::mailbox::KitMailbox;
use crate::voice::{Block, Note, Voice};

/// Voices that may sound at once. A note beyond that fades out the oldest voice.
pub const POLYPHONY: usize = 32;
/// Room for as many voices again fading out after being stolen, so even a chord of
/// `POLYPHONY` notes at once steals with fades.
const VOICE_SLOTS: usize = 2 * POLYPHONY;

pub struct Sampler {
    host_rate: f32,
    kit: Arc<LoadedKit>,
    /// The kit replaced last, kept while voices that need it fade out.
    previous_kit: Option<Arc<LoadedKit>>,
    voices: [Option<Voice>; VOICE_SLOTS],
    next_order: u64,
    tune: f32,
    tempo: Option<f64>,
}

impl Sampler {
    pub fn new(host_rate: f32) -> Self {
        Self {
            host_rate,
            kit: Arc::new(LoadedKit::default()),
            previous_kit: None,
            voices: [None; VOICE_SLOTS],
            next_order: 0,
            tune: 0.0,
            tempo: None,
        }
    }

    pub fn set_sample_rate(&mut self, host_rate: f32) {
        self.host_rate = host_rate;
        self.reset();
    }

    /// Not for the audio thread: installs a kit at once, silencing every voice. Returns the kit
    /// it replaced, to drop.
    pub fn replace_kit(&mut self, kit: Arc<LoadedKit>) -> Arc<LoadedKit> {
        self.reset();
        self.previous_kit = None;
        std::mem::replace(&mut self.kit, kit)
    }

    pub fn kit(&self) -> &Arc<LoadedKit> {
        &self.kit
    }

    /// Picks up a kit sent through `mailbox` and hands back kits no voice needs any more. Call
    /// at the start of each block. Voices whose sample is in the new kit keep playing, and when
    /// the kit has the same zones they take on their zone's edits; the others fade out on the
    /// old kit.
    pub fn sync_kit(&mut self, mailbox: &KitMailbox) {
        if let Some(previous) = self.previous_kit.take() {
            if self.voices.iter().flatten().any(|v| v.on_previous_kit) {
                self.previous_kit = Some(previous);
                return;
            }
            self.retire(mailbox, previous);
            if self.previous_kit.is_some() {
                return;
            }
        }
        let Some(incoming) = mailbox.take() else {
            return;
        };
        if incoming.generation <= self.kit.generation {
            self.retire(mailbox, incoming);
            return;
        }
        let old = std::mem::replace(&mut self.kit, incoming);
        let same_zones = old.zones.len() == self.kit.zones.len();
        let mut old_needed = false;
        for voice in self.voices.iter_mut().flatten() {
            let playing = &old.samples[voice.sample];
            match self
                .kit
                .samples
                .iter()
                .position(|s| Arc::ptr_eq(s, playing))
            {
                Some(index) => {
                    voice.sample = index;
                    let edited = voice
                        .zone
                        .and_then(|zone| self.kit.zones.get(zone))
                        .filter(|zone| same_zones && zone.sample == Ok(index));
                    match edited {
                        Some(zone) => voice.update(&zone.zone, self.host_rate),
                        None => voice.zone = None,
                    }
                }
                None => {
                    voice.on_previous_kit = true;
                    voice.choke(self.host_rate);
                    old_needed = true;
                }
            }
        }
        if old_needed {
            self.previous_kit = Some(old);
        } else {
            self.retire(mailbox, old);
        }
    }

    /// Hands a kit back to be dropped off the audio thread, or keeps it as the previous kit
    /// until a later block when the mailbox has no room.
    fn retire(&mut self, mailbox: &KitMailbox, kit: Arc<LoadedKit>) {
        if let Err(kit) = mailbox.retire(kit) {
            self.previous_kit = Some(kit);
        }
    }

    /// Global tune in semitones.
    pub fn set_tune(&mut self, semitones: f32) {
        self.tune = semitones;
    }

    /// The song tempo for zones that follow it; `None` when the host has no transport.
    pub fn set_tempo(&mut self, bpm: Option<f64>) {
        self.tempo = bpm;
    }

    /// Starts every zone that answers. `velocity` is 0..1.
    pub fn note_on(&mut self, key: u8, velocity: f32) {
        let midi_velocity = (velocity * 127.0).round().clamp(1.0, 127.0) as u8;
        let Self {
            kit,
            voices,
            host_rate,
            next_order,
            ..
        } = self;
        let answering = || {
            kit.zones
                .iter()
                .enumerate()
                .filter(move |(_, z)| z.zone.answers(key, midi_velocity))
                .filter_map(|(index, z)| {
                    Some((index, z, *z.sample.as_ref().ok()?, kit.sample_of(index)?))
                })
        };
        // Choke first, so layers in one group do not cut each other.
        for (_, zone, _, _) in answering() {
            let group = zone.zone.choke;
            if group != 0 {
                for voice in voices.iter_mut().flatten() {
                    if voice.choke_group == group {
                        voice.choke(*host_rate);
                    }
                }
            }
        }
        for (zone_index, zone, sample_index, sample) in answering() {
            let note = Note {
                key,
                velocity,
                order: *next_order,
            };
            let voice = Voice::new(zone, zone_index, sample_index, sample, note, *host_rate);
            *next_order += 1;
            let slot = free_slot(voices, *host_rate);
            voices[slot] = Some(voice);
        }
    }

    pub fn note_off(&mut self, key: u8) {
        for voice in self.voices.iter_mut().flatten() {
            if voice.key == key && voice.held {
                voice.note_off();
            }
        }
    }

    /// Fades out every voice on `key` at once (a host's choke event).
    pub fn choke_key(&mut self, key: u8) {
        for voice in self.voices.iter_mut().flatten() {
            if voice.key == key {
                voice.choke(self.host_rate);
            }
        }
    }

    pub fn release_all(&mut self) {
        for voice in self.voices.iter_mut().flatten() {
            voice.note_off();
        }
    }

    /// Silences everything at once.
    pub fn reset(&mut self) {
        self.voices = [None; VOICE_SLOTS];
    }

    pub fn active_voices(&self) -> usize {
        self.voices.iter().flatten().count()
    }

    /// Writes the next block into both buffers.
    pub fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        left.fill(0.0);
        right.fill(0.0);
        let block = Block {
            tune: self.tune,
            tempo: self.tempo,
        };
        let Self {
            kit,
            previous_kit,
            voices,
            ..
        } = self;
        for slot in voices.iter_mut() {
            let Some(voice) = slot else { continue };
            let source = if voice.on_previous_kit {
                previous_kit.as_ref()
            } else {
                Some(&*kit)
            };
            match source.and_then(|k| k.samples.get(voice.sample)) {
                Some(sample) => voice.render(sample, &block, left, right),
                None => *slot = None,
            }
            if slot.is_some_and(|v| v.is_finished()) {
                *slot = None;
            }
        }
    }
}

/// A free voice slot, making room when needed: past the polyphony the oldest voice (an ending
/// one first) fades out. When every slot is taken, a voice already on its way out is cut: the
/// quietest, then the oldest. Only if none is ending does the oldest held voice go.
fn free_slot(voices: &mut [Option<Voice>; VOICE_SLOTS], host_rate: f32) -> usize {
    let sounding = voices.iter().flatten().filter(|v| !v.is_choked()).count();
    if sounding >= POLYPHONY
        && let Some(victim) = voices
            .iter_mut()
            .flatten()
            .filter(|v| !v.is_choked())
            .min_by_key(|v| (!v.is_ending(), v.order))
    {
        victim.choke(host_rate);
    }
    if let Some(free) = voices.iter().position(Option::is_none) {
        return free;
    }
    let victim = voices
        .iter()
        .enumerate()
        .filter_map(|(index, slot)| Some((index, slot.as_ref()?)))
        .min_by(|(_, a), (_, b)| match (a.is_ending(), b.is_ending()) {
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            (true, true) => a.level().total_cmp(&b.level()).then(a.order.cmp(&b.order)),
            (false, false) => a.order.cmp(&b.order),
        });
    victim.map_or(0, |(index, _)| index)
}

//! The synth: a few mouths behind a small note-and-render API.

use fx_core::one_pole::OnePole;
use fx_core::smoothing::Smoother;

use crate::patch::Patch;
use crate::text::Utterance;
use crate::timbre::Timbre;
use crate::voice::{Voice, VoiceContext};
use crate::word::Word;

pub const MAX_VOICES: usize = 6;
const SMOOTHING_MS: f32 = 10.0;
const BEND_SMOOTHING_MS: f32 = 5.0;
const DC_BLOCK_HZ: f32 = 15.0;
/// Below this (-140 dBFS) the output stage is at rest.
const RESIDUE: f32 = 1e-7;
/// Voices are mixed in stretches of this many samples.
const STRETCH: usize = 64;
/// The safety stage is transparent below this (-6 dBFS)...
pub const KNEE: f32 = 0.5;
/// ...and bends towards this ceiling (-0.3 dBFS).
pub const CEILING: f32 = 0.966;

pub struct Synth {
    sample_rate: f32,
    patch: Patch,
    timbre: Timbre,
    custom: Utterance,
    voices: Box<[Voice]>,
    dc_blocker: OnePole,
    level: Smoother,
    /// The pitch wheel, -1..1, and the bend it makes in semitones, smoothed.
    wheel: f32,
    bend: Smoother,
    /// Counts note-ons: voice age and random seeds.
    note_count: u64,
    /// After `new` or `reset` the next patch is applied without gliding.
    snap_next_patch: bool,
    quiet: bool,
}

impl Synth {
    /// Starts with the init patch. Create synths outside the audio thread.
    pub fn new(sample_rate: f32) -> Self {
        let patch = Patch::default();
        Self {
            sample_rate,
            patch,
            timbre: patch.timbre(),
            custom: Utterance::default(),
            voices: (0..MAX_VOICES).map(|_| Voice::new(sample_rate)).collect(),
            dc_blocker: OnePole::new(DC_BLOCK_HZ, sample_rate),
            level: Smoother::new(patch.output.level, sample_rate)
                .with_time(SMOOTHING_MS, sample_rate),
            wheel: 0.0,
            bend: Smoother::new(0.0, sample_rate).with_time(BEND_SMOOTHING_MS, sample_rate),
            note_count: 0,
            snap_next_patch: true,
            quiet: true,
        }
    }

    /// Silences everything at once.
    pub fn reset(&mut self) {
        self.voices.iter_mut().for_each(Voice::silence);
        self.dc_blocker.reset();
        self.wheel = 0.0;
        self.bend.snap(0.0);
        self.quiet = true;
        self.snap_next_patch = true;
    }

    /// The voice's colour follows the patch while it sounds; the word, its pace and its
    /// melody are those of the patch when the note began.
    pub fn set_patch(&mut self, patch: &Patch) {
        let patch = patch.sanitized();
        let snap = std::mem::take(&mut self.snap_next_patch);
        if patch != self.patch {
            self.timbre = patch.timbre();
        }
        self.patch = patch;
        self.level.set(patch.output.level, snap);
        self.bend.set_target(self.wheel * patch.pitch.bend_range);
    }

    /// What `Word::Custom` says.
    pub fn set_custom_word(&mut self, utterance: &Utterance) {
        self.custom = *utterance;
    }

    /// `amount` is -1..1 of the bend range.
    pub fn pitch_bend(&mut self, amount: f32) {
        self.wheel = if amount.is_nan() {
            0.0
        } else {
            amount.clamp(-1.0, 1.0)
        };
        self.bend
            .set_target(self.wheel * self.patch.pitch.bend_range);
    }

    /// Says the patch's word at `key`; middle C is the voice's own speaking pitch. `velocity`
    /// is 0..1; 0 releases the key like MIDI.
    pub fn note_on(&mut self, key: u8, velocity: f32) {
        if velocity.is_nan() || velocity <= 0.0 {
            self.note_off(key);
            return;
        }
        let utterance = match self.patch.speech.word {
            Word::Custom => self.custom,
            word => word.utterance(),
        };
        if utterance.is_empty() {
            return;
        }
        let key = key.min(127);
        let sample_rate = self.sample_rate;
        let solo = self.patch.output.solo;
        for voice in self.voices.iter_mut() {
            if solo || voice.key() == key {
                voice.cut(sample_rate);
            }
        }
        self.note_count = self.note_count.wrapping_add(1);
        let index = free_voice(&self.voices);
        let context = VoiceContext {
            patch: &self.patch,
            timbre: &self.timbre,
            sample_rate,
            bend: self.bend.value(),
        };
        self.voices[index].start(
            &context,
            key,
            velocity.min(1.0),
            &utterance,
            self.note_count,
        );
    }

    /// A held sound moves on; a word that is not held finishes by itself.
    pub fn note_off(&mut self, key: u8) {
        for voice in self.voices.iter_mut().filter(|v| v.key() == key) {
            voice.release();
        }
    }

    /// Cuts `key` short (a CLAP choke).
    pub fn choke(&mut self, key: u8) {
        let sample_rate = self.sample_rate;
        for voice in self.voices.iter_mut().filter(|v| v.key() == key) {
            voice.cut(sample_rate);
        }
    }

    pub fn release_all(&mut self) {
        self.voices.iter_mut().for_each(Voice::release);
    }

    pub fn active_voices(&self) -> usize {
        self.voices.iter().filter(|v| v.is_active()).count()
    }

    /// Whether nothing sounds.
    pub fn is_idle(&self) -> bool {
        self.active_voices() == 0 && self.quiet
    }

    /// Overwrites both buffers with the same signal: the voice is mono. Renders as many
    /// samples as the shorter one holds.
    pub fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let length = left.len().min(right.len());
        let mut start = 0;
        while start < length {
            let end = (start + STRETCH).min(length);
            self.render_stretch(&mut left[start..end]);
            right[start..end].copy_from_slice(&left[start..end]);
            start = end;
        }
    }

    fn render_stretch(&mut self, out: &mut [f32]) {
        out.fill(0.0);
        if self.is_idle() {
            for _ in 0..out.len() {
                self.bend.next();
            }
            self.level.snap(self.level.target());
            return;
        }
        let context = VoiceContext {
            patch: &self.patch,
            timbre: &self.timbre,
            sample_rate: self.sample_rate,
            bend: self.bend.value(),
        };
        for voice in self.voices.iter_mut().filter(|v| v.is_active()) {
            voice.render(&context, out);
        }
        let mut quiet = true;
        for sample in out.iter_mut() {
            self.bend.next();
            let silent = *sample == 0.0;
            let blocked = self.dc_blocker.highpass(*sample);
            if !silent || blocked.abs() > RESIDUE {
                quiet = false;
            }
            *sample = safety(self.level.next() * blocked);
        }
        if quiet {
            self.dc_blocker.reset();
            out.fill(0.0);
        }
        self.quiet = quiet;
    }
}

/// The voice a new note takes: a free one, else the oldest, which is cut off.
fn free_voice(voices: &[Voice]) -> usize {
    voices
        .iter()
        .position(|voice| !voice.is_active())
        .or_else(|| {
            let oldest = voices
                .iter()
                .enumerate()
                .min_by_key(|(_, voice)| voice.age());
            oldest.map(|(index, _)| index)
        })
        .unwrap_or(0)
}

/// The output's safety stage: transparent up to [`KNEE`], then bending smoothly towards
/// [`CEILING`], which it never reaches.
fn safety(x: f32) -> f32 {
    let over = x.abs() - KNEE;
    if over <= 0.0 {
        return x;
    }
    let room = CEILING - KNEE;
    (KNEE + room * (over / room).tanh()).copysign(x)
}

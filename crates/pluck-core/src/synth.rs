//! The synth: voices, sympathetic strings, the body and the output stage behind a small
//! note-and-render API.

use fx_core::one_pole::OnePole;
use fx_core::smoothing::Smoother;
use fx_core::tempo::sanitize_bpm;

use crate::body::BodyFilter;
use crate::excitation;
use crate::limits;
use crate::patch::Patch;
use crate::sympathetic::Sympathetic;
use crate::tremolo;
use crate::voice::{Voice, VoiceContext};
use crate::waveguide::StringShape;

pub const MAX_VOICES: usize = 16;
/// Pitch, damper, vibrato and tremolo are updated every this many samples; the strings glide
/// between updates sample by sample.
pub const CONTROL_BLOCK: usize = 16;
/// The lowest string frequency the delay lines hold (a little below MIDI 28 bent down an
/// octave).
pub const LOWEST_HZ: f32 = 20.0;
/// Knob moves and automation glide over this time.
const SMOOTHING_MS: f32 = 10.0;
const BEND_SMOOTHING_MS: f32 = 5.0;
/// The DC blocker's corner, below anything musical.
const DC_BLOCK_HZ: f32 = 5.0;
/// Below this (-140 dBFS) a silent stage's state is cleared rather than left to decay into
/// denormals.
const RESIDUE: f32 = 1e-7;
/// The safety stage is transparent below this (-6 dBFS)...
pub const KNEE: f32 = 0.5;
/// ...and bends towards this ceiling (-0.3 dBFS).
pub const CEILING: f32 = 0.966;

pub struct Synth {
    sample_rate: f32,
    patch: Patch,
    shape: StringShape,
    voices: Box<[Voice]>,
    /// Where strokes are rendered before they are queued.
    scratch: Box<[f32]>,
    sympathetic: Sympathetic,
    body: BodyFilter,
    dc_blockers: [OnePole; 2],
    level: Smoother,
    width: Smoother,
    body_amount: Smoother,
    sympathetic_amount: Smoother,
    /// The pitch wheel, -1..1, and the bend it makes in semitones, smoothed.
    wheel: f32,
    bend: Smoother,
    tempo_bpm: f32,
    pedal: bool,
    /// Counts note-ons: voice age and random seeds.
    note_count: u64,
    /// After `new` or `reset` the next patch is applied without gliding.
    snap_next_patch: bool,
    mix: [[f32; 2]; CONTROL_BLOCK],
    bridge: [f32; CONTROL_BLOCK],
    gains: [f32; CONTROL_BLOCK],
    /// Whether the body, the DC blockers and the output are at rest.
    quiet: bool,
}

impl Synth {
    /// Starts with the init patch. Allocates the strings and buffers: create synths outside the
    /// audio thread.
    pub fn new(sample_rate: f32) -> Self {
        let longest = sample_rate / LOWEST_HZ + 4.0;
        let longest_stroke = excitation::longest_stroke(sample_rate, longest);
        let queue = longest_stroke + (tremolo::MAX_LATE_SECONDS * sample_rate) as usize;
        let smoother =
            |value| Smoother::new(value, sample_rate).with_time(SMOOTHING_MS, sample_rate);
        let patch = Patch::default();
        let mut synth = Self {
            sample_rate,
            patch,
            shape: shape(&patch),
            voices: (0..MAX_VOICES)
                .map(|_| Voice::new(longest, queue))
                .collect(),
            scratch: vec![0.0; longest_stroke].into_boxed_slice(),
            sympathetic: Sympathetic::new(sample_rate),
            body: BodyFilter::new(sample_rate),
            dc_blockers: [OnePole::new(DC_BLOCK_HZ, sample_rate); 2],
            level: smoother(1.0),
            width: smoother(1.0),
            body_amount: smoother(0.0),
            sympathetic_amount: smoother(0.0),
            wheel: 0.0,
            bend: Smoother::new(0.0, sample_rate).with_time(BEND_SMOOTHING_MS, sample_rate),
            tempo_bpm: fx_core::tempo::DEFAULT_BPM,
            pedal: false,
            note_count: 0,
            snap_next_patch: true,
            mix: [[0.0; 2]; CONTROL_BLOCK],
            bridge: [0.0; CONTROL_BLOCK],
            gains: [0.0; CONTROL_BLOCK],
            quiet: true,
        };
        synth.set_patch(&patch);
        // The caller's first patch is applied at once too.
        synth.snap_next_patch = true;
        synth
    }

    /// Silences everything at once.
    pub fn reset(&mut self) {
        self.voices.iter_mut().for_each(Voice::deactivate);
        self.sympathetic.reset();
        self.body.reset();
        self.dc_blockers.iter_mut().for_each(OnePole::reset);
        self.pedal = false;
        self.wheel = 0.0;
        self.bend.snap(0.0);
        self.quiet = true;
        self.snap_next_patch = true;
    }

    /// Levels and amounts glide to the new patch. A new decay, damping or release time reaches
    /// ringing notes too; the excitation, stiffness and courses take effect from the next note.
    pub fn set_patch(&mut self, patch: &Patch) {
        let patch = patch.sanitized();
        let snap = std::mem::take(&mut self.snap_next_patch);
        self.patch = patch;
        self.shape = shape(&patch);
        self.level.set(patch.output.level, snap);
        self.width.set(patch.output.width, snap);
        self.body_amount.set(patch.body.amount, snap);
        self.sympathetic_amount.set(patch.sympathetic.amount, snap);
        self.body.set_body(patch.body.body);
        self.bend.set_target(self.wheel * patch.pitch.bend_range);
    }

    /// Host tempo for synced tremolo.
    pub fn set_tempo(&mut self, bpm: f32) {
        if bpm.is_finite() {
            self.tempo_bpm = limits::TEMPO_BPM.clamp(bpm);
        }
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

    /// `velocity` is 0..1; 0 releases the key like MIDI.
    pub fn note_on(&mut self, key: u8, velocity: f32) {
        if velocity.is_nan() || velocity <= 0.0 {
            self.note_off(key);
            return;
        }
        let velocity = velocity.min(1.0);
        let key = key.min(127);
        self.note_count = self.note_count.wrapping_add(1);
        let age = self.note_count;
        let bend = self.bend_factor();
        let context = VoiceContext {
            patch: &self.patch,
            shape: &self.shape,
            sample_rate: self.sample_rate,
            bend,
            tremolo_interval: tremolo_interval(&self.patch, self.tempo_bpm, self.sample_rate),
        };
        let scratch = &mut self.scratch;
        match allocate(&self.voices, key) {
            Allocation::Retrigger(index) => {
                self.voices[index].retrigger(&context, velocity, age, scratch)
            }
            Allocation::Fresh(index) => {
                self.voices[index].start(&context, key, velocity, age, scratch)
            }
            Allocation::Steal(index) => self.voices[index].steal(key, velocity, age),
        }
    }

    pub fn note_off(&mut self, key: u8) {
        for voice in self.voices.iter_mut() {
            if voice.is_held() && voice.key() == key {
                if self.pedal {
                    voice.sustain();
                } else {
                    voice.release();
                }
            }
        }
    }

    /// The sustain pedal (MIDI CC 64): while it is down, keys let go of keep sounding.
    pub fn sustain_pedal(&mut self, down: bool) {
        self.pedal = down;
        if !down {
            for voice in self.voices.iter_mut().filter(|v| v.is_sustained()) {
                voice.release();
            }
        }
    }

    /// Cuts `key` short (a CLAP choke): its voice fades out in a few milliseconds and is freed,
    /// damper or not.
    pub fn choke(&mut self, key: u8) {
        for voice in self.voices.iter_mut() {
            if voice.is_active() && voice.key() == key {
                voice.choke();
            }
        }
    }

    pub fn release_all(&mut self) {
        for voice in self.voices.iter_mut() {
            voice.release();
        }
    }

    pub fn active_voices(&self) -> usize {
        self.voices.iter().filter(|v| v.is_active()).count()
    }

    /// Whether nothing runs: no voice, the sympathetic strings idle and the output at rest.
    pub fn is_idle(&self) -> bool {
        self.active_voices() == 0 && self.sympathetic.is_idle() && self.quiet
    }

    /// Overwrites both buffers; renders as many samples as the shorter one holds.
    pub fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let length = left.len().min(right.len());
        let mut start = 0;
        while start < length {
            let end = (start + CONTROL_BLOCK).min(length);
            self.render_block(&mut left[start..end], &mut right[start..end]);
            start = end;
        }
    }

    fn render_block(&mut self, left: &mut [f32], right: &mut [f32]) {
        let samples = left.len();
        for _ in 0..samples {
            self.bend.next();
        }
        if self.is_idle() {
            left.fill(0.0);
            right.fill(0.0);
            for smoother in [
                &mut self.level,
                &mut self.width,
                &mut self.body_amount,
                &mut self.sympathetic_amount,
            ] {
                smoother.snap(smoother.target());
            }
            return;
        }
        let context = VoiceContext {
            patch: &self.patch,
            shape: &self.shape,
            sample_rate: self.sample_rate,
            bend: self.bend_factor(),
            tremolo_interval: tremolo_interval(&self.patch, self.tempo_bpm, self.sample_rate),
        };
        let mix = &mut self.mix[..samples];
        mix.fill([0.0; 2]);
        for voice in self.voices.iter_mut().filter(|v| v.is_active()) {
            voice.render(&context, mix, &mut self.scratch);
        }

        let (bridge, gains) = (&mut self.bridge[..samples], &mut self.gains[..samples]);
        for ((frame, bridge), gain) in mix.iter().zip(bridge.iter_mut()).zip(gains.iter_mut()) {
            *bridge = 0.5 * (frame[0] + frame[1]);
            *gain = self.sympathetic_amount.next();
        }
        self.sympathetic
            .process(&self.patch.sympathetic, bridge, gains, mix);

        let mut quiet = true;
        for (frame, (left, right)) in mix.iter().zip(left.iter_mut().zip(right.iter_mut())) {
            let amount = self.body_amount.next();
            let silent = frame[0] == 0.0 && frame[1] == 0.0;
            let body = if amount > 0.0 {
                self.body.process(*frame)
            } else {
                *frame
            };
            let mut out = [0.0f32; 2];
            for channel in 0..2 {
                let shaped = frame[channel] + amount * (body[channel] - frame[channel]);
                out[channel] = self.dc_blockers[channel].highpass(shaped);
                if !silent || out[channel].abs() > RESIDUE || body[channel].abs() > RESIDUE {
                    quiet = false;
                }
            }
            let width = self.width.next();
            let level = self.level.next();
            let mid = 0.5 * (out[0] + out[1]);
            let side = 0.5 * (out[0] - out[1]) * width;
            *left = safety(level * (mid + side));
            *right = safety(level * (mid - side));
        }
        if quiet || self.body_amount.value() == 0.0 {
            // Unheard: start from rest when it is next heard.
            self.body.reset();
        }
        if quiet {
            // Nothing in, nothing left: clear the filters before they decay into denormals.
            self.dc_blockers.iter_mut().for_each(OnePole::reset);
            left.fill(0.0);
            right.fill(0.0);
        }
        self.quiet = quiet;
    }

    fn bend_factor(&self) -> f32 {
        (self.bend.value() / 12.0).exp2()
    }
}

fn shape(patch: &Patch) -> StringShape {
    let pitch = &patch.pitch;
    StringShape {
        decay: patch.string.decay,
        damping: patch.string.damping,
        stiffness: patch.string.stiffness,
        release: patch.release.time,
        highest_bend: ((pitch.bend_range + pitch.vibrato_cents / 100.0) / 12.0).exp2(),
    }
}

/// The output's safety stage: transparent up to [`KNEE`], then bending smoothly towards
/// [`CEILING`], which it never reaches. Strings struck together add up at the attack; this
/// keeps such peaks from clipping without touching anything quieter.
fn safety(x: f32) -> f32 {
    let over = x.abs() - KNEE;
    if over <= 0.0 {
        return x;
    }
    let room = CEILING - KNEE;
    (KNEE + room * (over / room).tanh()).copysign(x)
}

/// Samples between tremolo strokes.
fn tremolo_interval(patch: &Patch, bpm: f32, sample_rate: f32) -> f64 {
    let tremolo = &patch.tremolo;
    let seconds = if tremolo.sync {
        tremolo.beats as f64 * 60.0 / sanitize_bpm(bpm) as f64
    } else {
        1.0 / tremolo.hz as f64
    };
    seconds * sample_rate as f64
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Allocation {
    Fresh(usize),
    Retrigger(usize),
    Steal(usize),
}

/// Which voice plays a new note:
/// 1. a voice already playing the key is struck again, so repeated notes ring on one string;
/// 2. otherwise a free voice starts;
/// 3. otherwise the quietest voice is stolen: it fades out in a few milliseconds and then
///    plays the new note. Voices already waiting to play a note are passed over, unless every
///    voice is, so a chord played into a full synth keeps all its notes.
fn allocate(voices: &[Voice], key: u8) -> Allocation {
    if let Some(index) = voices.iter().position(|v| v.is_active() && v.key() == key) {
        return Allocation::Retrigger(index);
    }
    if let Some(index) = voices.iter().position(|v| !v.is_active()) {
        return Allocation::Fresh(index);
    }
    let quietest = |pending: bool| {
        voices
            .iter()
            .enumerate()
            .filter(|(_, v)| v.is_pending() == pending)
            .min_by(|(_, a), (_, b)| {
                a.loudness()
                    .total_cmp(&b.loudness())
                    .then(a.age().cmp(&b.age()))
            })
            .map(|(index, _)| index)
    };
    Allocation::Steal(quietest(false).or_else(|| quietest(true)).unwrap_or(0))
}

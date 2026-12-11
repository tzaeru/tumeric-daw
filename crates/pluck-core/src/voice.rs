//! A voice: one note on a course of up to three strings, with its strokes, damper, tremolo
//! picking and vibrato.

use fx_core::tremolo::pan_gains;

use crate::excitation::{self, Queue, Stroke};
use crate::limits::MAX_COURSES;
use crate::patch::Patch;
use crate::tremolo::{self, Clock};
use crate::vibrato::Vibrato;
use crate::waveguide::{StringShape, StringTuning, Waveguide};

/// The damper engages or lets go over this time.
const DAMPER_SECONDS: f32 = 0.008;
/// A tremolo stroke lands on a string that is still ringing: the plectrum stops some of it
/// first, so the stroke finds the string this much quieter (see [`pick_mute`]).
const PICK_MUTE: f32 = 0.7;
/// The mute fades in and out over this time, or a period if that is shorter.
const PICK_RAMP_SECONDS: f32 = 0.001;
/// The mute's whole window must fit in this share of the time between strokes; at faster
/// strokes on long periods there is no mute.
const PICK_ROOM: f32 = 0.85;
/// A stolen or choked voice fades out over this time.
pub const FADE_SECONDS: f32 = 0.004;
/// A voice whose strokes are done ends once its level, DC aside, stays below this (-94 dBFS).
pub const SILENT: f32 = 2e-5;
/// The loudness follower ignores what is below this, a DC offset for one.
const DC_TRACK_HZ: f32 = 5.0;

/// What the voices share for one control block.
pub struct VoiceContext<'a> {
    pub patch: &'a Patch,
    pub shape: &'a StringShape,
    pub sample_rate: f32,
    /// The pitch bend as a frequency factor.
    pub bend: f32,
    /// Samples between tremolo strokes.
    pub tremolo_interval: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Free,
    Held,
    /// Let go while the sustain pedal is down.
    Sustained,
    Released,
}

#[derive(Clone, Copy, Debug)]
struct NoteOn {
    key: u8,
    velocity: f32,
    age: u64,
    /// What happened to its key while the old note faded out.
    phase: Phase,
}

pub struct Voice {
    strings: [Waveguide; MAX_COURSES],
    pans: [[f32; 2]; MAX_COURSES],
    courses: usize,
    /// Each string's share of a stroke.
    string_gain: f32,
    queue: Queue,
    phase: Phase,
    key: u8,
    velocity: f32,
    age: u64,
    frequency: f32,
    /// 0 ringing .. 1 damped.
    damper: f32,
    /// Which way a down-stroke goes, ±1: chosen at random for every note, so that a chord's
    /// strings do not all start in step; up-strokes go the other way.
    polarity: f32,
    tremolo: Clock,
    vibrato: Vibrato,
    /// The bend and shape the strings are tuned to.
    bend: f32,
    shape: StringShape,
    /// A peak level that falls 6 dB a period, DC aside: how loud the voice is now.
    loudness: f32,
    /// What DC the output carries, per channel, for the loudness follower to leave out.
    dc: [f32; 2],
    /// 1, or falling while the voice is stolen or choked.
    fade: f32,
    stolen_by: Option<NoteOn>,
    /// Fading out to free the voice.
    choked: bool,
    strokes: u32,
}

impl Voice {
    /// Strings for periods up to `longest` samples and strokes up to `longest_stroke`.
    /// Allocates.
    pub fn new(longest: f32, longest_stroke: usize) -> Self {
        Self {
            strings: std::array::from_fn(|_| Waveguide::new(longest)),
            pans: [[1.0; 2]; MAX_COURSES],
            courses: 1,
            string_gain: 1.0,
            queue: Queue::new(longest_stroke),
            phase: Phase::Free,
            key: 0,
            velocity: 0.0,
            age: 0,
            frequency: 440.0,
            damper: 0.0,
            polarity: 1.0,
            tremolo: Clock::new(1),
            vibrato: Vibrato::default(),
            bend: 1.0,
            shape: StringShape {
                decay: 1.0,
                damping: 0.0,
                stiffness: 0.0,
                release: 1.0,
                highest_bend: 1.0,
            },
            loudness: 0.0,
            dc: [0.0; 2],
            fade: 1.0,
            stolen_by: None,
            choked: false,
            strokes: 0,
        }
    }

    pub fn is_active(&self) -> bool {
        self.phase != Phase::Free
    }

    /// The key it plays, or is about to play when stolen.
    pub fn key(&self) -> u8 {
        self.stolen_by.map_or(self.key, |note| note.key)
    }

    pub fn age(&self) -> u64 {
        self.stolen_by.map_or(self.age, |note| note.age)
    }

    pub fn loudness(&self) -> f32 {
        self.loudness * self.fade
    }

    /// Whether a new note is waiting for it to fade out.
    pub fn is_pending(&self) -> bool {
        self.stolen_by.is_some()
    }

    pub fn deactivate(&mut self) {
        self.phase = Phase::Free;
        self.stolen_by = None;
        self.choked = false;
        self.fade = 1.0;
        self.loudness = 0.0;
        self.queue.clear();
    }

    /// Fades out over [`FADE_SECONDS`] and frees the voice, whatever the damper or Let ring
    /// would do; a note waiting for the voice is dropped.
    pub fn choke(&mut self) {
        self.stolen_by = None;
        self.choked = true;
    }

    /// Starts `key` on silent strings.
    pub fn start(
        &mut self,
        context: &VoiceContext,
        key: u8,
        velocity: f32,
        age: u64,
        scratch: &mut [f32],
    ) {
        let patch = context.patch;
        let string = &patch.string;
        self.key = key;
        self.velocity = velocity;
        self.age = age;
        self.frequency = crate::key_hz(key as f32);
        self.courses = string.courses.clamp(1, MAX_COURSES);
        // Between the strings' coherent sum at the stroke (1/n) and their power sum once they
        // drift apart (1/√n).
        self.string_gain = (self.courses as f32).powf(-0.75);
        let offsets = course_offsets(self.courses, string.detune);
        let positions = course_pans(self.courses, string.spread);
        // The strings of a course, a few cents apart, share one stiffness design.
        let mut stiffness = None;
        for i in 0..self.courses {
            let frequency = self.frequency * (offsets[i] / 1200.0).exp2();
            let longest = self.strings[i].longest();
            let tuning = StringTuning::with_stiffness(
                frequency,
                context.shape,
                context.sample_rate,
                longest,
                stiffness,
            );
            stiffness = Some(tuning.dispersion);
            self.strings[i].start(&tuning, context.bend);
            self.pans[i] = pan_gains(positions[i]);
        }
        self.bend = context.bend;
        self.shape = *context.shape;
        self.queue.clear();
        self.phase = Phase::Held;
        self.damper = 0.0;
        self.fade = 1.0;
        self.stolen_by = None;
        self.choked = false;
        self.loudness = 0.0;
        self.dc = [0.0; 2];
        self.strokes = 0;
        self.polarity = if seed(age, 0) & 0x100 == 0 { 1.0 } else { -1.0 };
        self.tremolo = Clock::new(seed(age, 0x7E3));
        self.restart_tremolo(context);
        self.vibrato.restart();
        self.stroke(context, 0, false, 1.0, scratch);
    }

    /// Plays its key again: the strings are struck again as they ring, without a restart.
    pub fn retrigger(
        &mut self,
        context: &VoiceContext,
        velocity: f32,
        age: u64,
        scratch: &mut [f32],
    ) {
        if let Some(note) = &mut self.stolen_by {
            note.velocity = velocity;
            note.age = age;
            note.phase = Phase::Held;
            return;
        }
        self.velocity = velocity;
        self.age = age;
        self.phase = Phase::Held;
        self.choked = false;
        self.fade = 1.0;
        self.restart_tremolo(context);
        self.stroke(context, 0, false, 1.0, scratch);
    }

    fn restart_tremolo(&mut self, context: &VoiceContext) {
        let tremolo = &context.patch.tremolo;
        self.tremolo.restart(
            context.tremolo_interval,
            tremolo.humanize,
            context.sample_rate,
        );
    }

    /// Fades out quickly, then plays `key`.
    pub fn steal(&mut self, key: u8, velocity: f32, age: u64) {
        self.stolen_by = Some(NoteOn {
            key,
            velocity,
            age,
            phase: Phase::Held,
        });
    }

    /// The phase that note-offs and the pedal act on: the waiting note's while stolen.
    fn key_phase(&mut self) -> &mut Phase {
        match &mut self.stolen_by {
            Some(note) => &mut note.phase,
            None => &mut self.phase,
        }
    }

    /// The key went up: the damper mutes the strings, unless they are left to ring.
    pub fn release(&mut self) {
        let phase = self.key_phase();
        if matches!(*phase, Phase::Held | Phase::Sustained) {
            *phase = Phase::Released;
        }
    }

    /// The key went up while the sustain pedal is down.
    pub fn sustain(&mut self) {
        let phase = self.key_phase();
        if *phase == Phase::Held {
            *phase = Phase::Sustained;
        }
    }

    /// Whether its key is down (or, while stolen, the new note's).
    pub fn is_held(&self) -> bool {
        self.stolen_by.map_or(self.phase, |note| note.phase) == Phase::Held
    }

    pub fn is_sustained(&self) -> bool {
        self.stolen_by.map_or(self.phase, |note| note.phase) == Phase::Sustained
    }

    /// Adds one control block to `out`.
    pub fn render(&mut self, context: &VoiceContext, out: &mut [[f32; 2]], scratch: &mut [f32]) {
        if self.fade <= 0.0
            && !self.choked
            && let Some(note) = self.stolen_by.take()
        {
            self.start(context, note.key, note.velocity, note.age, scratch);
            self.phase = note.phase;
        }
        let patch = context.patch;
        let samples = out.len();
        let sample_rate = context.sample_rate;
        if *context.shape != self.shape {
            for string in &mut self.strings[..self.courses] {
                string.reshape(context.shape, sample_rate, context.bend);
            }
            self.shape = *context.shape;
            self.bend = context.bend;
        }
        if context.bend != self.bend {
            for string in &mut self.strings[..self.courses] {
                string.set_bend(context.bend);
            }
            self.bend = context.bend;
        }
        let damped = self.phase == Phase::Released && !patch.release.let_ring;
        let target = if damped { 1.0 } else { 0.0 };
        let step = samples as f32 / (DAMPER_SECONDS * sample_rate);
        self.damper += (target - self.damper).clamp(-step, step);
        let seconds = samples as f32 / sample_rate;
        let pitch = &patch.pitch;
        let vibrato = self.vibrato.advance(
            pitch.vibrato_cents,
            pitch.vibrato_hz,
            pitch.vibrato_delay,
            seconds,
        );
        for string in &mut self.strings[..self.courses] {
            string.glide_to(self.damper, vibrato, samples);
        }
        let picking = self.phase == Phase::Held
            && patch.tremolo.enabled
            && self.stolen_by.is_none()
            && !self.choked;
        // Samples from the block's start to the next stroke, and to the one after it if the
        // next lands in this block.
        let (mut next, mut after) = (f64::INFINITY, f64::INFINITY);
        if picking {
            next = self.tremolo.until_next();
            self.tremolo_strokes(context, samples, scratch);
            after = self.tremolo.until_next() + samples as f64;
        }
        let period = sample_rate / self.frequency;
        let ramp = (PICK_RAMP_SECONDS * sample_rate).min(period);
        let window = period + ramp;
        let mute_fits = picking && window < PICK_ROOM * context.tremolo_interval as f32;

        let fade_step = if self.stolen_by.is_some() || self.choked {
            1.0 / (FADE_SECONDS * sample_rate)
        } else {
            0.0
        };
        let dc_follow = 1.0 - (-std::f32::consts::TAU * DC_TRACK_HZ / sample_rate).exp();
        let mut peak = 0.0f32;
        for (i, frame) in out.iter_mut().enumerate() {
            let to_stroke = if (i as f64) < next { next } else { after } - i as f64;
            let mute = if mute_fits {
                pick_mute(to_stroke as f32, period, ramp)
            } else {
                1.0
            };
            let input = self.queue.pop() * self.string_gain;
            let (mut left, mut right) = (0.0, 0.0);
            for (string, pan) in self.strings[..self.courses].iter_mut().zip(&self.pans) {
                let y = string.process(input, mute);
                left += pan[0] * y;
                right += pan[1] * y;
            }
            self.fade = (self.fade - fade_step).max(0.0);
            frame[0] += self.fade * left;
            frame[1] += self.fade * right;
            self.dc[0] += dc_follow * (left - self.dc[0]);
            self.dc[1] += dc_follow * (right - self.dc[1]);
            peak = peak
                .max((left - self.dc[0]).abs())
                .max((right - self.dc[1]).abs());
        }
        self.loudness = peak.max(self.loudness * 0.5f32.powf(samples as f32 / period));

        let faded_out = self.choked && self.fade <= 0.0;
        let quiet = self.queue.is_empty() && self.loudness < SILENT;
        let restruck = self.phase == Phase::Held && patch.tremolo.enabled;
        if faded_out || (quiet && !restruck && self.stolen_by.is_none()) {
            self.deactivate();
        }
    }

    /// Queues the tremolo strokes due in the next `samples`.
    fn tremolo_strokes(&mut self, context: &VoiceContext, samples: usize, scratch: &mut [f32]) {
        let tremolo = &context.patch.tremolo;
        let mut due = [None; 8];
        let mut count = 0;
        self.tremolo.advance(
            samples,
            context.tremolo_interval,
            tremolo.humanize,
            context.sample_rate,
            |stroke| {
                if count < due.len() {
                    due[count] = Some(stroke);
                    count += 1;
                }
            },
        );
        for stroke in due.into_iter().flatten() {
            self.stroke(context, stroke.offset, stroke.up, stroke.level, scratch);
        }
    }

    fn stroke(
        &mut self,
        context: &VoiceContext,
        offset: usize,
        up: bool,
        level: f32,
        scratch: &mut [f32],
    ) {
        self.strokes = self.strokes.wrapping_add(1);
        let (brightness, up_level) = if up {
            (tremolo::UP_BRIGHTNESS, tremolo::UP_LEVEL)
        } else {
            (1.0, 1.0)
        };
        let seed = seed(self.age, self.strokes);
        let direction = if up { -self.polarity } else { self.polarity };
        let stroke = Stroke {
            velocity: self.velocity,
            brightness,
            level: direction * level * up_level,
            seed,
        };
        let rendered = excitation::render(
            &context.patch.excitation,
            &stroke,
            self.frequency,
            context.sample_rate,
            scratch,
        );
        self.queue
            .add(offset, &scratch[..rendered.length], rendered.scale);
    }
}

/// The loop gain factor of the plectrum's mute, `to_stroke` samples before a stroke lands.
///
/// Every point of the string passes the gain once a period. The mute falls over `ramp`
/// samples, holds, and rises over `ramp` samples just before the stroke, the rise mirroring
/// the fall so that a point passing during the fall passes again during the rise: whichever
/// way, each point is scaled by exactly [`PICK_MUTE`] once, and the gain never steps. The
/// window is a period and a ramp long and ends as the stroke lands.
fn pick_mute(to_stroke: f32, period: f32, ramp: f32) -> f32 {
    let falling = to_stroke - period;
    let exponent = if to_stroke <= 0.0 || falling >= ramp {
        0.0
    } else if falling > 0.0 {
        (ramp - falling) / ramp
    } else if to_stroke > ramp {
        1.0
    } else {
        to_stroke / ramp
    };
    if exponent == 0.0 {
        1.0
    } else {
        PICK_MUTE.powf(exponent)
    }
}

/// Each string's tuning in cents, `detune` apart: one in tune, two either side, three both
/// sides and in tune.
fn course_offsets(courses: usize, detune: f32) -> [f32; MAX_COURSES] {
    match courses {
        1 => [0.0; 3],
        2 => [-0.5 * detune, 0.5 * detune, 0.0],
        _ => [-detune, 0.0, detune],
    }
}

/// Pan positions of a course's strings: both sides, and the middle for a third.
fn course_pans(courses: usize, spread: f32) -> [f32; MAX_COURSES] {
    match courses {
        1 => [0.0; 3],
        2 => [-spread, spread, 0.0],
        _ => [-spread, 0.0, spread],
    }
}

/// A different random sequence for every stroke of every note.
fn seed(age: u64, stroke: u32) -> u32 {
    let mixed = age
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add((stroke as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9));
    (mixed >> 32) as u32 | 1
}

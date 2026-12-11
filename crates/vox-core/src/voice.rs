//! One mouth saying one word: a performer reading the score, and the folds, the tract and the
//! narrowing it plays.

use std::f32::consts::TAU;

use fx_core::one_pole::OnePole;
use fx_core::rng::Rng;

use crate::glottis::{Folds, Glottis};
use crate::key_hz;
use crate::limits;
use crate::patch::Patch;
use crate::performer::{Frame, Performer};
use crate::score::Score;
use crate::text::Utterance;
use crate::timbre::{SPEAKING_PITCH, Timbre};
use crate::tract::{Narrowing, Tract};

/// Pitch, shape and levels are updated every this many samples; levels ramp in between.
pub const CONTROL: usize = 16;
/// The tract rings on for this long after the last sound.
const TAIL_SECONDS: f32 = 0.06;
/// A voice cut short fades over this long.
const CUT_SECONDS: f32 = 0.008;
/// The fade in of a vibrato after its delay.
const VIBRATO_FADE_SECONDS: f32 = 0.25;
/// The level of the cascade's output, which peaks well above its input at the formants.
const TRACT_GAIN: f32 = 0.17;
/// Noise levels relative to the voice: an h, the air in a breathy voice, a whisper, a hiss.
const BREATH_GAIN: f32 = 0.45;
const BREATHY_GAIN: f32 = 0.5;
const WHISPER_GAIN: f32 = 0.35;
const HISS_GAIN: f32 = 0.28;
/// Breath is also heard directly, not only through the tract: a little of its noise above
/// this frequency goes straight out, the air of an h or a whisper.
const AIR_GAIN: f32 = 0.02;
const AIR_FROM_HZ: f32 = 2500.0;
/// The level of breath that does not pulse with the folds: the mean of the pulsing kind.
const STEADY_BREATH: f32 = 0.55;
/// Breath is a whisper from here up: the folds stop.
const WHISPER_FROM: f32 = 0.8;
/// The slow drift of a steady voice, in semitones per component.
const FLUTTER: f32 = 0.07;
const FLUTTER_HZ: [f32; 3] = [12.7, 7.1, 4.7];

/// What every voice needs from the synth for one stretch of samples.
pub struct VoiceContext<'a> {
    pub patch: &'a Patch,
    pub timbre: &'a Timbre,
    pub sample_rate: f32,
    /// The pitch wheel in semitones.
    pub bend: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Idle,
    Speaking,
    /// The word is over; the tract rings out for this many samples.
    Ringing(usize),
}

/// A level that moves to its target over one control period.
#[derive(Clone, Copy, Debug, Default)]
struct Ramp {
    value: f32,
    step: f32,
}

impl Ramp {
    fn aim(&mut self, target: f32) {
        self.step = (target - self.value) / CONTROL as f32;
    }

    #[inline]
    fn next(&mut self) -> f32 {
        self.value += self.step;
        self.value
    }
}

pub struct Voice {
    state: State,
    key: u8,
    age: u64,
    performer: Performer,
    glottis: Glottis,
    tract: Tract,
    narrowing: Narrowing,
    air: OnePole,
    noise: Rng,
    countdown: usize,
    seconds: f32,
    /// The fundamental in cycles per sample.
    cycles: f32,
    folds: Folds,
    voice: Ramp,
    breath: Ramp,
    hiss: Ramp,
    velocity: f32,
    /// 0..1: how much the folds vibrate, which makes the breath come in puffs.
    pulsing: f32,
    /// This note's own pitch offset in semitones, from the patch's variation.
    pitch_offset: f32,
    flutter_phases: [f32; 3],
    /// 1, or falling to 0 while the voice is cut.
    fade: f32,
    fade_step: f32,
}

impl Voice {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            state: State::Idle,
            key: 0,
            age: 0,
            performer: Performer::new(),
            glottis: Glottis::new(1),
            tract: Tract::new(sample_rate),
            narrowing: Narrowing::new(sample_rate),
            air: OnePole::new(AIR_FROM_HZ, sample_rate),
            noise: Rng::new(1),
            countdown: 0,
            seconds: 0.0,
            cycles: 0.0,
            folds: Folds {
                rd: 1.0,
                jitter: 0.0,
                shimmer: 0.0,
                creak: 0.0,
            },
            voice: Ramp::default(),
            breath: Ramp::default(),
            hiss: Ramp::default(),
            velocity: 0.0,
            pulsing: 0.0,
            pitch_offset: 0.0,
            flutter_phases: [0.0; 3],
            fade: 1.0,
            fade_step: 0.0,
        }
    }

    pub fn is_active(&self) -> bool {
        self.state != State::Idle
    }

    pub fn key(&self) -> u8 {
        self.key
    }

    pub fn age(&self) -> u64 {
        self.age
    }

    /// Starts `utterance` from silence. `age` also seeds what differs from note to note.
    pub fn start(
        &mut self,
        context: &VoiceContext,
        key: u8,
        velocity: f32,
        utterance: &Utterance,
        age: u64,
    ) {
        let seed = (age as u32)
            .wrapping_mul(0x9E37_79B9)
            .wrapping_add(key as u32)
            | 1;
        let mut rng = Rng::new(seed);
        // Decorrelate neighbouring seeds.
        for _ in 0..4 {
            rng.next_u32();
        }
        let variation = context.patch.speech.variation;
        let mut timbre = *context.timbre;
        self.pitch_offset = 0.8 * variation * rng.next_bipolar();
        timbre.rate *= (0.15 * variation * rng.next_bipolar()).exp2();
        timbre.range *= 1.0 + 0.25 * variation * rng.next_bipolar();
        self.flutter_phases = [rng.next_unit(), rng.next_unit(), rng.next_unit()];

        self.performer.start(
            Score::compile(utterance, &timbre),
            context.patch.speech.hold,
        );
        self.glottis.restart(rng.next_u32());
        self.noise = Rng::new(rng.next_u32());
        self.tract.reset();
        self.narrowing.reset();
        self.air.reset();
        self.voice = Ramp::default();
        self.breath = Ramp::default();
        self.hiss = Ramp::default();
        self.pulsing = 0.0;
        self.state = State::Speaking;
        self.key = key;
        self.age = age;
        self.velocity = 0.3 + 0.7 * velocity;
        self.countdown = 0;
        self.seconds = 0.0;
        self.fade = 1.0;
        self.fade_step = 0.0;
    }

    /// The key is let go: a held sound moves on to the rest of the word.
    pub fn release(&mut self) {
        self.performer.release();
    }

    /// Fades out in a few milliseconds.
    pub fn cut(&mut self, sample_rate: f32) {
        if self.is_active() && self.fade_step == 0.0 {
            self.fade_step = 1.0 / (CUT_SECONDS * sample_rate).max(1.0);
        }
    }

    pub fn silence(&mut self) {
        self.state = State::Idle;
    }

    /// Adds the voice to `out`.
    pub fn render(&mut self, context: &VoiceContext, out: &mut [f32]) {
        let mut done = 0;
        while done < out.len() && self.is_active() {
            if self.countdown == 0 {
                self.control(context);
                self.countdown = CONTROL;
            }
            let count = self.countdown.min(out.len() - done);
            for sample in &mut out[done..done + count] {
                *sample += self.next_sample();
            }
            self.countdown -= count;
            done += count;
            self.after(count);
        }
    }

    #[inline]
    fn next_sample(&mut self) -> f32 {
        let (pulse, opening) = self.glottis.next(self.cycles, &self.folds);
        // Breath comes in puffs only while the folds vibrate; an h or a whisper is steady.
        let puffs = STEADY_BREATH + self.pulsing * (0.35 + 0.65 * opening - STEADY_BREATH);
        let breath_level = self.breath.next() * puffs;
        let breath = breath_level * self.noise.next_bipolar();
        let voiced = self.tract.process(self.voice.next() * pulse + breath);
        let hiss = self
            .narrowing
            .process(self.hiss.next() * self.noise.next_bipolar());
        // Noise of its own, or the two paths would cancel where they meet.
        let air = AIR_GAIN * self.air.highpass(breath_level * self.noise.next_bipolar());
        self.fade = (self.fade - self.fade_step).max(0.0);
        (TRACT_GAIN * voiced + hiss + air) * self.fade
    }

    /// Ends the voice once it is cut or has rung out.
    fn after(&mut self, samples: usize) {
        if self.fade == 0.0 {
            self.state = State::Idle;
        } else if let State::Ringing(left) = self.state {
            self.state = match left.saturating_sub(samples) {
                0 => State::Idle,
                left => State::Ringing(left),
            };
        }
    }

    fn control(&mut self, context: &VoiceContext) {
        let sample_rate = context.sample_rate;
        let frame = self
            .performer
            .advance(CONTROL as f32 * 1000.0 / sample_rate);
        self.seconds += CONTROL as f32 / sample_rate;
        if self.performer.is_done() && self.state == State::Speaking {
            self.state = State::Ringing((TAIL_SECONDS * sample_rate) as usize);
        }
        let (patch, timbre) = (context.patch, context.timbre);
        let seconds = self.seconds;
        let phases = self.flutter_phases;
        let wave = |hz: f32, phase: f32| (TAU * (hz * seconds + phase)).sin();

        let flutter: f32 = (0..3).map(|i| wave(FLUTTER_HZ[i], phases[i])).sum();
        let tremor = 0.7 * wave(5.3, phases[1]) + 0.3 * wave(3.1, phases[2]);
        let pitch = &patch.pitch;
        let vibrato_in = ((seconds - pitch.vibrato_delay) / VIBRATO_FADE_SECONDS).clamp(0.0, 1.0);
        let vibrato = pitch.vibrato_cents / 100.0 * vibrato_in * wave(pitch.vibrato_hz, 0.0);
        // The note's own pitch, then what moves around it.
        let mut note = self.key as f32;
        let mut semitones = context.bend + vibrato;
        if pitch.in_tune {
            semitones += 0.5 * FLUTTER * flutter;
        } else {
            note += timbre.pitch + self.pitch_offset;
            semitones += FLUTTER * flutter + timbre.tremor * tremor + frame.pitch;
        }
        semitones += note;
        let hz = limits::FUNDAMENTAL_HZ.clamp(key_hz(semitones));
        self.cycles = hz / sample_rate;

        self.shape_tract(&frame, timbre, hz);
        self.folds = Folds {
            rd: timbre.rd,
            jitter: timbre.jitter,
            shimmer: timbre.shimmer,
            creak: (timbre.creak + frame.drive.creak).clamp(0.0, 1.0),
        };

        let drive = &frame.drive;
        let level = self.velocity
            * timbre.gain
            * evenness(note)
            * (1.0 + 0.3 * timbre.tremor * wave(5.3, phases[1] + 0.25));
        let whisper = timbre.whisper();
        let air = BREATHY_GAIN * timbre.breath * timbre.breath + WHISPER_GAIN * whisper;
        self.voice.aim(level * drive.voice * (1.0 - whisper));
        self.pulsing = (drive.voice * (1.0 - whisper)).clamp(0.0, 1.0);
        self.breath
            .aim(level * (BREATH_GAIN * drive.breath + air * drive.voice));
        self.hiss.aim(level * HISS_GAIN * drive.hiss);
        self.narrowing
            .set(drive.hiss_hz * timbre.size, drive.hiss_q, drive.hiss_flat);
    }

    /// The frame's shape in this voice's mouth: scaled to its size, smiled, nasal.
    fn shape_tract(&mut self, frame: &Frame, timbre: &Timbre, hz: f32) {
        let mut shape = frame.shape;
        for (index, formant) in shape.formants.iter_mut().enumerate() {
            let lift = if index == 0 { timbre.jaw } else { timbre.smile };
            *formant *= timbre.size * (1.0 + lift);
        }
        for bandwidth in &mut shape.bandwidths {
            *bandwidth *= timbre.size;
        }
        // Singers open the mouth to keep the first formant above a high note. The lifted
        // formant is damped, or the fundamental would ring on its peak.
        let lift = (0.95 * hz / shape.formants[0]).max(1.0);
        shape.formants[0] *= lift;
        shape.bandwidths[0] *= lift * lift;
        shape.nasal = (shape.nasal + 0.7 * timbre.nasal).clamp(0.0, 1.0);
        self.tract.set_shape(&shape, timbre.size);
    }
}

/// Evens out how loud different voices are. A low voice makes fewer pulses a second than a
/// high one and is that much quieter; most of the difference is taken back, so that a giant
/// and a child fit one mix.
fn evenness(note: f32) -> f32 {
    let octaves_up = (note - 60.0 - SPEAKING_PITCH) / 12.0;
    (-0.35 * octaves_up).exp2()
}

impl Timbre {
    /// How much of the voice is whispered: 0 voiced, 1 a whisper with the folds still.
    pub fn whisper(&self) -> f32 {
        smoothstep((self.breath - WHISPER_FROM) / (1.0 - WHISPER_FROM))
    }
}

fn smoothstep(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

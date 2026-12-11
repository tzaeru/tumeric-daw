//! One note: four partials playing the same key, combined in pairs by their structures, with
//! the voice's LFO, portamento and a declicker for retriggers.

use fm_core::parts::Glide;
use fx_core::smoothing::Smoother;

use crate::controls::Controls;
use crate::lfo::Lfo;
use crate::limits;
use crate::partial::{NoteState, PartialVoice};
use crate::patch::Structure;
use crate::pcm::PcmSet;

/// Velocity changes glide this fast when a sounding voice is retriggered.
const VELOCITY_GLIDE_MS: f32 = 3.0;
/// A retrigger's jump in output is faded out over this long.
const DECLICK_SECONDS: f32 = 0.002;
/// A pair's change of structure crossfades over this long.
const STRUCTURE_SECONDS: f32 = 0.01;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Voice {
    key: u8,
    /// Distance of the key from C4 in octaves, limited, for time key follow.
    octaves: f32,
    active: bool,
    /// The note is held, by its key or by the sustain pedal.
    held: bool,
    /// Held only by the sustain pedal.
    sustained: bool,
    /// When the voice was last (re)triggered, for stealing the oldest.
    age: u64,
    velocity: Smoother,
    glide: Glide,
    lfo: Lfo,
    partials: [PartialVoice; 4],
    /// Each pair's structure as last seen, the one it is crossfading from, and how far (1 when
    /// no change is under way).
    structures: [Structure; 2],
    previous_structures: [Structure; 2],
    structure_fade: [f32; 2],
    declick: Declick,
    /// The latest output, where a declick starts from.
    last: [f32; 2],
}

impl Voice {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            key: 0,
            octaves: 0.0,
            active: false,
            held: false,
            sustained: false,
            age: 0,
            velocity: Smoother::new(0.0, sample_rate).with_time(VELOCITY_GLIDE_MS, sample_rate),
            glide: Glide::default(),
            lfo: Lfo::STILL,
            partials: [PartialVoice::new(sample_rate); 4],
            structures: [Structure::Mix; 2],
            previous_structures: [Structure::Mix; 2],
            structure_fade: [1.0; 2],
            declick: Declick::new(sample_rate),
            last: [0.0; 2],
        }
    }

    /// Starts from silence.
    pub fn start(&mut self, controls: &Controls, pcm: &PcmSet, key: u8, velocity: f32, age: u64) {
        self.set_note(key, age);
        self.glide.snap(key);
        self.velocity.snap(velocity);
        self.lfo.restart();
        self.declick = Declick::new(controls.sample_rate);
        self.snap_structures(controls);
        let note = self.note_state(controls, pcm, 0.0);
        for (partial, c) in self.partials.iter_mut().zip(&controls.partials) {
            partial.start(c, &note);
        }
    }

    /// Restarts the envelopes from where they are and the PCM waves from their start, keeping
    /// the synth waves and filters running; the jump this leaves in the output is faded out.
    pub fn retrigger(
        &mut self,
        controls: &Controls,
        pcm: &PcmSet,
        key: u8,
        velocity: f32,
        age: u64,
    ) {
        self.set_note(key, age);
        self.glide.snap(key);
        self.velocity.set_target(velocity);
        self.lfo.restart();
        self.declick.arm(self.last);
        self.snap_structures(controls);
        let note = self.note_state(controls, pcm, 0.0);
        for (partial, c) in self.partials.iter_mut().zip(&controls.partials) {
            partial.retrigger(c, &note);
        }
    }

    fn snap_structures(&mut self, controls: &Controls) {
        self.structures = controls.structures;
        self.structure_fade = [1.0; 2];
    }

    /// Glides to another key without restarting anything: a tied note in Legato.
    pub fn legato(&mut self, key: u8, glide_samples: f32) {
        self.hold_key(key);
        self.glide.to(key, glide_samples);
    }

    fn set_note(&mut self, key: u8, age: u64) {
        self.hold_key(key);
        self.active = true;
        self.age = age;
    }

    fn hold_key(&mut self, key: u8) {
        self.key = key;
        let range = limits::TIME_KEY_FOLLOW_OCTAVES;
        self.octaves = ((key as f32 - limits::KEY_CENTRE) / 12.0).clamp(-range, range);
        self.held = true;
        self.sustained = false;
    }

    pub fn release(&mut self) {
        self.held = false;
        self.sustained = false;
        self.partials.iter_mut().for_each(PartialVoice::release);
    }

    /// The key went up while the sustain pedal is down: keep sounding until the pedal lifts.
    pub fn sustain(&mut self) {
        self.sustained = true;
    }

    pub fn deactivate(&mut self) {
        self.active = false;
        self.held = false;
        self.sustained = false;
        self.last = [0.0; 2];
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn is_held(&self) -> bool {
        self.held
    }

    pub fn is_sustained(&self) -> bool {
        self.sustained
    }

    pub fn key(&self) -> u8 {
        self.key
    }

    pub fn age(&self) -> u64 {
        self.age
    }

    /// The loudest amplifier envelope, for voice stealing.
    pub fn loudness(&self, controls: &Controls) -> f32 {
        self.partials
            .iter()
            .zip(&controls.partials)
            .filter(|(_, c)| c.is_audible())
            .map(|(partial, _)| partial.loudness())
            .fold(0.0, f32::max)
    }

    fn note_state<'a>(&self, controls: &'a Controls, pcm: &'a PcmSet, lfo: f32) -> NoteState<'a> {
        NoteState {
            key: self.glide.current(),
            velocity: self.velocity.value(),
            held: self.held,
            lfo,
            common: &controls.common,
            pcm,
            sample_rate: controls.sample_rate,
        }
    }

    /// Adds this voice's stereo output for one sample to `out`.
    pub fn render(&mut self, controls: &Controls, pcm: &PcmSet, out: &mut [f32; 2]) {
        self.velocity.next();
        self.glide.next();
        let common = &controls.common;
        let lfo = self.lfo.next(common.lfo_rotation, common.lfo_fade_samples);
        if !self.declick.is_busy() && controls.partials.iter().all(|c| !c.is_audible()) {
            // Every partial off: nothing to play, nothing to run.
            self.partials.iter_mut().for_each(PartialVoice::sleep);
            self.last = [0.0; 2];
            return;
        }
        let note = self.note_state(controls, pcm, lfo);

        let mut outputs = [0.0; 4];
        for ((output, partial), c) in outputs
            .iter_mut()
            .zip(&mut self.partials)
            .zip(&controls.partials)
        {
            *output = partial.render(c, &note, self.octaves);
        }

        let step = 1.0 / (STRUCTURE_SECONDS * controls.sample_rate);
        let mut frame = [0.0; 2];
        for pair in 0..2 {
            let structure = controls.structures[pair];
            if structure != self.structures[pair] {
                self.previous_structures[pair] = self.structures[pair];
                self.structures[pair] = structure;
                self.structure_fade[pair] = 0.0;
            }
            let (first, second) = (2 * pair, 2 * pair + 1);
            let partials = [outputs[first], outputs[second]];
            let pans = [first, second].map(|p| controls.partials[p].pan_gains);
            let now = combine(structure, partials, pans);
            let fade = self.structure_fade[pair];
            let pair_frame = if fade >= 1.0 {
                now
            } else {
                self.structure_fade[pair] = (fade + step).min(1.0);
                let before = combine(self.previous_structures[pair], partials, pans);
                [0, 1].map(|c| before[c] + fade * (now[c] - before[c]))
            };
            frame[0] += pair_frame[0];
            frame[1] += pair_frame[1];
        }

        let frame = self.declick.process(frame);
        self.last = frame;
        out[0] += frame[0];
        out[1] += frame[1];
    }

    /// A released voice ends once every partial that can be heard has finished its release.
    pub fn finish_if_silent(&mut self, controls: &Controls) {
        if self.held || self.declick.is_busy() {
            return;
        }
        let silent = self
            .partials
            .iter()
            .zip(&controls.partials)
            .filter(|(_, c)| c.is_audible())
            .all(|(partial, _)| partial.is_finished());
        if silent {
            self.deactivate();
        }
    }
}

/// A pair's stereo output: its two partials' outputs combined by `structure` and panned.
fn combine(structure: Structure, [a, b]: [f32; 2], pans: [[f32; 2]; 2]) -> [f32; 2] {
    match structure {
        Structure::Mix => [0, 1].map(|c| a * pans[0][c] + b * pans[1][c]),
        Structure::Ring => [0, 1].map(|c| a * b * pans[0][c]),
        Structure::RingDry => [0, 1].map(|c| (a * b + a) * pans[0][c]),
    }
}

/// Removes the step a retrigger leaves in the output: the difference between the last output
/// before and the first after is added back and faded out linearly.
#[derive(Clone, Copy, Debug)]
struct Declick {
    length: u32,
    remaining: u32,
    /// The output before the retrigger, until the first sample after it is known.
    armed: Option<[f32; 2]>,
    offset: [f32; 2],
}

impl Declick {
    fn new(sample_rate: f32) -> Self {
        Self {
            length: (DECLICK_SECONDS * sample_rate).round().max(1.0) as u32,
            remaining: 0,
            armed: None,
            offset: [0.0; 2],
        }
    }

    fn arm(&mut self, before: [f32; 2]) {
        // A retrigger during a fade continues from what was heard, offset included.
        self.armed = Some(before);
    }

    fn is_busy(&self) -> bool {
        self.armed.is_some() || self.remaining > 0
    }

    fn process(&mut self, frame: [f32; 2]) -> [f32; 2] {
        if let Some(before) = self.armed.take() {
            self.offset = [before[0] - frame[0], before[1] - frame[1]];
            self.remaining = self.length;
        }
        if self.remaining == 0 {
            return frame;
        }
        let fade = self.remaining as f32 / self.length as f32;
        self.remaining -= 1;
        [
            frame[0] + self.offset[0] * fade,
            frame[1] + self.offset[1] * fade,
        ]
    }
}

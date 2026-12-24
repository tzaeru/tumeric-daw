//! The synth: note handling, the envelopes, and one voice's signal path.

use fm_core::parts::{KeyStack, key_hz};
use fx_core::drive::Decimator;
use fx_core::one_pole::OnePole;

use crate::filter::{Coefficients, DiodeLadder};
use crate::limits;
use crate::mutate;
use crate::oscillator::{Oscillator, square_width};
use crate::patch::Patch;

const OVERSAMPLING: usize = Decimator::FACTOR;
/// Full Env Mod in octaves, and where in the envelope the knob's own cutoff is: turning Env Mod
/// up also lowers where the filter closes to, as on the original.
const ENV_OCTAVES: f32 = 4.5;
const ENV_REST: f32 = 0.3;
/// The filter envelope's decay on accented notes, whatever the knob says.
const ACCENT_DECAY_SECONDS: f32 = 0.2;
/// The amp's own slow decay while a key is held, and its fall after.
const AMP_DECAY_SECONDS: f32 = 3.0;
const AMP_RELEASE_SECONDS: f32 = 0.004;
/// Every envelope's start is rounded by this much, so notes do not click.
const ATTACK_SECONDS: f32 = 0.0015;
/// A full accent's gain, and its reach on the cutoff.
const ACCENT_GAIN: f32 = 1.2;
const ACCENT_OCTAVES: f32 = 2.5;
/// The capacitor behind an accent's sweep. It charges quicker than it empties, so accents close
/// to each other climb.
const SWEEP_CHARGE_SECONDS: f32 = 0.04;
const SWEEP_EMPTY_SECONDS: f32 = 0.16;
/// Knobs and motions glide this fast.
const CONTROL_SECONDS: f32 = 0.004;
/// Into the ladder: low enough that the resonance stands out over the note.
const FILTER_INPUT: f32 = 0.35;
const FILTER_OUTPUT: f32 = 2.0;
/// Below this the drive leaves the signal alone, so that the bass stays.
const DRIVE_SPLIT_HZ: f32 = 140.0;
const MAX_DRIVE: f32 = 60.0;
/// A peak of the clean sound, and the level the drive brings it to: lower, as what is driven is
/// all peak.
const DRIVE_REFERENCE: f32 = 0.35;
const DRIVEN_LEVEL: f32 = 0.22;
/// A mutated slide waits for the next note this long: a 16th.
const TIE_BEATS: f64 = 0.25;
const SILENCE: f32 = 1e-5;

/// What the knobs, the follow settings and the motions come to together.
#[derive(Clone, Copy, Debug, Default)]
struct Controls {
    /// log2 of the cutoff in Hz, before the envelope.
    cutoff: f32,
    resonance: f32,
    env_mod: f32,
    accent: f32,
    drive: f32,
    volume: f32,
}

impl Controls {
    fn approach(&mut self, target: &Self, coefficient: f32) {
        for (value, target) in [
            (&mut self.cutoff, target.cutoff),
            (&mut self.resonance, target.resonance),
            (&mut self.env_mod, target.env_mod),
            (&mut self.accent, target.accent),
            (&mut self.drive, target.drive),
            (&mut self.volume, target.volume),
        ] {
            *value += (target - *value) * coefficient;
        }
    }
}

pub struct Synth {
    sample_rate: f32,
    patch: Patch,
    keys: KeyStack,
    /// Mutate's octave for each held key.
    shifts: [i8; 128],
    pedal: bool,
    bend_semitones: f32,

    bpm: f64,
    /// Where the song is, in beats.
    beats: f64,

    gate: bool,
    /// The note is held on into the next one, by Mutate.
    ties: bool,
    /// Beats a lifted note still waits for the next one.
    tie_left: f64,
    accented: bool,
    velocity: f32,
    /// Where the pitch is and where it is going, in keys.
    pitch: f32,
    target: f32,

    /// The filter envelope and the amp, before and after their rounded attack.
    envelope: f32,
    filter_level: f32,
    amp: f32,
    amp_level: f32,
    sweep: f32,

    controls: Controls,
    /// Jump to the next patch rather than glide.
    settled: bool,

    oscillator: Oscillator,
    /// The coupling capacitors before and after the filter.
    input_coupling: OnePole,
    output_coupling: OnePole,
    ladder: DiodeLadder,
    split: OnePole,
    tone: [OnePole; 2],
    decimator: Decimator,
}

impl Synth {
    /// Starts on the init patch.
    pub fn new(sample_rate: f32) -> Self {
        let rate = sample_rate * OVERSAMPLING as f32;
        Self {
            sample_rate,
            patch: Patch::default(),
            keys: KeyStack::default(),
            shifts: [0; 128],
            pedal: false,
            bend_semitones: 0.0,
            bpm: 120.0,
            beats: 0.0,
            gate: false,
            ties: false,
            tie_left: 0.0,
            accented: false,
            velocity: limits::VELOCITY_CENTRE,
            pitch: limits::FOLLOW_CENTRE,
            target: limits::FOLLOW_CENTRE,
            envelope: 0.0,
            filter_level: 0.0,
            amp: 0.0,
            amp_level: 0.0,
            sweep: 0.0,
            controls: Controls::default(),
            settled: false,
            oscillator: Oscillator::default(),
            input_coupling: OnePole::new(40.0, rate),
            output_coupling: OnePole::new(20.0, rate),
            ladder: DiodeLadder::default(),
            split: OnePole::new(DRIVE_SPLIT_HZ, rate),
            tone: [OnePole::default(); 2],
            decimator: Decimator::new(),
        }
    }

    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    /// Call before every block. Values glide there.
    pub fn set_patch(&mut self, patch: &Patch) {
        self.patch = patch.sanitized();
        let rate = self.sample_rate * OVERSAMPLING as f32;
        for tone in &mut self.tone {
            tone.set_cutoff(self.patch.drive.tone_hz, rate);
        }
    }

    /// The host's tempo, and where the song is in beats; `None` while it stands, when the
    /// motions run on by themselves.
    pub fn set_transport(&mut self, bpm: f64, beats: Option<f64>) {
        if bpm.is_finite() && bpm > 0.0 {
            self.bpm = bpm;
        }
        if let Some(beats) = beats.filter(|beats| beats.is_finite()) {
            self.beats = beats;
        }
    }

    pub fn note_on(&mut self, key: u8, velocity: f32) {
        if velocity <= 0.0 {
            return self.note_off(key);
        }
        let key = key & 127;
        let mutation = mutate::throw(&self.patch.mutate, self.beats);
        self.shifts[key as usize] = mutation.shift;
        self.keys.press(key);
        self.target = self.pitch_of(key);
        self.velocity = velocity.min(1.0);
        self.accented = mutation.accent || velocity >= self.patch.accent_velocity;
        self.ties = mutation.slide;
        self.tie_left = 0.0;
        // Over a held note the pitch slides and the envelopes go on.
        if !self.gate {
            self.gate = true;
            self.pitch = self.target;
            self.envelope = 1.0;
            self.amp = 1.0;
        }
    }

    pub fn note_off(&mut self, key: u8) {
        let key = key & 127;
        if self.pedal {
            self.keys.sustain(key);
        } else {
            self.keys.lift(key);
            self.after_lift();
        }
    }

    pub fn sustain_pedal(&mut self, down: bool) {
        if self.pedal && !down {
            self.keys.lift_sustained();
            self.after_lift();
        }
        self.pedal = down;
    }

    /// Back to the newest key still held, or the end of the note.
    fn after_lift(&mut self) {
        if let Some(key) = self.keys.newest() {
            self.target = self.pitch_of(key);
        } else if self.gate && self.tie_left <= 0.0 {
            if self.ties {
                self.tie_left = TIE_BEATS;
            } else {
                self.gate = false;
            }
        }
    }

    pub fn release_all(&mut self) {
        self.keys = KeyStack::default();
        self.pedal = false;
        self.gate = false;
        self.tie_left = 0.0;
    }

    /// -1..1 of two semitones.
    pub fn pitch_bend(&mut self, amount: f32) {
        self.bend_semitones = amount.clamp(-1.0, 1.0) * limits::BEND_SEMITONES;
    }

    /// Silence now, and the next patch without gliding.
    pub fn reset(&mut self) {
        let (patch, bpm, beats) = (self.patch, self.bpm, self.beats);
        *self = Self::new(self.sample_rate);
        self.set_patch(&patch);
        self.set_transport(bpm, Some(beats));
    }

    pub fn is_active(&self) -> bool {
        self.gate || self.amp_level > SILENCE
    }

    fn pitch_of(&self, key: u8) -> f32 {
        (key as i32 + self.shifts[key as usize] as i32).clamp(0, 127) as f32
    }

    /// Overwrites both channels with the same signal.
    pub fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let beats_per_sample = self.bpm / 60.0 / self.sample_rate as f64;
        let rates = Rates::new(&self.patch, self.sample_rate);
        for sample in left.iter_mut() {
            *sample = if self.is_active() {
                self.next(&rates, beats_per_sample)
            } else {
                self.rest(&rates);
                0.0
            };
            self.beats += beats_per_sample;
        }
        right.copy_from_slice(left);
    }

    /// One sample of silence: only the accents' capacitor goes on emptying.
    fn rest(&mut self, rates: &Rates) {
        self.sweep -= self.sweep * rates.sweep_empty;
        self.settled = false;
    }

    fn next(&mut self, rates: &Rates, beats_per_sample: f64) -> f32 {
        if self.tie_left > 0.0 {
            self.tie_left -= beats_per_sample;
            if self.tie_left <= 0.0 {
                self.gate = false;
            }
        }
        if !self.settled {
            // From silence: nothing of the last note is left in the filters.
            self.ladder = DiodeLadder::default();
            self.output_coupling.reset();
        }
        self.pitch += (self.target - self.pitch) * rates.slide;
        let (targets, decay) = self.targets();
        let coefficient = if self.settled { rates.control } else { 1.0 };
        self.controls.approach(&targets, coefficient);
        self.settled = true;
        self.advance_envelopes(rates, decay);

        let rate = self.sample_rate * OVERSAMPLING as f32;
        let controls = self.controls;
        let octaves = controls.cutoff
            + ENV_OCTAVES * controls.env_mod * (self.filter_level - ENV_REST)
            + ACCENT_OCTAVES * controls.accent * self.sweep;
        let cutoff = octaves.exp2().clamp(20.0, 0.45 * self.sample_rate);
        let coefficients = Coefficients::new(cutoff, controls.resonance, rate);

        let key = self.pitch + self.patch.tuning_semitones + self.bend_semitones;
        let increment = (key_hz(key) / rate).min(0.25);
        let width = square_width(key);
        let accent = if self.accented {
            self.filter_level
        } else {
            0.0
        };
        let gain = self.amp_level * (1.0 + ACCENT_GAIN * controls.accent * accent);
        let drive = Drive::new(
            controls.drive + self.patch.drive.accent * controls.accent * accent * controls.drive,
        );
        let mut oversampled = [0.0; OVERSAMPLING];
        for sample in &mut oversampled {
            let wave = self.oscillator.next(self.patch.waveform, increment, width);
            let input = self.input_coupling.highpass(wave * FILTER_INPUT);
            let filtered = self.ladder.process(&coefficients, input);
            let level = self.output_coupling.highpass(filtered) * FILTER_OUTPUT * gain;
            let low = self.split.lowpass(level);
            let driven = drive.shape(level - low);
            let toned = self.tone[0].lowpass(driven);
            let toned = self.tone[1].lowpass(toned);
            *sample = level + (low + toned - level) * drive.mix;
        }
        self.decimator.process(&oversampled) * controls.volume
    }

    /// Where the knobs stand with the motions and the note added, and the envelope's decay.
    fn targets(&self) -> (Controls, f32) {
        let patch = &self.patch;
        let (filter, follow) = (&patch.filter, &patch.follow);
        let octaves_up = (self.pitch - limits::FOLLOW_CENTRE) / 12.0;
        let mut targets = Controls {
            cutoff: filter.cutoff_hz.log2()
                + follow.cutoff * octaves_up
                + follow.velocity_octaves * (self.velocity - limits::VELOCITY_CENTRE),
            resonance: filter.resonance + follow.resonance * octaves_up,
            env_mod: filter.env_mod,
            accent: patch.accent,
            drive: patch.drive.amount,
            volume: patch.volume,
        };
        let (shortest, longest) = (limits::DECAY_SECONDS.min, limits::DECAY_SECONDS.max);
        let knob_octaves = (longest / shortest).log2();
        let mut decay_octaves = 0.0;
        for motion in &patch.motions {
            if motion.is_still() {
                continue;
            }
            let level = motion.shape.at(self.beats, motion.beats as f64);
            targets.cutoff += motion.cutoff_octaves * level;
            targets.resonance += motion.resonance * level;
            targets.env_mod += motion.env_mod * level;
            targets.drive += motion.drive * level;
            decay_octaves += motion.decay * level * knob_octaves;
        }
        targets.resonance = targets.resonance.clamp(0.0, 1.0);
        targets.env_mod = targets.env_mod.clamp(0.0, 1.0);
        targets.drive = targets.drive.clamp(0.0, 1.0);
        let decay = limits::DECAY_SECONDS.clamp(filter.decay_seconds * decay_octaves.exp2());
        (targets, decay)
    }

    fn advance_envelopes(&mut self, rates: &Rates, decay: f32) {
        let decay = if self.accented {
            decay.min(ACCENT_DECAY_SECONDS)
        } else {
            decay
        };
        // For times this long 1 - exp(-x) is x.
        self.envelope -= self.envelope / (decay * self.sample_rate);
        self.filter_level += (self.envelope - self.filter_level) * rates.attack;

        self.amp -= self.amp
            * if self.gate {
                rates.amp_decay
            } else {
                rates.amp_release
            };
        self.amp_level += (self.amp - self.amp_level) * rates.attack;

        let charge = if self.accented {
            self.filter_level
        } else {
            0.0
        };
        let rate = if charge > self.sweep {
            rates.sweep_charge
        } else {
            rates.sweep_empty
        };
        self.sweep += (charge - self.sweep) * rate;
    }
}

/// The cutoff in Hz with the envelope closed and at its top, for a plain note on C3 with the
/// motions at rest: for drawing.
pub fn envelope_range(patch: &Patch) -> (f32, f32) {
    let filter = patch.sanitized().filter;
    let reach = |level: f32| {
        let octaves = ENV_OCTAVES * filter.env_mod * (level - ENV_REST);
        (filter.cutoff_hz * octaves.exp2()).clamp(20.0, 20_000.0)
    };
    (reach(0.0), reach(1.0))
}

/// How far each follower moves in a sample.
struct Rates {
    attack: f32,
    amp_decay: f32,
    amp_release: f32,
    sweep_charge: f32,
    sweep_empty: f32,
    control: f32,
    slide: f32,
}

impl Rates {
    fn new(patch: &Patch, sample_rate: f32) -> Self {
        let rate = |seconds: f32| 1.0 - (-1.0 / (seconds * sample_rate)).exp();
        Self {
            attack: rate(ATTACK_SECONDS),
            amp_decay: rate(AMP_DECAY_SECONDS),
            amp_release: rate(AMP_RELEASE_SECONDS),
            sweep_charge: rate(SWEEP_CHARGE_SECONDS),
            sweep_empty: rate(SWEEP_EMPTY_SECONDS),
            control: rate(CONTROL_SECONDS),
            // The slide closes in like a capacitor: 98 % there after the time set.
            slide: rate(patch.slide_seconds / 4.0),
        }
    }
}

/// The distortion of everything above [`DRIVE_SPLIT_HZ`].
struct Drive {
    gain: f32,
    makeup: f32,
    /// Fades the drive in over the first of the knob.
    mix: f32,
}

impl Drive {
    fn new(amount: f32) -> Self {
        let gain = MAX_DRIVE.powf(amount);
        Self {
            gain,
            makeup: DRIVEN_LEVEL / (gain * DRIVE_REFERENCE).tanh(),
            mix: (amount * 20.0).min(1.0),
        }
    }

    #[inline]
    fn shape(&self, x: f32) -> f32 {
        (x * self.gain).tanh() * self.makeup
    }
}

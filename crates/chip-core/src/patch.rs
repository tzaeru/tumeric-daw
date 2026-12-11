//! The patch: plain data describing every setting. The plugin fills one per block.
//!
//! `Patch::default()` is the init patch: oscillator 1 plays a 50 % pulse with a short attack
//! and full sustain, oscillators 2 and 3 are off, and nothing goes through the filter.

use crate::envelope::EnvelopePatch;
use crate::filter::Model;
use crate::limits;
use crate::waveform::Waveform;

pub const OSCILLATORS: usize = 3;
/// The oscillator each one takes ring modulation and sync from: the previous one, cyclically.
pub(crate) const SOURCES: [usize; OSCILLATORS] = [2, 0, 1];

/// One of the three oscillators of a voice.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OscillatorPatch {
    /// Off silences the oscillator; its accumulator keeps running, so it can still drive
    /// another oscillator's ring modulation or sync, like the chip's voice 3.
    pub enabled: bool,
    pub waveform: Waveform,
    /// 0..1 of the cycle; the chip's 12-bit register spans it.
    pub pulse_width: f32,
    pub coarse_semitones: i32,
    pub fine_cents: f32,
    /// Linear output gain 0..1.
    pub level: f32,
    /// The triangle (alone or combined) takes the previous oscillator as ring modulator:
    /// oscillator 1 takes 3, 2 takes 1 and 3 takes 2.
    pub ring: bool,
    /// Hard sync to the previous oscillator, cyclically as for `ring`.
    pub sync: bool,
    /// Through the filter rather than straight to the output.
    pub filtered: bool,
    pub envelope: EnvelopePatch,
}

impl OscillatorPatch {
    fn init(enabled: bool) -> Self {
        Self {
            enabled,
            waveform: Waveform::Pulse,
            pulse_width: 0.5,
            coarse_semitones: 0,
            fine_cents: 0.0,
            level: 1.0,
            ring: false,
            sync: false,
            filtered: false,
            envelope: EnvelopePatch {
                attack: 1,
                decay: 8,
                sustain: 15,
                release: 6,
            },
        }
    }
}

impl Default for OscillatorPatch {
    fn default() -> Self {
        Self::init(true)
    }
}

/// The voice filter. Cutoff and its modulation are in units of the chip's 11-bit cutoff
/// register (0..2047); the model maps the register to hertz.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FilterPatch {
    pub model: Model,
    pub cutoff: f32,
    /// 0..=15.
    pub resonance: u8,
    pub low_pass: bool,
    pub band_pass: bool,
    pub high_pass: bool,
    /// Added to the cutoff at the filter envelope's peak, -2047..2047.
    pub envelope_amount: f32,
    pub envelope: EnvelopePatch,
    /// How far the triangle LFO swings the cutoff either way.
    pub lfo_depth: f32,
    pub lfo_hz: f32,
    /// The LFO follows the host tempo instead of `lfo_hz`.
    pub lfo_sync: bool,
    /// Beats (quarter notes) per LFO cycle when synced.
    pub lfo_beats: f32,
}

impl Default for FilterPatch {
    fn default() -> Self {
        Self {
            model: Model::default(),
            cutoff: 1024.0,
            resonance: 0,
            low_pass: true,
            band_pass: false,
            high_pass: false,
            envelope_amount: 0.0,
            envelope: EnvelopePatch {
                attack: 2,
                decay: 9,
                sustain: 0,
                release: 9,
            },
            lfo_depth: 0.0,
            lfo_hz: 2.0,
            lfo_sync: false,
            lfo_beats: 1.0,
        }
    }
}

/// How often the C64 player tricks update.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FrameRate {
    /// 50 Hz, a PAL frame.
    #[default]
    Pal,
    /// 60 Hz, an NTSC frame.
    Ntsc,
    /// Every sample; frame counts (attack wave, drum noise) use PAL frames.
    Smooth,
}

impl FrameRate {
    /// Frames per second, the PAL rate for `Smooth`.
    pub fn hz(self) -> f32 {
        match self {
            Self::Pal | Self::Smooth => 50.0,
            Self::Ntsc => 60.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SweepMode {
    #[default]
    Off,
    /// A sine swinging the width both ways.
    Lfo,
    /// A rising ramp that wraps around, like adding to the register every frame.
    Up,
    /// A falling ramp that wraps around.
    Down,
    /// A triangle: up and back down.
    Bounce,
}

/// Pulse-width sweep, added to every oscillator's width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SweepPatch {
    pub mode: SweepMode,
    /// Cycles per second.
    pub hz: f32,
    /// The sweep follows the host tempo instead of `hz`.
    pub sync: bool,
    /// Beats (quarter notes) per cycle when synced.
    pub beats: f32,
    /// Fraction of the full width range, 0..1.
    pub depth: f32,
}

impl Default for SweepPatch {
    fn default() -> Self {
        Self {
            mode: SweepMode::Off,
            hz: 1.0,
            sync: false,
            beats: 4.0,
            depth: 0.25,
        }
    }
}

/// A triangle vibrato that starts after a delay.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VibratoPatch {
    /// Peak deviation in cents; 0 is off.
    pub cents: f32,
    pub hz: f32,
    /// The vibrato follows the host tempo instead of `hz`.
    pub sync: bool,
    /// Beats (quarter notes) per cycle when synced.
    pub beats: f32,
    pub delay: f32,
}

impl Default for VibratoPatch {
    fn default() -> Self {
        Self {
            cents: 0.0,
            hz: 6.0,
            sync: false,
            beats: 0.25,
            delay: 0.25,
        }
    }
}

/// A slide into each note from `semitones` away, linear in frequency like a player adding to
/// the frequency register every frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlidePatch {
    /// 0 is off.
    pub semitones: f32,
    pub time: f32,
}

impl Default for SlidePatch {
    fn default() -> Self {
        Self {
            semitones: 0.0,
            time: 0.1,
        }
    }
}

/// A different waveform for every enabled oscillator during the first frames of a note.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AttackWavePatch {
    pub waveform: Waveform,
    /// 0 is off.
    pub frames: u8,
}

impl Default for AttackWavePatch {
    fn default() -> Self {
        Self {
            waveform: Waveform::Noise,
            frames: 0,
        }
    }
}

/// A fast pitch drop into each note, starting with noise.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrumPatch {
    pub enabled: bool,
    pub drop_semitones: f32,
    pub time: f32,
    /// Frames of noise at the start, replacing the attack wave.
    pub noise_frames: u8,
}

impl Default for DrumPatch {
    fn default() -> Self {
        Self {
            enabled: false,
            drop_semitones: 24.0,
            time: 0.08,
            noise_frames: 1,
        }
    }
}

/// The modulations C64 music players ran in software, once per frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TricksPatch {
    pub frame_rate: FrameRate,
    pub sweep: SweepPatch,
    pub vibrato: VibratoPatch,
    pub slide: SlidePatch,
    pub attack_wave: AttackWavePatch,
    pub drum: DrumPatch,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlayMode {
    #[default]
    Poly,
    /// One voice, the newest held key, legato with portamento.
    Mono,
    /// One voice cycling through the held keys or a chord on the newest key.
    Arpeggio,
}

/// What the arpeggio cycles through.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Chord {
    /// The held keys, lowest first.
    #[default]
    Held,
    Major,
    Minor,
    Major7,
    Minor7,
    Sus4,
    Diminished,
    Fifth,
    Octave,
}

impl Chord {
    /// Semitones above the root; empty for `Held`.
    pub fn intervals(self) -> &'static [u8] {
        match self {
            Self::Held => &[],
            Self::Major => &[0, 4, 7],
            Self::Minor => &[0, 3, 7],
            Self::Major7 => &[0, 4, 7, 11],
            Self::Minor7 => &[0, 3, 7, 10],
            Self::Sus4 => &[0, 5, 7],
            Self::Diminished => &[0, 3, 6],
            Self::Fifth => &[0, 7],
            Self::Octave => &[0, 12],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArpeggioPatch {
    pub chord: Chord,
    /// Steps per second when not synced.
    pub hz: f32,
    pub sync: bool,
    /// Beats per step when synced.
    pub beats: f32,
}

impl Default for ArpeggioPatch {
    fn default() -> Self {
        Self {
            chord: Chord::Held,
            hz: 50.0,
            sync: false,
            beats: 0.25,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayPatch {
    pub mode: PlayMode,
    /// Mono portamento time; 0 jumps.
    pub glide: f32,
    pub arpeggio: ArpeggioPatch,
}

impl Default for PlayPatch {
    fn default() -> Self {
        Self {
            mode: PlayMode::Poly,
            glide: 0.0,
            arpeggio: ArpeggioPatch::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OutputPatch {
    /// Linear 0..1, like the chip's master volume.
    pub volume: f32,
    /// Round the volume to the chip's 4-bit register, 16 steps.
    pub quantize_volume: bool,
    /// 0..1: how much velocity scales a note's level, `1 - sensitivity × (1 - velocity)`. The
    /// chip had none, so the default is 0.
    pub velocity: f32,
}

impl Default for OutputPatch {
    fn default() -> Self {
        Self {
            volume: 1.0,
            quantize_volume: false,
            velocity: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Patch {
    pub oscillators: [OscillatorPatch; OSCILLATORS],
    pub filter: FilterPatch,
    pub tricks: TricksPatch,
    pub play: PlayPatch,
    pub output: OutputPatch,
}

impl Default for Patch {
    fn default() -> Self {
        Self {
            oscillators: [
                OscillatorPatch::init(true),
                OscillatorPatch::init(false),
                OscillatorPatch::init(false),
            ],
            filter: FilterPatch::default(),
            tricks: TricksPatch::default(),
            play: PlayPatch::default(),
            output: OutputPatch::default(),
        }
    }
}

impl Patch {
    /// Every value clamped into `limits`, NaN replaced by the range's minimum.
    pub fn sanitized(&self) -> Self {
        use limits::*;
        let mut patch = *self;
        for oscillator in &mut patch.oscillators {
            oscillator.pulse_width = PULSE_WIDTH.clamp(oscillator.pulse_width);
            oscillator.coarse_semitones = oscillator
                .coarse_semitones
                .clamp(-COARSE_SEMITONES, COARSE_SEMITONES);
            oscillator.fine_cents = FINE_CENTS.clamp(oscillator.fine_cents);
            oscillator.level = LEVEL.clamp(oscillator.level);
            oscillator.envelope = oscillator.envelope.sanitized();
        }
        let filter = &mut patch.filter;
        filter.cutoff = CUTOFF.clamp(filter.cutoff);
        filter.resonance = filter.resonance.min(MAX_NIBBLE);
        filter.envelope_amount = CUTOFF_ENVELOPE.clamp(filter.envelope_amount);
        filter.envelope = filter.envelope.sanitized();
        filter.lfo_depth = CUTOFF_LFO.clamp(filter.lfo_depth);
        filter.lfo_hz = LFO_HZ.clamp(filter.lfo_hz);
        filter.lfo_beats = CYCLE_BEATS.clamp(filter.lfo_beats);
        let tricks = &mut patch.tricks;
        tricks.sweep.hz = SWEEP_HZ.clamp(tricks.sweep.hz);
        tricks.sweep.beats = CYCLE_BEATS.clamp(tricks.sweep.beats);
        tricks.sweep.depth = SWEEP_DEPTH.clamp(tricks.sweep.depth);
        tricks.vibrato.cents = VIBRATO_CENTS.clamp(tricks.vibrato.cents);
        tricks.vibrato.hz = VIBRATO_HZ.clamp(tricks.vibrato.hz);
        tricks.vibrato.beats = CYCLE_BEATS.clamp(tricks.vibrato.beats);
        tricks.vibrato.delay = VIBRATO_DELAY_SECONDS.clamp(tricks.vibrato.delay);
        tricks.slide.semitones = SLIDE_SEMITONES.clamp(tricks.slide.semitones);
        tricks.slide.time = SLIDE_SECONDS.clamp(tricks.slide.time);
        tricks.attack_wave.frames = tricks.attack_wave.frames.min(MAX_ATTACK_FRAMES);
        tricks.drum.drop_semitones = DRUM_DROP_SEMITONES.clamp(tricks.drum.drop_semitones);
        tricks.drum.time = DRUM_SECONDS.clamp(tricks.drum.time);
        tricks.drum.noise_frames = tricks.drum.noise_frames.min(MAX_DRUM_NOISE_FRAMES);
        let play = &mut patch.play;
        play.glide = GLIDE_SECONDS.clamp(play.glide);
        play.arpeggio.hz = ARPEGGIO_HZ.clamp(play.arpeggio.hz);
        play.arpeggio.beats = ARPEGGIO_BEATS.clamp(play.arpeggio.beats);
        patch.output.volume = VOLUME.clamp(patch.output.volume);
        patch.output.velocity = VELOCITY.clamp(patch.output.velocity);
        patch
    }
}

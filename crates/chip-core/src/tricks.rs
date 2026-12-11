//! The C64 player tricks: what a music player's interrupt routine did to each voice once per
//! frame. Each trick is a function of the time since the note started; at 50 or 60 Hz that
//! time only advances on frame ticks, so the result steps like on the real machine.

use std::f32::consts::TAU;

use crate::patch::{FrameRate, SweepMode, TricksPatch};
use crate::waveform::Waveform;

/// Time since the note started, and which frame the tricks were last evaluated for.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FrameClock {
    /// Samples since the note started.
    elapsed: u64,
    evaluated: Option<u32>,
}

impl FrameClock {
    pub fn restart(&mut self) {
        *self = Self::default();
    }

    /// Samples since the note started, before this one.
    pub fn elapsed(&self) -> u64 {
        self.elapsed
    }

    /// Advances one sample. Returns the time to evaluate the tricks at if they change on this
    /// sample: every sample in smooth mode, else when a new frame starts. The frame comes from
    /// the time since the note started, so changing the frame rate mid-note just carries on.
    #[inline]
    pub fn tick(&mut self, rate: FrameRate, sample_rate: f32) -> Option<FrameTime> {
        let now = self.elapsed;
        self.elapsed += 1;
        let frame_hz = rate.hz() as f64;
        let seconds = now as f64 / sample_rate as f64;
        let frame = (seconds * frame_hz) as u32;
        if rate == FrameRate::Smooth {
            return Some(FrameTime {
                seconds: seconds as f32,
                frame,
            });
        }
        if self.evaluated == Some(frame) {
            return None;
        }
        self.evaluated = Some(frame);
        Some(FrameTime {
            seconds: (frame as f64 / frame_hz) as f32,
            frame,
        })
    }
}

/// A modulator's phase in cycles: `hz · t` while the rate holds. When the rate changes (a
/// tempo change under a synced rate, or automation) it carries on from where it was instead of
/// jumping to `new hz · t`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Phase {
    /// NaN until the first reading.
    hz: f32,
    /// When the rate last changed, and the phase then.
    since: f32,
    at_since: f32,
}

impl Phase {
    /// A phase that is 0 at `t` seconds into the note.
    pub fn from(t: f32) -> Self {
        Self {
            hz: f32::NAN,
            since: t,
            at_since: 0.0,
        }
    }

    /// The phase at `t` seconds into the note, at `hz` from now on.
    #[inline]
    pub fn at(&mut self, hz: f32, t: f32) -> f32 {
        if self.hz.is_nan() {
            self.hz = hz;
        } else if hz != self.hz {
            self.at_since += self.hz * (t - self.since);
            self.since = t;
            self.hz = hz;
        }
        self.at_since + self.hz * (t - self.since)
    }
}

/// The running phases of a voice's modulators, restarted with each note.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Phases {
    pub sweep: Phase,
    /// Starts when the vibrato does, after its delay.
    pub vibrato: Option<Phase>,
    pub filter_lfo: Phase,
}

impl Default for Phases {
    fn default() -> Self {
        Self {
            sweep: Phase::from(0.0),
            vibrato: None,
            filter_lfo: Phase::from(0.0),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct FrameTime {
    pub seconds: f32,
    /// Frames since the note started.
    pub frame: u32,
}

/// What the tricks do to a voice until the next frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TrickValues {
    /// Frequency factor from the slide, the drum drop and vibrato.
    pub pitch: f32,
    /// Added to every oscillator's pulse width, as a fraction of the range.
    pub pulse_offset: f32,
    /// The sweep wraps the width around, like an overflowing register, instead of stopping.
    pub pulse_wraps: bool,
    /// Replaces every oscillator's waveform.
    pub waveform: Option<Waveform>,
}

impl Default for TrickValues {
    fn default() -> Self {
        Self {
            pitch: 1.0,
            pulse_offset: 0.0,
            pulse_wraps: false,
            waveform: None,
        }
    }
}

pub(crate) fn evaluate(patch: &TricksPatch, time: FrameTime, phases: &mut Phases) -> TrickValues {
    let t = time.seconds;
    let mut pitch = 1.0;

    let slide = &patch.slide;
    if slide.semitones != 0.0 {
        pitch *= glide_in(slide.semitones, slide.time, t);
    }
    let drum = &patch.drum;
    if drum.enabled {
        pitch *= glide_in(drum.drop_semitones, drum.time, t);
    }
    let vibrato = &patch.vibrato;
    if t >= vibrato.delay {
        let phase = phases
            .vibrato
            .get_or_insert(Phase::from(vibrato.delay))
            .at(vibrato.hz, t);
        if vibrato.cents > 0.0 {
            pitch *= (vibrato.cents * triangle(phase) / 1200.0).exp2();
        }
    }

    let sweep = &patch.sweep;
    let phase = phases.sweep.at(sweep.hz, t);
    let pulse_offset = sweep.depth
        * match sweep.mode {
            SweepMode::Off => 0.0,
            SweepMode::Lfo => (TAU * phase).sin(),
            SweepMode::Up => phase.fract(),
            SweepMode::Down => -phase.fract(),
            SweepMode::Bounce => triangle(phase),
        };

    let waveform = if drum.enabled && time.frame < drum.noise_frames as u32 {
        Some(Waveform::Noise)
    } else if !drum.enabled && time.frame < patch.attack_wave.frames as u32 {
        Some(patch.attack_wave.waveform)
    } else {
        None
    };

    TrickValues {
        pitch,
        pulse_offset,
        pulse_wraps: matches!(sweep.mode, SweepMode::Up | SweepMode::Down),
        waveform,
    }
}

/// Frequency factor of a move from `semitones` away to the note over `seconds`, linear in
/// frequency: `seconds` after the start it is 1.
pub(crate) fn glide_in(semitones: f32, seconds: f32, t: f32) -> f32 {
    glide((semitones / 12.0).exp2(), 1.0, t, seconds)
}

/// A straight line from `from` to `to` over `seconds`, `elapsed` seconds in: every slide,
/// drop and portamento.
pub(crate) fn glide(from: f32, to: f32, elapsed: f32, seconds: f32) -> f32 {
    if seconds <= 0.0 {
        return to;
    }
    from + (to - from) * (elapsed / seconds).clamp(0.0, 1.0)
}

/// A triangle of period 1 starting at 0 and rising: 0, 1, 0, -1, 0.
pub(crate) fn triangle(phase: f32) -> f32 {
    1.0 - 4.0 * ((phase + 0.25).rem_euclid(1.0) - 0.5).abs()
}

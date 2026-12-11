//! Changes a voice's pitch and its formants apart from each other, one glottal cycle at a time
//! (pitch-synchronous overlap-add, after Moulines and Charpentier, 1990, and Lent, 1989).
//!
//! A voiced sound is a row of pulses from the vocal folds, each ringing through the throat and
//! mouth. Marks are laid along the input one cycle apart, on the pulses. A grain is the input
//! from the mark before to the mark after under a window, so about one pulse and its ring.
//! Laying the grains out closer together or further apart changes the pitch and leaves the
//! ring, and so the vowel, as it was. Playing each grain faster or slower moves the ring's
//! resonances, the formants, and leaves the pitch to the spacing.
//!
//! The marks follow the tracker's cycle length, and are pulled slowly toward where the
//! signal's energy peaks, so they stay on the pulses without jittering. Where the sound has no
//! pitch the marks go on at a short fixed step and the grains keep their spacing, so only the
//! formant change is heard there. A grain's window rises from the mark before and falls to
//! the mark after, so neighbours add up to the input wherever nothing is changed: an untouched
//! voice comes out as it went in.
//!
//! Every grain is read as it plays, so the only wait is for what a grain reads ahead of the
//! output: the [`latency`](Shifter::latency), one and a half of the longest cycle.

use std::f32::consts::PI;

use crate::delay_line::DelayLine;

use super::tracker::{HIGHEST_HZ, LOWEST_HZ, Reading};

/// How far the pitch and the formants can move, as ratios.
pub const PITCH_RATIO: (f32, f32) = (0.4, 2.6);
pub const FORMANT_RATIO: (f32, f32) = (0.58, 1.73);

/// Grains sounding or waiting at once: about three times the pitch ratio over the formant
/// ratio, at most fourteen.
const MAX_GRAINS: usize = 24;
const WINDOW_POINTS: usize = 512;
/// The step between marks where the sound has no pitch.
const UNVOICED_STEP_SECONDS: f32 = 0.003;
/// A grain is started this many mark steps before its middle, over the formant ratio: its
/// rise can be as long as the longest step between two marks.
const LEAD: f32 = 1.75;
/// The pulse is looked for this share of a cycle either side of a mark, as the peak of the
/// energy in a stretch of [`PULSE_SHARE`] of a cycle either side of each sample.
const LOCK_REACH: f32 = 0.3;
const PULSE_SHARE: f32 = 0.125;
/// A mark further than [`LOCK_SLACK`] of a cycle from the pulse moves [`LOCK_PULL`] of the
/// way there; a closer one stays, so a steady voice gets steady marks.
const LOCK_SLACK: f32 = 0.05;
const LOCK_PULL: f32 = 0.2;
/// The peak must stand this far above the average energy to count as a pulse.
const CONTRAST: f32 = 1.3;
/// A voiced stretch's first mark goes on the pulse, wherever in the cycle that is.
const SEED_REACH: f32 = 0.5;
/// The input may not reach as far as a new mark yet. The pulse is then looked for up to this
/// many cycles earlier.
const CYCLES_BACK: usize = 4;
/// Marks this many of the longest cycle away from where the output reads are laid afresh.
const STALE_CYCLES: f64 = 8.0;
const MARKS_PER_GRAIN: usize = 8;
/// With the pitch unchanged (within a cent) the grains are moved, by at most [`ALIGN`] of a
/// step each, until every one sounds exactly the latency after it was cut.
const UNCHANGED: f32 = 6e-4;
const ALIGN: f32 = 0.02;
/// Grains started per frame at most, to bound the work.
const STARTS_PER_FRAME: usize = 4;

/// How the voice is changed, as ratios: 2 is an octave up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shift {
    pub pitch: f32,
    pub formant: f32,
}

impl Shift {
    pub const NONE: Self = Self {
        pitch: 1.0,
        formant: 1.0,
    };

    fn within_limits(self) -> Self {
        let held = |value: f32, (low, high): (f32, f32)| {
            if value.is_finite() {
                value.clamp(low, high)
            } else {
                1.0
            }
        };
        Self {
            pitch: held(self.pitch, PITCH_RATIO),
            formant: held(self.formant, FORMANT_RATIO),
        }
    }
}

/// A place in the input a grain is cut around.
#[derive(Clone, Copy, Debug, Default)]
struct Mark {
    /// The input frame, fractions allowed.
    at: f64,
    /// Whether the voice had a pitch there: the mark is on a pulse.
    voiced: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct Grain {
    live: bool,
    /// The output frame its middle sounds at.
    centre: f64,
    /// The input frame its middle is cut at.
    mark: f64,
    /// Input frames read per output frame: the formant ratio.
    rate: f32,
    /// How long its window rises before the middle and falls after it, in output frames.
    rise: f32,
    fall: f32,
    gain: f32,
}

pub struct Shifter {
    latency: usize,
    unvoiced_step: f32,
    shortest_cycle: f32,
    longest_cycle: f32,
    /// Frames taken so far; the newest input frame's number is one less.
    frames: u64,
    /// The output frame the next grain's middle sounds at.
    next_centre: f64,
    /// The voice's cycle in frames, while it has a pitch.
    cycle: Option<f32>,
    /// The last four marks, oldest first; `None` before the first grain.
    marks: Option<[Mark; 4]>,
    grains: [Grain; MAX_GRAINS],
    /// The falling half of a Hann window.
    window: Vec<f32>,
    /// Scratch for the energy around each sample while a pulse is looked for.
    energy: Vec<f32>,
}

impl Shifter {
    pub fn new(sample_rate: f32) -> Self {
        let longest_cycle = sample_rate / LOWEST_HZ;
        let window = (0..=WINDOW_POINTS)
            .map(|point| 0.5 + 0.5 * (PI * point as f32 / WINDOW_POINTS as f32).cos())
            .collect();
        Self {
            latency: (1.5 * longest_cycle).ceil() as usize,
            unvoiced_step: (UNVOICED_STEP_SECONDS * sample_rate).round().max(2.0),
            shortest_cycle: sample_rate / HIGHEST_HZ,
            longest_cycle,
            frames: 0,
            next_centre: 0.0,
            cycle: None,
            marks: None,
            grains: [Grain::default(); MAX_GRAINS],
            window,
            energy: vec![0.0; (2.0 * SEED_REACH * longest_cycle) as usize + 8],
        }
    }

    pub fn reset(&mut self) {
        self.frames = 0;
        self.next_centre = 0.0;
        self.cycle = None;
        self.marks = None;
        self.grains = [Grain::default(); MAX_GRAINS];
    }

    /// How many frames late the output is.
    pub fn latency(&self) -> usize {
        self.latency
    }

    /// How long the output can sound after the input stops, in frames: the latency, and the
    /// last grain's end, which is furthest off with the formants at their lowest.
    pub fn tail(&self) -> usize {
        let stretched = 1.5 * (1.0 / FORMANT_RATIO.0 - 1.0);
        self.latency + ((0.5 + stretched) * self.longest_cycle) as usize + 2
    }

    /// How far back the input must be kept, in frames.
    pub fn memory(&self) -> usize {
        self.latency + (4.0 * self.longest_cycle) as usize
    }

    /// Takes the tracker's latest reading of the voice.
    pub fn follow(&mut self, reading: Reading) {
        self.cycle = match reading {
            Reading::Voiced { period } if period.is_finite() => {
                Some(period.clamp(self.shortest_cycle, self.longest_cycle))
            }
            _ => None,
        };
    }

    /// The next output frame. `lines` hold the input, the newest frame pushed last.
    #[inline]
    pub fn next(&mut self, lines: &[DelayLine; 2], shift: Shift) -> [f32; 2] {
        let shift = shift.within_limits();
        let newest = self.frames as i64;
        let now = newest as f64;
        for _ in 0..STARTS_PER_FRAME {
            let step = self.cycle.unwrap_or(self.unvoiced_step);
            let lead = LEAD * step.max(self.unvoiced_step) / shift.formant.min(1.0);
            if self.next_centre - lead as f64 > now {
                break;
            }
            self.start_grain(lines, shift, newest);
        }

        let mut out = [0.0; 2];
        for grain in &mut self.grains {
            if !grain.live {
                continue;
            }
            let along = (now - grain.centre) as f32;
            let through = if along < 0.0 {
                -along / grain.rise
            } else {
                along / grain.fall
            };
            if through >= 1.0 {
                grain.live = along < 0.0;
                continue;
            }
            let place = through * WINDOW_POINTS as f32;
            let point = (place as usize).min(WINDOW_POINTS - 1);
            let blend = place - point as f32;
            let weight = self.window[point] + blend * (self.window[point + 1] - self.window[point]);
            let read_at = grain.mark + (grain.rate * along) as f64;
            let delay = (now - read_at + 1.0) as f32;
            for (channel, line) in lines.iter().enumerate() {
                out[channel] += grain.gain * weight * line.read(delay);
            }
        }
        self.frames += 1;
        out
    }

    fn start_grain(&mut self, lines: &[DelayLine; 2], shift: Shift, newest: i64) {
        let centre = self.next_centre;
        let source = centre - self.latency as f64;
        let [before, mark, after] = self.marks_around(lines, source, newest);
        let rise = ((mark.at - before.at) as f32).max(1.0);
        let fall = ((after.at - mark.at) as f32).max(1.0);
        // A voiced grain is a pulse and its ring: it keeps its length in the input, and the
        // pitch ratio sets how far apart the grains go. Grains laid closer together or played
        // faster carry less energy each, which the gain makes up for. Unpitched grains keep
        // their place and length in the output, whatever the formants do.
        let (pitch, stretch, gain) = if mark.voiced {
            let gain = (shift.formant / shift.pitch).sqrt().clamp(0.5, 1.6);
            (shift.pitch, 1.0 / shift.formant, gain)
        } else {
            (1.0, 1.0, 1.0)
        };
        let mut step = fall / pitch;
        if (pitch - 1.0).abs() < UNCHANGED {
            let off = (mark.at - source) as f32;
            if off.is_finite() {
                step += off.clamp(-ALIGN * fall, ALIGN * fall);
            }
        }
        self.next_centre = centre + step.max(1.0) as f64;
        if let Some(grain) = self.grains.iter_mut().find(|grain| !grain.live) {
            *grain = Grain {
                live: true,
                centre,
                mark: mark.at,
                rate: shift.formant,
                rise: rise * stretch,
                fall: fall * stretch,
                gain,
            };
        }
    }

    /// The mark nearest to `source` with the one before it and the one after, laying new
    /// marks as far as needed.
    fn marks_around(&mut self, lines: &[DelayLine; 2], source: f64, newest: i64) -> [Mark; 3] {
        let far = STALE_CYCLES * self.longest_cycle as f64;
        let mut marks = match self.marks {
            Some(marks) if (marks[2].at - source).abs() < far => marks,
            // The first grain, or marks left far behind: a fresh row with one on `source`.
            _ => std::array::from_fn(|index| Mark {
                at: source + (index as f64 - 2.0) * self.unvoiced_step as f64,
                voiced: false,
            }),
        };
        for _ in 0..MARKS_PER_GRAIN {
            if marks[2].at >= source {
                break;
            }
            let next = self.next_mark(lines, marks[3], newest);
            marks.rotate_left(1);
            marks[3] = next;
        }
        self.marks = Some(marks);
        let nearest = if source - marks[1].at < marks[2].at - source {
            1
        } else {
            2
        };
        [marks[nearest - 1], marks[nearest], marks[nearest + 1]]
    }

    /// The mark after `last`: one cycle on and on the pulse while the voice has a pitch, a
    /// fixed step on while it has none.
    fn next_mark(&mut self, lines: &[DelayLine; 2], last: Mark, newest: i64) -> Mark {
        let Some(cycle) = self.cycle else {
            return Mark {
                at: last.at + self.unvoiced_step as f64,
                voiced: false,
            };
        };
        let at = last.at + cycle as f64;
        let moved = if last.voiced {
            match self.pulse_offset(lines, at, cycle, LOCK_REACH, newest) {
                Some(off) if off.abs() > LOCK_SLACK * cycle => LOCK_PULL * off,
                _ => 0.0,
            }
        } else {
            self.pulse_offset(lines, at, cycle, SEED_REACH, newest)
                .unwrap_or(0.0)
        };
        Mark {
            at: at + moved as f64,
            voiced: true,
        }
    }

    /// How far the pulse is from `at`, looking `reach` cycles either side. Where the input
    /// does not reach that far yet, the pulse is looked for whole cycles earlier. `None`
    /// where no peak stands out.
    fn pulse_offset(
        &mut self,
        lines: &[DelayLine; 2],
        at: f64,
        cycle: f32,
        reach: f32,
        newest: i64,
    ) -> Option<f32> {
        let half = ((PULSE_SHARE * cycle) as i64).max(2);
        let reach = (reach * cycle) as f64;
        let around = (0..=CYCLES_BACK)
            .map(|back| at - back as f64 * cycle as f64)
            .find(|around| around + reach + half as f64 + 2.0 <= newest as f64)?;
        let from = (around - reach).floor() as i64;
        let to = (around + reach).ceil() as i64;
        let count = usize::try_from(to - from + 1).ok()?.min(self.energy.len());
        if count < 5 {
            return None;
        }
        let power = |frame: i64| {
            let delay = (newest - frame + 1).max(1) as usize;
            let sum = lines[0].at(delay) + lines[1].at(delay);
            sum * sum
        };
        let mut energy: f32 = (from - half..=from + half).map(power).sum();
        self.energy[0] = energy;
        for index in 1..count {
            let frame = from + index as i64;
            energy += power(frame + half) - power(frame - half - 1);
            self.energy[index] = energy.max(0.0);
        }
        let energies = &self.energy[..count];
        let peak = (0..count).max_by(|&a, &b| energies[a].total_cmp(&energies[b]))?;
        let mean = energies.iter().sum::<f32>() / count as f32;
        if energies[peak] < CONTRAST * mean || energies[peak] <= 0.0 {
            return None;
        }
        let between = if peak > 0 && peak + 1 < count {
            let (before, here, after) = (energies[peak - 1], energies[peak], energies[peak + 1]);
            let curve = before - 2.0 * here + after;
            if curve < 0.0 {
                (0.5 * (before - after) / curve).clamp(-0.5, 0.5)
            } else {
                0.0
            }
        } else {
            0.0
        };
        let off = ((from + peak as i64) as f64 - around) as f32 + between;
        off.is_finite().then_some(off)
    }
}

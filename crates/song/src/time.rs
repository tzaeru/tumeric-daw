use crate::TempoChange;

/// Musical time in ticks since the start of the song (or of a pattern, for pattern contents).
pub type Tick = u64;

/// Conversion between ticks, beats, bars, seconds and samples along the song's tempo map: the
/// starting tempo, then a step at each [`TempoChange`]. Build one with
/// [`Song::timing`](crate::Song::timing). Queries never allocate, so the engine keeps one on
/// the audio thread; at a constant tempo it holds no allocation at all.
///
/// Every tick maps to exactly one sample, and later ticks never map to earlier samples, so
/// splitting playback into blocks never drops or repeats an event.
#[derive(Clone, Debug, PartialEq)]
pub struct Timing {
    pub ticks_per_beat: u32,
    pub beats_per_bar: u32,
    start_bpm: f64,
    /// One per tempo change, sorted by tick; empty at a constant tempo.
    steps: Vec<Step>,
    /// The shortest tick anywhere in the song, at its fastest tempo.
    shortest_tick_seconds: f64,
}

/// A tempo change with the time at which it happens.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Step {
    tick: Tick,
    bpm: f64,
    /// Seconds from the start of the song to `tick`.
    seconds: f64,
}

/// A position split into zero-based bar, beat within the bar and tick within the beat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BarPosition {
    pub bar: u64,
    pub beat: u32,
    pub tick: u32,
}

/// 120 bpm in 4/4 at the default resolution, as in [`Song::new`](crate::Song::new).
impl Default for Timing {
    fn default() -> Self {
        Self::constant(120.0, crate::DEFAULT_TICKS_PER_BEAT, 4)
    }
}

impl Timing {
    /// A constant tempo.
    pub const fn constant(bpm: f64, ticks_per_beat: u32, beats_per_bar: u32) -> Self {
        Self {
            ticks_per_beat,
            beats_per_bar,
            start_bpm: bpm,
            steps: Vec::new(),
            shortest_tick_seconds: seconds_per_tick(bpm, ticks_per_beat),
        }
    }

    /// `bpm` from the start, stepping to each change's tempo at its tick. Changes a valid
    /// song cannot hold (out of order, at tick 0, or a tempo that is not positive and finite)
    /// are skipped, so even unvalidated data converts without panicking.
    pub fn new(bpm: f64, ticks_per_beat: u32, beats_per_bar: u32, changes: &[TempoChange]) -> Self {
        let mut timing = Self::constant(bpm, ticks_per_beat, beats_per_bar);
        let mut steps = Vec::with_capacity(changes.len());
        let mut current = timing.start_segment();
        for change in changes {
            if change.tick <= current.tick || !(change.bpm > 0.0 && change.bpm.is_finite()) {
                continue;
            }
            // The same expression `ticks_to_seconds` evaluates, so the times stay monotonic
            // across the step.
            let seconds = timing.segment_seconds(&current, change.tick as f64);
            current = Step {
                tick: change.tick,
                bpm: change.bpm,
                seconds,
            };
            steps.push(current);
            let tick_seconds = seconds_per_tick(change.bpm, ticks_per_beat);
            if tick_seconds < timing.shortest_tick_seconds {
                timing.shortest_tick_seconds = tick_seconds;
            }
        }
        timing.steps = steps;
        timing
    }

    /// The tempo at `tick`; a change applies from its own tick on.
    pub fn bpm_at(&self, tick: f64) -> f64 {
        self.segment_at_tick(tick).bpm
    }

    /// The tempo at `sample`; a change applies from its own sample on, so a block that
    /// starts there plays entirely at the new tempo.
    pub fn bpm_at_sample(&self, sample: u64, sample_rate: f64) -> f64 {
        let index = self
            .steps
            .partition_point(|s| step_sample(s, sample_rate) <= sample);
        self.segment(index).bpm
    }

    /// The sample of the first tempo change after `sample`, if any.
    pub fn next_change_sample(&self, sample: u64, sample_rate: f64) -> Option<u64> {
        let index = self
            .steps
            .partition_point(|s| step_sample(s, sample_rate) <= sample);
        self.steps.get(index).map(|s| step_sample(s, sample_rate))
    }

    /// Samples per tick at the fastest tempo in the song: the shortest a tick gets. NaN if
    /// the starting tempo is.
    pub fn min_samples_per_tick(&self, sample_rate: f64) -> f64 {
        self.shortest_tick_seconds * sample_rate
    }

    pub fn ticks_to_seconds(&self, ticks: f64) -> f64 {
        self.segment_seconds(&self.segment_at_tick(ticks), ticks)
    }

    pub fn seconds_to_ticks(&self, seconds: f64) -> f64 {
        let index = self.steps.partition_point(|s| s.seconds <= seconds);
        let segment = self.segment(index);
        segment.tick as f64
            + (seconds - segment.seconds) / seconds_per_tick(segment.bpm, self.ticks_per_beat)
    }

    pub fn ticks_to_samples(&self, ticks: f64, sample_rate: f64) -> f64 {
        self.ticks_to_seconds(ticks) * sample_rate
    }

    pub fn samples_to_ticks(&self, samples: f64, sample_rate: f64) -> f64 {
        self.seconds_to_ticks(samples / sample_rate)
    }

    /// The sample on which an event at `tick` happens.
    pub fn tick_to_sample(&self, tick: Tick, sample_rate: f64) -> u64 {
        self.ticks_to_samples(tick as f64, sample_rate).round() as u64
    }

    /// The samples a loop from tick `start` to tick `end` covers, as a half-open range: from
    /// the start's sample, for the loop's duration rounded to whole samples (at least one), so
    /// every pass of the loop lasts the same number of samples.
    pub fn loop_samples(&self, start: Tick, end: Tick, sample_rate: f64) -> std::ops::Range<u64> {
        let first = self.tick_to_sample(start, sample_rate);
        let duration = self.ticks_to_samples(end as f64, sample_rate)
            - self.ticks_to_samples(start as f64, sample_rate);
        let length = if duration.is_finite() {
            (duration.round() as u64).max(1)
        } else {
            1
        };
        first..first.saturating_add(length)
    }

    pub fn ticks_per_bar(&self) -> Tick {
        self.ticks_per_beat as Tick * self.beats_per_bar as Tick
    }

    pub fn position(&self, tick: Tick) -> BarPosition {
        let per_beat = self.ticks_per_beat.max(1) as Tick;
        let per_bar = self.ticks_per_bar().max(1);
        BarPosition {
            bar: tick / per_bar,
            beat: ((tick % per_bar) / per_beat) as u32,
            tick: (tick % per_beat) as u32,
        }
    }

    fn start_segment(&self) -> Step {
        Step {
            tick: 0,
            bpm: self.start_bpm,
            seconds: 0.0,
        }
    }

    /// Segment `index`: 0 is the start, `i` the segment the `i`-th change begins.
    fn segment(&self, index: usize) -> Step {
        match index {
            0 => self.start_segment(),
            i => self.steps[i - 1],
        }
    }

    fn segment_at_tick(&self, ticks: f64) -> Step {
        self.segment(self.steps.partition_point(|s| s.tick as f64 <= ticks))
    }

    fn segment_seconds(&self, segment: &Step, ticks: f64) -> f64 {
        segment.seconds
            + (ticks - segment.tick as f64) * seconds_per_tick(segment.bpm, self.ticks_per_beat)
    }
}

const fn seconds_per_tick(bpm: f64, ticks_per_beat: u32) -> f64 {
    60.0 / (bpm * ticks_per_beat as f64)
}

/// The sample a change happens on: what `tick_to_sample` gives for its tick.
fn step_sample(step: &Step, sample_rate: f64) -> u64 {
    (step.seconds * sample_rate).round() as u64
}

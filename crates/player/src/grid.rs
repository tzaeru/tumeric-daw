//! Snapping musical time to a grid.

use song::{Tick, Timing};

/// Grid resolution for drawing and moving notes, clips and automation points.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Snap {
    Bar,
    /// A quarter note in x/4 time.
    Beat,
    Eighth,
    #[default]
    Sixteenth,
    ThirtySecond,
    /// Sixteenth-note triplets: six to the beat.
    SixteenthTriplet,
    /// No snapping: single ticks.
    Off,
}

impl Snap {
    pub const ALL: [Snap; 7] = [
        Snap::Bar,
        Snap::Beat,
        Snap::Eighth,
        Snap::Sixteenth,
        Snap::ThirtySecond,
        Snap::SixteenthTriplet,
        Snap::Off,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Snap::Bar => "Bar",
            Snap::Beat => "1/4",
            Snap::Eighth => "1/8",
            Snap::Sixteenth => "1/16",
            Snap::ThirtySecond => "1/32",
            Snap::SixteenthTriplet => "1/16T",
            Snap::Off => "Off",
        }
    }

    /// The grid step in ticks, at least 1.
    pub fn step(self, timing: &Timing) -> Tick {
        let beat = timing.ticks_per_beat as Tick;
        let step = match self {
            Snap::Bar => timing.ticks_per_bar(),
            Snap::Beat => beat,
            Snap::Eighth => beat / 2,
            Snap::Sixteenth => beat / 4,
            Snap::ThirtySecond => beat / 8,
            Snap::SixteenthTriplet => beat / 6,
            Snap::Off => 1,
        };
        step.max(1)
    }
}

/// The grid line at or before `tick`; negative positions snap to 0.
pub fn floor(tick: f64, step: Tick) -> Tick {
    let step = step.max(1) as f64;
    ((tick.max(0.0) / step).floor() * step) as Tick
}

/// The nearest grid line; negative positions snap to 0.
pub fn round(tick: f64, step: Tick) -> Tick {
    let step = step.max(1) as f64;
    ((tick.max(0.0) / step).round() * step) as Tick
}

/// A signed tick offset rounded to whole grid steps, for dragging by a delta.
pub fn round_delta(delta: f64, step: Tick) -> i64 {
    let step = step.max(1) as f64;
    ((delta / step).round() * step) as i64
}

/// A note start at `tick` on the nearest grid line inside a pattern of `length`: one that
/// rounds to the pattern's end belongs to its next pass, and wraps to 0.
pub fn quantize(tick: f64, step: Tick, length: Tick) -> Tick {
    let start = round(tick, step);
    if start >= length {
        start % length.max(1)
    } else {
        start
    }
}

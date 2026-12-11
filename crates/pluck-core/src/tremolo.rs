//! Tremolo picking: the clock that plucks a held note again and again, alternating down- and
//! up-strokes, each a little late and a little louder or softer when humanized.

use fx_core::rng::Rng;

/// An up-stroke catches the string with the other side of the plectrum: a little darker and
/// softer than a down-stroke.
pub const UP_BRIGHTNESS: f32 = 0.75;
pub const UP_LEVEL: f32 = 0.85;
/// At full Humanize a stroke comes up to this share of an interval late...
const LATE: f32 = 0.12;
/// ...but never later than this.
pub const MAX_LATE_SECONDS: f32 = 0.02;
/// ...and its level varies by up to this factor either way.
const LEVEL_SPREAD: f32 = 0.25;

/// One stroke the clock asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Due {
    /// Samples from the start of the block.
    pub offset: usize,
    pub up: bool,
    /// The humanized level factor.
    pub level: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Clock {
    /// Samples from the start of the current block to the next grid point.
    grid: f64,
    /// The next stroke's humanizing delay after its grid point, and its level, drawn a stroke
    /// ahead so that the plectrum's mute knows when it lands.
    late: f64,
    level: f32,
    /// Strokes played since the note started; the note-on is stroke 0, a down-stroke.
    count: u32,
    rng: Rng,
}

impl Clock {
    pub fn new(seed: u32) -> Self {
        Self {
            grid: f64::INFINITY,
            late: 0.0,
            level: 1.0,
            count: 0,
            rng: Rng::new(seed),
        }
    }

    /// Samples from the start of the block to where the next stroke lands.
    pub fn until_next(&self) -> f64 {
        self.grid + self.late
    }

    /// The note was (re)struck now: the next stroke is one `interval` away.
    pub fn restart(&mut self, interval: f64, humanize: f32, sample_rate: f32) {
        self.grid = interval;
        self.count = 0;
        self.draw(interval, humanize, sample_rate);
    }

    fn draw(&mut self, interval: f64, humanize: f32, sample_rate: f32) {
        let late = (humanize * LATE * self.rng.next_unit()) as f64 * interval;
        self.late = late.min((MAX_LATE_SECONDS * sample_rate) as f64);
        self.level = 1.0 + humanize * LEVEL_SPREAD * self.rng.next_bipolar();
    }

    /// Calls `stroke` for every stroke due in the next `samples`, then moves on by them.
    /// `interval` is in samples and may change between blocks; a shorter one takes over at
    /// once.
    pub fn advance(
        &mut self,
        samples: usize,
        interval: f64,
        humanize: f32,
        sample_rate: f32,
        mut stroke: impl FnMut(Due),
    ) {
        self.grid = self.grid.min(interval);
        while self.grid + self.late < samples as f64 {
            self.count = self.count.wrapping_add(1);
            stroke(Due {
                offset: (self.grid + self.late) as usize,
                up: self.count % 2 == 1,
                level: self.level,
            });
            self.grid += interval.max(1.0);
            self.draw(interval, humanize, sample_rate);
        }
        self.grid -= samples as f64;
    }
}

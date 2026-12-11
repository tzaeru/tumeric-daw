//! Reading a zone's sample at fractional positions: 4-point Hermite interpolation from the file
//! or, when reading fast, from a band-limited copy, loop wrapping with a crossfaded seam, and a
//! short fade at the region's end.

use crate::loader::Region;
use crate::mipmap::level_for;
use crate::sample::{Frames, SampleData};

/// Length of the fade before the region's end, so a cut-off sample never clicks.
pub const END_FADE_SECONDS: f64 = 0.002;

/// A view of one zone's audio for one voice.
#[derive(Clone, Copy)]
pub struct Reader<'a> {
    frames: &'a Frames,
    /// What `interpolate` reads: `frames`, or the copy at 1/2^`shift` of their rate.
    level: &'a Frames,
    shift: u32,
    transients: &'a [usize],
    region: Region,
    /// Whether the voice still wraps at the loop end (see `voice.rs` for when it stops).
    looping: bool,
    end_fade: f64,
}

impl<'a> Reader<'a> {
    /// A reader for playback at `speed` file frames per output sample.
    pub fn new(sample: &'a SampleData, region: Region, looping: bool, speed: f64) -> Self {
        let span = (region.end - region.start) as f64;
        let levels = sample.levels();
        let level = level_for(speed, levels.len());
        Self {
            frames: &sample.frames,
            level: match level {
                0 => &sample.frames,
                k => &levels[k - 1],
            },
            shift: level as u32,
            transients: &sample.transients,
            region,
            looping: looping && region.looped.is_some(),
            end_fade: (END_FADE_SECONDS * sample.sample_rate as f64)
                .min(span / 2.0)
                .max(1.0),
        }
    }

    /// The first transient after `position` that playback will reach. While looping, positions
    /// are unwrapped: past the loop's last transient comes its first one, a loop length on.
    pub fn transient_after(&self, position: f64) -> Option<f64> {
        let after = |from: f64, limit: usize| {
            let index = self.transients.partition_point(|&t| t as f64 <= from);
            self.transients
                .get(index)
                .filter(|&&t| t < limit)
                .map(|&t| t as f64)
        };
        match self.region.looped {
            Some(l) if self.looping => {
                let wrapped = self.wrap(position);
                let offset = position - wrapped;
                after(wrapped, l.end).map(|t| t + offset).or_else(|| {
                    after(l.start as f64 - 0.5, l.end).map(|t| t + offset + l.frames() as f64)
                })
            }
            _ => after(position, self.region.end),
        }
    }

    pub fn is_looping(&self) -> bool {
        self.looping
    }

    /// From now on, plays on past the loop end.
    pub fn leave_loop(&mut self) {
        self.looping = false;
    }

    /// Whether a position lies where the loop's seam crossfade is under way: leaving the loop
    /// there would drop the crossfade halfway.
    pub fn in_seam(&self, position: f64) -> bool {
        match self.region.looped {
            Some(l) if self.looping && l.crossfade > 0 => {
                position >= (l.end - l.crossfade) as f64 && position < l.end as f64
            }
            _ => false,
        }
    }

    /// Moves a position that ran past the loop end back into the loop.
    pub fn wrap(&self, position: f64) -> f64 {
        match self.region.looped {
            Some(l) if self.looping && position >= l.end as f64 => {
                l.start as f64 + (position - l.start as f64) % l.frames() as f64
            }
            _ => position,
        }
    }

    /// Whether a position lies past everything this voice will play.
    pub fn is_past_end(&self, position: f64) -> bool {
        !self.looping && position >= self.region.end as f64
    }

    /// One frame by index, wrapped like positions, silent outside the file.
    pub fn frame(&self, index: i64) -> [f32; 2] {
        self.frames.at(self.wrap_index(index))
    }

    /// A frame index moved back into the loop like positions are.
    fn wrap_index(&self, index: i64) -> i64 {
        match self.region.looped {
            Some(l) if self.looping && index >= l.end as i64 => {
                l.start as i64 + (index - l.start as i64) % l.frames() as i64
            }
            _ => index,
        }
    }

    /// Frame `index` of the copy being read. Wrapping happens in file frames; a copy's frame
    /// that wraps lands on the copy's frame nearest to where the file's frame lands.
    fn level_frame(&self, index: i64) -> [f32; 2] {
        if self.shift == 0 {
            return self.frame(index);
        }
        let wrapped = self.wrap_index(index << self.shift);
        let half = 1i64 << (self.shift - 1);
        self.level.at((wrapped + half) >> self.shift)
    }

    /// Both channels mixed, for similarity searches.
    pub fn mono(&self, index: i64) -> f32 {
        let [left, right] = self.frame(index);
        0.5 * (left + right)
    }

    /// The sound at a fractional position, with the loop crossfade and the end fade applied.
    pub fn read(&self, position: f64) -> [f32; 2] {
        let mut out = self.interpolate(position);
        match self.region.looped {
            Some(l) if self.looping => {
                let fade_start = (l.end - l.crossfade) as f64;
                if l.crossfade > 0 && position >= fade_start {
                    let before = self.interpolate(position - l.end as f64 + l.lead as f64);
                    let weight = ((position - fade_start) / l.crossfade as f64).min(1.0) as f32;
                    for (o, b) in out.iter_mut().zip(before) {
                        *o += (b - *o) * weight;
                    }
                }
            }
            _ => {
                let to_end = self.region.end as f64 - position;
                if to_end < self.end_fade {
                    let gain = (to_end / self.end_fade).max(0.0) as f32;
                    out = out.map(|o| o * gain);
                }
            }
        }
        out
    }

    fn interpolate(&self, position: f64) -> [f32; 2] {
        let position = position / (1u64 << self.shift) as f64;
        let base = position.floor();
        let t = (position - base) as f32;
        let i = base as i64;
        let (a, b, c, d) = (
            self.level_frame(i - 1),
            self.level_frame(i),
            self.level_frame(i + 1),
            self.level_frame(i + 2),
        );
        [0, 1].map(|ch| hermite(a[ch], b[ch], c[ch], d[ch], t))
    }
}

/// 4-point, 3rd-order Hermite (Catmull-Rom) between `b` and `c`.
fn hermite(a: f32, b: f32, c: f32, d: f32, t: f32) -> f32 {
    let c1 = 0.5 * (c - a);
    let c2 = a - 2.5 * b + 2.0 * c - 0.5 * d;
    let c3 = 0.5 * (d - a) + 1.5 * (b - c);
    ((c3 * t + c2) * t + c1) * t + b
}

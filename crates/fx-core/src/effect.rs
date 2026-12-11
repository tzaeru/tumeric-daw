//! The interface every Tumeric effect implements, so one plugin wrapper fits them all.

use std::ops::RangeInclusive;

use crate::tempo::DEFAULT_BPM;

/// What an effect needs from the host's transport for one block.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transport {
    pub bpm: f32,
    /// Song position at the block's first sample in beats, while the transport plays.
    pub beats: Option<f64>,
}

impl Default for Transport {
    fn default() -> Self {
        Self {
            bpm: DEFAULT_BPM,
            beats: None,
        }
    }
}

impl Transport {
    pub fn at_tempo(bpm: f32) -> Self {
        Self { bpm, beats: None }
    }

    /// The transport `frames` later at `sample_rate`: the same tempo, the song position moved
    /// on. For the later parts of a block processed in parts.
    pub fn advanced(&self, frames: usize, sample_rate: f32) -> Self {
        let beats_per_frame = self.bpm as f64 / 60.0 / sample_rate as f64;
        Self {
            bpm: self.bpm,
            beats: self
                .beats
                .map(|beats| beats + frames as f64 * beats_per_frame),
        }
    }
}

/// Broken input (NaN, infinity) becomes silence, so one bad sample cannot poison an effect's
/// filters and delay lines for good. Every effect reads its input through this.
#[inline]
pub fn finite(sample: f32) -> f32 {
    if sample.is_finite() { sample } else { 0.0 }
}

/// Sample `index` of a sidechain channel through [`finite`]; silence past the end of a short or
/// missing (empty) key.
#[inline]
pub fn key_sample(key: &[f32], index: usize) -> f32 {
    key.get(index).map_or(0.0, |&sample| finite(sample))
}

/// Values this small become zero, so a dying tail fed back into a delay line or filter never
/// turns denormal (slow) on hosts that allow denormals.
#[inline]
pub fn flush_denormal(sample: f32) -> f32 {
    if sample.abs() < 1e-20 { 0.0 } else { sample }
}

/// A setting held to its range. NaN becomes the range's start, so a broken setting cannot
/// poison an effect's state either. Every effect reads its settings through this.
#[inline]
pub fn clamp(value: f32, range: &RangeInclusive<f32>) -> f32 {
    if value.is_nan() {
        *range.start()
    } else {
        value.clamp(*range.start(), *range.end())
    }
}

/// A stereo effect with plain settings.
///
/// Per block the host calls [`set`](Self::set) with the current settings and then
/// [`process`](Self::process); the effect glides to new values itself.
pub trait StereoEffect: Sized + Send + 'static {
    /// Values in the units of the plugin contract.
    type Settings: Default;

    /// May allocate; not for the audio thread.
    fn new(sample_rate: f32) -> Self;

    /// Rebuilds the effect for a new rate, settled and silent. May allocate; not for the audio
    /// thread.
    fn set_sample_rate(&mut self, sample_rate: f32) {
        *self = Self::new(sample_rate);
    }

    /// Silences every internal state. The next `set` jumps instead of gliding.
    fn reset(&mut self);

    fn set(&mut self, settings: &Self::Settings);

    /// Processes `left` and `right` (equal lengths) in place. Broken input samples come out
    /// as silence and leave no trace in the state (see [`finite`]).
    fn process(&mut self, left: &mut [f32], right: &mut [f32], transport: &Transport);

    /// [`process`](Self::process) with a sidechain: `key_left` and `key_right` are another
    /// track's sound for the same frames, read through [`key_sample`]. Effects that listen to a
    /// key override this; the rest ignore the key. Silence in the key must be harmless:
    /// `process` is this with a silent key.
    fn process_keyed(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        key_left: &[f32],
        key_right: &[f32],
        transport: &Transport,
    ) {
        let _ = (key_left, key_right);
        self.process(left, right, transport);
    }

    /// How long the output can keep sounding after the input goes silent, in samples.
    fn tail_samples(&self) -> u32 {
        0
    }

    /// How many samples late the whole output is, dry signal included, for the host to make
    /// up for. Fixed for the life of the effect.
    fn latency_samples(&self) -> u32 {
        0
    }
}

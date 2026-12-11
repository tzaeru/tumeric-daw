//! Decoded audio: mono or stereo frames at the file's own rate, band-limited copies for playing
//! it far above its pitch (built only when a zone needs them), and a peak overview for drawing.

use std::sync::OnceLock;

/// Audio frames. A mono file stays mono, at half the memory, and plays on both channels.
#[derive(Debug, Clone, PartialEq)]
pub enum Frames {
    Mono(Vec<f32>),
    Stereo(Vec<[f32; 2]>),
}

impl Frames {
    pub fn len(&self) -> usize {
        match self {
            Frames::Mono(samples) => samples.len(),
            Frames::Stereo(frames) => frames.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Frame `index` on both channels, silent outside the frames.
    #[inline]
    pub fn at(&self, index: i64) -> [f32; 2] {
        let Ok(index) = usize::try_from(index) else {
            return [0.0; 2];
        };
        match self {
            Frames::Mono(samples) => samples.get(index).map_or([0.0; 2], |&s| [s, s]),
            Frames::Stereo(frames) => frames.get(index).copied().unwrap_or([0.0; 2]),
        }
    }

    /// Both channels mixed at `index`, which must lie inside the frames.
    #[inline]
    pub fn mono(&self, index: usize) -> f32 {
        match self {
            Frames::Mono(samples) => samples[index],
            Frames::Stereo(frames) => 0.5 * (frames[index][0] + frames[index][1]),
        }
    }
}

/// A whole file in memory.
#[derive(Debug, Clone, PartialEq)]
pub struct SampleData {
    pub sample_rate: u32,
    /// The file's channel count.
    pub channels: usize,
    pub frames: Frames,
    pub peaks: Peaks,
    /// Frames where a sound starts (drum hits, plucks), in order. Tempo following keeps them
    /// intact.
    pub transients: Vec<usize>,
    /// `levels[k]` is the sound low-passed and at 1/2^(k+1) of the rate (see `mipmap.rs`).
    levels: OnceLock<Vec<Frames>>,
}

impl SampleData {
    pub fn from_frames(sample_rate: u32, channels: usize, frames: Frames) -> Self {
        let sample_rate = sample_rate.max(1);
        Self {
            peaks: Peaks::of(&frames),
            transients: find_transients(&frames, sample_rate),
            levels: OnceLock::new(),
            sample_rate,
            channels,
            frames,
        }
    }

    pub fn mono(sample_rate: u32, samples: &[f32]) -> Self {
        Self::from_frames(sample_rate, 1, Frames::Mono(samples.to_vec()))
    }

    pub fn seconds(&self) -> f64 {
        self.frames.len() as f64 / self.sample_rate as f64
    }

    /// The band-limited copies; empty until [`build_levels`](Self::build_levels) ran.
    pub fn levels(&self) -> &[Frames] {
        self.levels.get().map_or(&[], Vec::as_slice)
    }

    /// Makes the band-limited copies unless they exist; they take 7/8 of the sample's memory
    /// again. Not for the audio thread, which picks them up as soon as they are there.
    pub fn build_levels(&self) {
        self.levels
            .get_or_init(|| crate::mipmap::build(&self.frames));
    }
}

/// Energy is measured in windows this long.
const TRANSIENT_WINDOW_SECONDS: f64 = 0.0025;
/// A window this many times louder than the average of the windows before it starts a sound.
const TRANSIENT_RISE: f32 = 8.0;
/// Windows averaged for that comparison (20 ms).
const TRANSIENT_HISTORY: usize = 8;
/// Quieter windows than this, relative to the loudest, never start a sound (-40 dB).
const TRANSIENT_FLOOR: f32 = 1e-4;
/// Transients closer together than this count as one.
const TRANSIENT_GAP_SECONDS: f64 = 0.03;

/// Onsets by energy jumps: a short window much louder than the ones just before it, either in
/// full or in its highs (the first difference), which finds hats on top of a kick's tail. The
/// onset is placed at the window's first sample reaching half its peak.
pub fn find_transients(frames: &Frames, rate: u32) -> Vec<usize> {
    let window = ((rate as f64 * TRANSIENT_WINDOW_SECONDS) as usize).max(16);
    let (full, high) = window_energies(frames, window);
    let gap = (rate as f64 * TRANSIENT_GAP_SECONDS) as usize;
    let mut found: Vec<usize> = Vec::new();
    for k in 0..full.energies.len() {
        if !full.rises(k) && !high.rises(k) {
            continue;
        }
        let span = k * window..((k + 1) * window).min(frames.len());
        let peak = span
            .clone()
            .map(|i| frames.mono(i).abs())
            .fold(0.0, f32::max);
        let first = span
            .clone()
            .position(|i| frames.mono(i).abs() >= 0.5 * peak)
            .unwrap_or(0);
        let at = span.start + first;
        if found.last().is_none_or(|&last| at >= last + gap) {
            found.push(at);
        }
    }
    found
}

/// Mean energy of each window of the mono mix and of its first difference, read straight from
/// the frames so a long file needs no copies.
fn window_energies(frames: &Frames, window: usize) -> (WindowEnergy, WindowEnergy) {
    let windows = frames.len().div_ceil(window);
    let mut full = Vec::with_capacity(windows);
    let mut high = Vec::with_capacity(windows);
    let mut previous = if frames.is_empty() {
        0.0
    } else {
        frames.mono(0)
    };
    for k in 0..windows {
        let span = k * window..((k + 1) * window).min(frames.len());
        let length = span.len() as f32;
        let (mut energy, mut high_energy) = (0.0f32, 0.0f32);
        for i in span {
            let sample = frames.mono(i);
            let difference = sample - previous;
            energy += sample * sample;
            high_energy += difference * difference;
            previous = sample;
        }
        full.push(energy / length);
        high.push(high_energy / length);
    }
    (WindowEnergy::new(full), WindowEnergy::new(high))
}

struct WindowEnergy {
    energies: Vec<f32>,
    floor: f32,
}

impl WindowEnergy {
    fn new(energies: Vec<f32>) -> Self {
        let floor = energies.iter().copied().fold(0.0, f32::max) * TRANSIENT_FLOOR;
        Self { energies, floor }
    }

    /// Whether window `k` is loud and much louder than the ones before it.
    fn rises(&self, k: usize) -> bool {
        let energy = self.energies[k];
        let history = &self.energies[k.saturating_sub(TRANSIENT_HISTORY)..k];
        let before = history.iter().sum::<f32>() / history.len().max(1) as f32;
        energy > self.floor && energy > TRANSIENT_RISE * before + 0.1 * self.floor
    }
}

/// Lowest and highest sample (either channel) of equal slices of the file, for waveform drawing.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Peaks {
    pub frames_per_bucket: usize,
    pub buckets: Vec<(f32, f32)>,
}

const PEAK_BUCKETS: usize = 2048;

impl Peaks {
    pub fn of(frames: &Frames) -> Self {
        if frames.is_empty() {
            return Self::default();
        }
        let frames_per_bucket = frames.len().div_ceil(PEAK_BUCKETS);
        let range = |from: usize| -> (f32, f32) {
            let to = (from + frames_per_bucket).min(frames.len());
            match frames {
                Frames::Mono(samples) => samples[from..to]
                    .iter()
                    .fold((f32::MAX, f32::MIN), |(lo, hi), &s| (lo.min(s), hi.max(s))),
                Frames::Stereo(pairs) => pairs[from..to]
                    .iter()
                    .flatten()
                    .fold((f32::MAX, f32::MIN), |(lo, hi), &s| (lo.min(s), hi.max(s))),
            }
        };
        let buckets = (0..frames.len())
            .step_by(frames_per_bucket)
            .map(range)
            .collect();
        Self {
            frames_per_bucket,
            buckets,
        }
    }

    /// Lowest and highest sample between two fractions (0..1) of the file.
    pub fn range(&self, from: f64, to: f64) -> (f32, f32) {
        let count = self.buckets.len();
        if count == 0 {
            return (0.0, 0.0);
        }
        let first = ((from * count as f64).floor() as usize).min(count - 1);
        let last = ((to * count as f64).ceil() as usize).clamp(first + 1, count);
        self.buckets[first..last]
            .iter()
            .fold((f32::MAX, f32::MIN), |(lo, hi), &(a, b)| {
                (lo.min(a), hi.max(b))
            })
    }
}

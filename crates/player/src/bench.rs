//! The effect test bench's analysis state: rolling histories of the probed track's chain
//! input and output, their spectra and levels.

use crate::analyser::{History, Level, Spectrum};
use engine::ProbeFrame;

/// Samples kept per signal: enough for the largest FFT and the longest scope window.
const HISTORY: usize = 1 << 16;

pub const FFT_SIZES: [usize; 4] = [2048, 4096, 8192, 16384];

pub struct Bench {
    pub pre: History,
    pub post: History,
    pub pre_spectrum: Spectrum,
    pub post_spectrum: Spectrum,
    pub pre_level: Level,
    pub post_level: Level,
    /// Fraction of the previous spectrum kept per update.
    pub smoothing: f32,
    pub scope_ms: f32,
    /// Shift the input trace by the chain's latency so it lines up with the output.
    pub align_latency: bool,
    /// Stop updating the displays (the audio keeps running).
    pub frozen: bool,
    pub show_pre: bool,
    pub show_post: bool,
    pub frames: Vec<ProbeFrame>,
    sample_rate: f32,
}

impl Bench {
    pub fn new(sample_rate: f32) -> Self {
        let fft_size = 8192;
        Self {
            pre: History::new(HISTORY),
            post: History::new(HISTORY),
            pre_spectrum: Spectrum::new(fft_size, sample_rate),
            post_spectrum: Spectrum::new(fft_size, sample_rate),
            pre_level: Level::default(),
            post_level: Level::default(),
            smoothing: 0.6,
            scope_ms: 10.0,
            align_latency: true,
            frozen: false,
            show_pre: true,
            show_post: true,
            frames: Vec::with_capacity(engine::PROBE_FRAMES),
            sample_rate,
        }
    }

    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    pub fn fft_size(&self) -> usize {
        self.pre_spectrum.size()
    }

    pub fn set_fft_size(&mut self, size: usize) {
        if size != self.fft_size() {
            self.pre_spectrum = Spectrum::new(size, self.sample_rate);
            self.post_spectrum = Spectrum::new(size, self.sample_rate);
        }
    }

    /// Forgets everything, e.g. when the probe moves to another track.
    pub fn reset(&mut self) {
        self.pre.clear();
        self.post.clear();
        self.pre_spectrum.reset();
        self.post_spectrum.reset();
        self.pre_level = Level::default();
        self.post_level = Level::default();
    }

    /// Takes in the probe frames in `self.frames` that arrived over `seconds`.
    pub fn ingest(&mut self, seconds: f32) {
        let mut peaks = [0.0f32; 2];
        let mut squares = [0.0f64; 2];
        for frame in &self.frames {
            for (i, [l, r]) in [frame.pre, frame.post].into_iter().enumerate() {
                peaks[i] = peaks[i].max(l.abs()).max(r.abs());
                squares[i] += 0.5 * (l as f64 * l as f64 + r as f64 * r as f64);
            }
            if !self.frozen {
                self.pre.push(0.5 * (frame.pre[0] + frame.pre[1]));
                self.post.push(0.5 * (frame.post[0] + frame.post[1]));
            }
        }
        if self.frozen {
            return;
        }
        let count = self.frames.len().max(1) as f64;
        let rms = squares.map(|s| (s / count).sqrt() as f32);
        self.pre_level.update(peaks[0], rms[0], seconds);
        self.post_level.update(peaks[1], rms[1], seconds);
    }

    /// Recomputes both spectra from the newest samples.
    pub fn update_spectra(&mut self) {
        if self.frozen {
            return;
        }
        self.pre_spectrum.update(&self.pre, self.smoothing);
        self.post_spectrum.update(&self.post, self.smoothing);
    }
}

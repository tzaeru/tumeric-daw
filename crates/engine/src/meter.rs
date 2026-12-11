//! Level meters and the oscilloscope ring, written by the audio thread and read by the GUI.

use std::sync::atomic::{AtomicU32, Ordering};

/// Peak and RMS per channel (left, right), as linear amplitudes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MeterReading {
    /// Highest absolute sample since the previous reading.
    pub peak: [f32; 2],
    /// RMS over roughly the last 300 ms.
    pub rms: [f32; 2],
}

impl MeterReading {
    pub fn max_peak(&self) -> f32 {
        self.peak[0].max(self.peak[1])
    }
}

/// Shared meter values stored as `f32` bits.
#[derive(Default)]
pub(crate) struct Meter {
    peak: [AtomicU32; 2],
    rms: [AtomicU32; 2],
}

impl Meter {
    /// Reads the meter and resets the held peak.
    pub fn take(&self) -> MeterReading {
        let peak = |c: &AtomicU32| f32::from_bits(c.swap(0, Ordering::AcqRel));
        let rms = |c: &AtomicU32| f32::from_bits(c.load(Ordering::Acquire));
        MeterReading {
            peak: self.peak.each_ref().map(peak),
            rms: self.rms.each_ref().map(rms),
        }
    }
}

/// Audio-thread smoothing state for one [`Meter`].
pub(crate) struct MeterState {
    mean_square: [f32; 2],
    decay_per_sample: f32,
}

impl MeterState {
    pub fn new(sample_rate: f64) -> Self {
        const WINDOW_SECONDS: f64 = 0.3;
        Self {
            mean_square: [0.0; 2],
            decay_per_sample: (-1.0 / (WINDOW_SECONDS * sample_rate)).exp() as f32,
        }
    }

    pub fn update(&mut self, meter: &Meter, left: &[f32], right: &[f32]) {
        self.update_scaled(meter, left, right, [1.0, 1.0]);
    }

    /// [`update`](Self::update) for `left` and `right` times `gains`, without scaling them.
    pub fn update_scaled(&mut self, meter: &Meter, left: &[f32], right: &[f32], gains: [f32; 2]) {
        if left.is_empty() {
            return;
        }
        let decay = self.decay_per_sample.powi(left.len() as i32);
        for (channel, samples) in [left, right].into_iter().enumerate() {
            let mut peak = 0.0f32;
            let mut sum = 0.0f32;
            for &s in samples {
                peak = peak.max(s.abs());
                sum += s * s;
            }
            let gain = gains[channel].abs();
            peak *= gain;
            sum *= gain * gain;
            // One NaN would stay in the running mean forever.
            if !peak.is_finite() || !sum.is_finite() {
                continue;
            }
            // Positive floats order like their bit patterns, so an integer max works.
            meter.peak[channel].fetch_max(peak.to_bits(), Ordering::AcqRel);
            let mean = sum / samples.len() as f32;
            let ms = &mut self.mean_square[channel];
            *ms = *ms * decay + mean * (1.0 - decay);
            meter.rms[channel].store(ms.sqrt().to_bits(), Ordering::Release);
        }
    }
}

/// One frame of the probed track (see `EngineHandle::set_probe`): the source's output before
/// the effect chain, and the chain's output before the fader, mute and solo.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ProbeFrame {
    pub pre: [f32; 2],
    pub post: [f32; 2],
}

/// Number of recent frames the probe ring holds (about 0.7 s at 48 kHz).
pub const PROBE_FRAMES: usize = 1 << 15;

/// Pushes probe frames; frames that do not fit are dropped until the GUI drains the ring.
pub(crate) fn write_probe(
    producer: &mut rtrb::Producer<ProbeFrame>,
    [pre_left, pre_right]: [&[f32]; 2],
    [post_left, post_right]: [&[f32]; 2],
) {
    let count = pre_left.len().min(producer.slots());
    if let Ok(chunk) = producer.write_chunk_uninit(count) {
        let pre = pre_left.iter().zip(pre_right);
        let post = post_left.iter().zip(post_right);
        chunk.fill_from_iter(pre.zip(post).map(|((&a, &b), (&c, &d))| ProbeFrame {
            pre: [a, b],
            post: [c, d],
        }));
    }
}

/// Number of recent master frames the scope ring holds (about 0.7 s at 48 kHz).
pub const SCOPE_FRAMES: usize = 1 << 15;

/// Pushes master frames; frames that do not fit are dropped until the GUI drains the ring.
pub(crate) fn write_scope(producer: &mut rtrb::Producer<[f32; 2]>, left: &[f32], right: &[f32]) {
    let count = left.len().min(producer.slots());
    if let Ok(chunk) = producer.write_chunk_uninit(count) {
        chunk.fill_from_iter(left.iter().zip(right).map(|(&l, &r)| [l, r]));
    }
}

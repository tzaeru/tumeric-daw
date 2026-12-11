//! Shared helpers for the effect tests: run a `StereoEffect` the way the plugin wrapper does and
//! measure what comes out.

use analysis::{rms, sine};
use fx_core::effect::{StereoEffect, Transport};

pub const RATE: f32 = 48_000.0;
/// Host block size: settings are applied before every block.
pub const BLOCK: usize = 256;

/// Processes `left`/`right` block by block with `settings`; returns the output.
pub fn run<E: StereoEffect>(
    effect: &mut E,
    settings: &E::Settings,
    left: &[f32],
    right: &[f32],
    transport: &Transport,
) -> [Vec<f32>; 2] {
    let mut output = [left.to_vec(), right.to_vec()];
    let [l, r] = &mut output;
    for (l, r) in l.chunks_mut(BLOCK).zip(r.chunks_mut(BLOCK)) {
        effect.set(settings);
        effect.process(l, r, transport);
    }
    output
}

/// [`run`] with the same input on both channels and the same key on both sidechain channels,
/// through `process_keyed`, at 120 BPM.
pub fn run_keyed<E: StereoEffect>(
    effect: &mut E,
    settings: &E::Settings,
    input: &[f32],
    key: &[f32],
) -> [Vec<f32>; 2] {
    let mut output = [input.to_vec(), input.to_vec()];
    let [l, r] = &mut output;
    let blocks = l.chunks_mut(BLOCK).zip(r.chunks_mut(BLOCK));
    for ((l, r), key) in blocks.zip(key.chunks(BLOCK)) {
        effect.set(settings);
        effect.process_keyed(l, r, key, key, &Transport::default());
    }
    output
}

/// [`run`] with the same input on both channels, at 120 BPM.
pub fn run_mono<E: StereoEffect>(
    effect: &mut E,
    settings: &E::Settings,
    input: &[f32],
) -> [Vec<f32>; 2] {
    run(effect, settings, input, input, &Transport::default())
}

/// A single 1.0 at the first sample.
pub fn impulse(len: usize) -> Vec<f32> {
    let mut signal = vec![0.0; len];
    signal[0] = 1.0;
    signal
}

/// A Hann-windowed sine burst of `burst` samples at the start of `len` samples of silence.
pub fn burst(hz: f32, burst: usize, len: usize) -> Vec<f32> {
    let mut signal = sine(hz, 0.5, burst, RATE);
    for (i, sample) in signal.iter_mut().enumerate() {
        let x = i as f32 / burst as f32;
        *sample *= 0.5 - 0.5 * (std::f32::consts::TAU * x).cos();
    }
    signal.resize(len, 0.0);
    signal
}

pub fn window_rms(signal: &[f32], start: usize, len: usize) -> f32 {
    rms(&signal[start..(start + len).min(signal.len())])
}

/// The first sample louder than `threshold`.
pub fn onset(signal: &[f32], threshold: f32) -> Option<usize> {
    signal.iter().position(|s| s.abs() > threshold)
}

/// The last sample louder than -60 dB in either channel.
pub fn last_audible(output: &[Vec<f32>; 2]) -> usize {
    output
        .iter()
        .filter_map(|channel| channel.iter().rposition(|s| s.abs() > 1e-3))
        .max()
        .unwrap()
}

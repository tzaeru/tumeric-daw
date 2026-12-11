//! Samples, zones and kits for the integration tests.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use sampler_core::{Kit, LoadedKit, SampleData, Zone};

pub const HOST_RATE: f32 = 48_000.0;

/// `seconds` of a sine at `hz`, peak 0.5.
pub fn sine(hz: f32, seconds: f32, rate: u32) -> Arc<SampleData> {
    let frames = (seconds * rate as f32) as usize;
    Arc::new(SampleData::mono(
        rate,
        &analysis::sine(hz, 0.5, frames, rate as f32),
    ))
}

pub fn zone(file: &str, key: u8) -> Zone {
    Zone {
        name: file.into(),
        file: file.into(),
        key_lo: key,
        key_hi: key,
        root: key,
        ..Zone::default()
    }
}

/// A zone on every key, with its root at middle C.
pub fn all_keys(file: &str) -> Zone {
    Zone {
        key_lo: 0,
        key_hi: 127,
        ..zone(file, 60)
    }
}

/// A loaded kit numbered after every kit made before it, so it replaces them when sent.
pub fn kit(zones: Vec<Zone>, files: &[(&str, Arc<SampleData>)]) -> Arc<LoadedKit> {
    static GENERATION: AtomicU64 = AtomicU64::new(1);
    let mut loaded = LoadedKit::from_samples(&Kit { zones }, files);
    loaded.generation = GENERATION.fetch_add(1, Ordering::Relaxed);
    Arc::new(loaded)
}

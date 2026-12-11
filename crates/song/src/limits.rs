//! The ranges [`Song::validate`](crate::Song::validate) accepts. They keep every computation
//! on song data (ticks to samples, clip ends, the sequencer's windows) far from overflow.

use crate::Tick;
use std::ops::RangeInclusive;

/// The largest tick anywhere in a song: about 1.1e12, some 180 years at 120 bpm and the default
/// 96 ticks per beat.
pub const MAX_TICK: Tick = 1 << 40;
pub const TICKS: RangeInclusive<Tick> = 0..=MAX_TICK;
pub const BPM: RangeInclusive<f64> = 1.0..=999.0;
/// Tempo changes in one song: enough to approximate tempo ramps with steps.
pub const MAX_TEMPO_CHANGES: usize = 10_000;
pub const TICKS_PER_BEAT: RangeInclusive<u32> = 1..=3840;
pub const BEATS_PER_BAR: RangeInclusive<u32> = 1..=64;
pub const REPEATS: RangeInclusive<u32> = 1..=10_000;
pub const VOLUME_DB: RangeInclusive<f32> = -144.0..=24.0;
pub const PAN: RangeInclusive<f32> = -1.0..=1.0;
pub const VELOCITY: RangeInclusive<f32> = 0.0..=1.0;
/// Test-signal peak level; 1.0 is full scale.
pub const AMPLITUDE: RangeInclusive<f32> = 0.0..=4.0;
pub const MAX_SIGNAL_HZ: f32 = 100_000.0;
/// Sweep ends and impulse rates.
pub const SIGNAL_HZ: RangeInclusive<f32> = 0.001..=MAX_SIGNAL_HZ;
pub const SWEEP_SECONDS: RangeInclusive<f32> = 0.001..=3600.0;
/// Characters in a plugin slot's label.
pub const MAX_LABEL_CHARS: usize = 120;
/// A track's layer name, which goes into file names.
pub const MAX_LAYER_CHARS: usize = 32;
/// Note velocity lanes (Music Maker's "Velocity scale"): a scale for the drawn velocity, 1.0
/// leaving it as drawn.
pub const NOTE_VELOCITY_SCALE: RangeInclusive<f64> = 0.0..=2.0;
/// Note timing lanes: milliseconds a note moves by, earlier (negative) or later.
pub const NOTE_TIMING_MS: RangeInclusive<f64> = -100.0..=100.0;
/// A remembered export's sample rate, Ogg Vorbis quality and MP3 VBR level.
pub const EXPORT_SAMPLE_RATE: RangeInclusive<u32> = 8_000..=192_000;
pub const VORBIS_QUALITY: RangeInclusive<u8> = 0..=10;
pub const MP3_VBR: RangeInclusive<u8> = 0..=9;

use crate::{MAX_BREADTH, NormalizeMode};

/// An inclusive parameter range. Values outside it (or NaN) are clamped by the processor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    pub min: f32,
    pub max: f32,
}

impl Range {
    pub const fn new(min: f32, max: f32) -> Self {
        Self { min, max }
    }

    pub fn clamp(&self, value: f32) -> f32 {
        if value.is_nan() {
            self.min
        } else {
            value.clamp(self.min, self.max)
        }
    }
}

/// Window length in samples, for both Normalize modes.
pub const BREADTH_RANGE: Range = Range::new(1.0, MAX_BREADTH as f32);
pub const BITS_RANGE: Range = Range::new(1.0, 16.0);
pub const LOW_PASS_RANGE: Range = Range::new(200.0, 20_000.0);
pub const HIGH_PASS_RANGE: Range = Range::new(5.0, 2_000.0);
/// Sample-and-hold rate in Hz. The maximum, and any rate at or above the host's sample rate,
/// passes every sample.
pub const RATE_RANGE: Range = Range::new(50.0, 48_000.0);
/// Strengths and the mix.
pub const UNIT_RANGE: Range = Range::new(0.0, 1.0);

/// Every control, read once per frame. Continuous values may change on any frame.
///
/// The default is a clean pass-through: every section off, fully wet, unity gain.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub normalize: NormalizeSettings,
    pub rate: RateSettings,
    pub bittify: BittifySettings,
    pub tone: ToneSettings,
    /// Share of processed signal in the output: 0 is the (latency-aligned) dry input.
    pub mix: f32,
    /// Linear output gain.
    pub output_gain: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            normalize: NormalizeSettings::default(),
            rate: RateSettings::default(),
            bittify: BittifySettings::default(),
            tone: ToneSettings::default(),
            mix: 1.0,
            output_gain: 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NormalizeSettings {
    pub enabled: bool,
    pub mode: NormalizeMode,
    /// Window length in samples; fractional values alternate neighbouring whole lengths.
    pub breadth: f32,
    /// 0 leaves samples unchanged, 1 moves them all the way to the target.
    pub strength: f32,
}

impl Default for NormalizeSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: NormalizeMode::PeakKeep,
            breadth: 4.0,
            strength: 1.0,
        }
    }
}

/// Sample-and-hold down-sampling, before Bittify.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RateSettings {
    pub enabled: bool,
    /// New samples per second; between them the last one repeats. The maximum of
    /// [`RATE_RANGE`](crate::RATE_RANGE) passes every sample.
    pub rate_hz: f32,
}

impl Default for RateSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            rate_hz: 8_000.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BittifySettings {
    pub enabled: bool,
    /// Converter resolution; fractional values give in-between step sizes.
    pub bits: f32,
    /// 0 is the unquantised signal, 1 fully quantised.
    pub strength: f32,
}

impl Default for BittifySettings {
    fn default() -> Self {
        Self {
            enabled: false,
            bits: 8.0,
            strength: 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToneSettings {
    pub enabled: bool,
    pub low_pass_hz: f32,
    pub high_pass_hz: f32,
}

impl Default for ToneSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            low_pass_hz: 20_000.0,
            high_pass_hz: 10.0,
        }
    }
}

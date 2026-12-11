//! Parameter smoothing: fx-core's linear smoother, gliding over 10 ms so knob moves and
//! automation never step the signal.

use fx_core::smoothing::Smoother;

const SMOOTHING_MS: f32 = 10.0;

/// A smoother settled at `value` that glides to each new target over 10 ms.
pub fn ramp(value: f32, sample_rate: f32) -> Smoother {
    Smoother::new(value, sample_rate).with_time(SMOOTHING_MS, sample_rate)
}

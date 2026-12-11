//! Test fixtures for the CLAP host: a polyphonic sine instrument, a gain/clip effect, an echo,
//! a sidechain effect and a delay that reports its latency.
//!
//! The plugins are deliberately trivial so tests can predict their output exactly:
//! - `Test Sine` plays `440 * 2^((key - 69 + transpose) / 12)` Hz at `level * velocity`,
//!   with no envelope, so note on/off timing is visible to the sample.
//! - `Test Gain` multiplies its input by `gain` and then hard-clips at `ceiling`, so two
//!   instances in a chain give different results depending on their order.
//! - `Test Echo` adds one copy of its input `time` seconds later at half level, and reports
//!   that time as its tail.
//! - `Test Key` adds its sidechain input (its second audio input) to its main input, times
//!   `amount`.
//! - `Test Late` passes its input on `delay` samples late and reports that as its latency.
//!
//! No parameter is smoothed: automation changes the output on the exact sample.

use nih_plug::prelude::*;

mod echo;
mod editor;
mod gain;
mod key;
mod late;
mod sine;

pub use echo::TestEcho;
pub use gain::TestGain;
pub use key::TestKey;
pub use late::TestLate;
pub use sine::TestSine;

nih_export_clap!(TestSine, TestGain, TestEcho, TestKey, TestLate);

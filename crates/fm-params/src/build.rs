//! Parameter kinds, with their value texts, for Tumeric FM and the plugins built on its parts
//! (Hybrid, Sub), over fm-core's ranges.

use std::sync::Arc;

use fm_core::limits::{self, Range};
use nih_plug::prelude::*;
use plugin_ui::format::{self, format_milliseconds, parse_milliseconds};

pub fn float(name: impl Into<String>, default: f32, range: Range) -> FloatParam {
    FloatParam::new(
        name,
        default,
        FloatRange::Linear {
            min: range.min,
            max: range.max,
        },
    )
}

pub fn skewed(name: impl Into<String>, default: f32, range: Range, skew: f32) -> FloatParam {
    FloatParam::new(
        name,
        default,
        FloatRange::Skewed {
            min: range.min,
            max: range.max,
            factor: FloatRange::skew_factor(skew),
        },
    )
}

pub fn percent(name: impl Into<String>, default: f32, range: Range) -> FloatParam {
    float(name, default, range)
        .with_unit(" %")
        .with_value_to_string(formatters::v2s_f32_percentage(0))
        .with_string_to_value(formatters::s2v_f32_percentage())
}

/// A time in milliseconds over a range given in seconds.
pub fn time(name: impl Into<String>, seconds: f32, range: Range, skew: f32) -> FloatParam {
    let range = Range::new(range.min * 1000.0, range.max * 1000.0);
    skewed(name, seconds * 1000.0, range, skew)
        .with_step_size(0.1)
        .with_value_to_string(Arc::new(format_milliseconds))
        .with_string_to_value(Arc::new(parse_milliseconds))
}

/// An envelope time, 0 to 30 s with about 200 ms at the middle of the knob.
pub fn milliseconds(name: impl Into<String>, seconds: f32) -> FloatParam {
    time(name, seconds, limits::ENVELOPE_SECONDS, -2.85)
}

/// A linear gain shown in dB, from -60 dB up to the top of `range`.
pub fn gain(name: impl Into<String>, default: f32, range: Range) -> FloatParam {
    FloatParam::new(
        name,
        default,
        FloatRange::Skewed {
            min: range.min,
            max: range.max,
            factor: FloatRange::gain_skew_factor(-60.0, util::gain_to_db(range.max)),
        },
    )
    .with_unit(" dB")
    .with_value_to_string(format::gain_to_db(1))
    .with_string_to_value(formatters::s2v_f32_gain_to_db())
}

/// A coarse ratio typed as the ratio it shows: "0.5" is step 0, "3" step 3.
pub fn parse_coarse(text: &str) -> Option<i32> {
    let ratio: f32 = text.trim().parse().ok()?;
    if ratio < 0.75 {
        Some(0)
    } else {
        Some((ratio.round() as i32).clamp(1, limits::MAX_COARSE as i32))
    }
}

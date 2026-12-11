//! Parameter value formatters whose text survives a host's round trip.
//!
//! Hosts and clap-validator check that value → text → value → text gives the same text. A
//! formatter breaks that when it picks a unit or a sign from the unrounded value: nih-plug's
//! `v2s_f32_hz_then_khz` shows 1004 Hz as "1.0 kHz" but the parsed 1000 Hz, which comes back
//! from the host as 999.99994, as "1000 Hz"; `v2s_f32_panning` shows -0.001 as "0L", which
//! reads back as "C". Every formatter here rounds first and decides on the rounded value.
//!
//! Each pairs with nih-plug's parser for the same format (`s2v_f32_hz_then_khz`,
//! `s2v_f32_panning`, `s2v_f32_gain_to_db`).

use std::sync::Arc;

use nih_plug::prelude::{ParamPtr, Params, util};

pub type ValueToString = Arc<dyn Fn(f32) -> String + Send + Sync>;

/// `value` rounded to `digits` decimals, without a negative zero.
pub fn round_to(value: f32, digits: usize) -> f32 {
    let scale = 10f32.powi(digits as i32);
    let rounded = (value * scale).round() / scale;
    if rounded == 0.0 { 0.0 } else { rounded }
}

/// "440 Hz" below 1 kHz, "2.5 kHz" from there, with `digits` decimals in Hz (at least one in
/// kHz). Values that round to 1000 Hz already read in kHz.
pub fn hz_then_khz(digits: usize) -> ValueToString {
    Arc::new(move |hz| {
        let rounded = round_to(hz, digits);
        if rounded < 1000.0 {
            format!("{rounded:.digits$} Hz")
        } else {
            let khz_digits = digits.max(1);
            format!("{:.khz_digits$} kHz", round_to(hz / 1000.0, khz_digits))
        }
    })
}

/// "C" for centre, "25L" or "100R" otherwise; anything that rounds to 0% is centre.
pub fn panning() -> ValueToString {
    Arc::new(|pan| {
        let percent = round_to(pan * 100.0, 0);
        if percent < 0.0 {
            format!("{:.0}L", -percent)
        } else if percent > 0.0 {
            format!("{percent:.0}R")
        } else {
            String::from("C")
        }
    })
}

/// A linear gain shown in decibels, "-6.0", or "-inf" for anything that would round to
/// nih-plug's -100 dB floor (which its parser reads as silence). Add the unit with
/// `with_unit(" dB")`.
pub fn gain_to_db(digits: usize) -> ValueToString {
    Arc::new(move |gain| {
        let db = round_to(util::gain_to_db(gain), digits);
        if gain < util::MINUS_INFINITY_GAIN || db <= util::MINUS_INFINITY_DB {
            String::from("-inf")
        } else {
            format!("{db:.digits$}")
        }
    })
}

/// Short enough to sit under a compact knob: "5.0 ms", "250 ms", "1.50 s". Each unit is chosen
/// after rounding, so 999.9 ms reads "1.00 s" and parses back to the same text.
pub fn format_milliseconds(ms: f32) -> String {
    let tenths = round_to(ms, 1);
    if tenths < 10.0 {
        return format!("{tenths:.1} ms");
    }
    let whole = round_to(ms, 0);
    if whole < 1000.0 {
        format!("{whole:.0} ms")
    } else {
        format!("{:.2} s", round_to(ms / 1000.0, 2))
    }
}

/// Accepts "250", "250 ms" and "1.5 s".
pub fn parse_milliseconds(text: &str) -> Option<f32> {
    let text = text.trim();
    if let Some(ms) = text.strip_suffix("ms") {
        ms.trim().parse().ok()
    } else if let Some(seconds) = text.strip_suffix('s') {
        seconds.trim().parse::<f32>().ok().map(|s| s * 1000.0)
    } else {
        text.parse().ok()
    }
}

/// "0.05 Hz", "440.0 Hz", "2.50 kHz", each unit chosen after rounding like
/// [`format_milliseconds`]. Pairs with nih-plug's `s2v_f32_hz_then_khz`.
pub fn format_hz(hz: f32) -> String {
    let hundredths = round_to(hz, 2);
    if hundredths < 10.0 {
        return format!("{hundredths:.2} Hz");
    }
    let tenths = round_to(hz, 1);
    if tenths < 1000.0 {
        format!("{tenths:.1} Hz")
    } else {
        format!("{:.2} kHz", round_to(hz / 1000.0, 2))
    }
}

/// Checks every parameter's text conversions the way a CLAP host sees them through nih-plug,
/// like clap-validator's `param-conversions` test: at `points` values spread evenly over each
/// range, value → text → value → text must give the same text, and parsing that text again the
/// same value. Returns one line per failing parameter; empty when everything round-trips.
pub fn text_round_trip_failures(params: &dyn Params, points: usize) -> Vec<String> {
    let points = points.max(2);
    params
        .param_map()
        .into_iter()
        .filter_map(|(id, param, _)| {
            (0..points)
                .find_map(|i| {
                    // SAFETY: the pointer comes from `params`, which outlives this call.
                    unsafe { clap_round_trip(param, i as f64 / (points - 1) as f64) }
                })
                .map(|failure| format!("{id}: {failure}"))
        })
        .collect()
}

/// One round trip starting at `fraction` of the range, with the conversions nih-plug's CLAP
/// wrapper does: plain values are normalised values times the step count, in f64.
unsafe fn clap_round_trip(param: ParamPtr, fraction: f64) -> Option<String> {
    let steps = unsafe { param.step_count() }.unwrap_or(1);
    let to_text =
        |value: f64| unsafe { param.normalized_value_to_string(value as f32 / steps as f32, true) };
    let to_value = |text: &str| {
        unsafe { param.string_to_normalized_value(text) }.map(|n| n as f64 * steps as f64)
    };

    let start = fraction * steps as f64;
    let text = to_text(start);
    let Some(value) = to_value(&text) else {
        return Some(format!("{start} -> {text:?} does not parse"));
    };
    let again = to_text(value);
    if again != text {
        return Some(format!("{start} -> {text:?} -> {value} -> {again:?}"));
    }
    match to_value(&again) {
        Some(value_again) if value_again == value => None,
        other => Some(format!(
            "{start} -> {text:?} -> {value} -> {again:?} -> {other:?}"
        )),
    }
}

//! Unit conversions shared by the mappings.

use song::Tick;

/// Ticks per beat in imported songs.
pub const TICKS_PER_BEAT: u32 = 96;

/// Linear gain to dB; silence reads as -144 dB, the song format's floor.
pub fn db(gain: f64) -> f64 {
    if gain <= 1e-7 || !gain.is_finite() {
        -144.0
    } else {
        20.0 * gain.log10()
    }
}

/// The legacy Auto Filter's cutoff scale: a MIDI pitch (20..135).
pub fn hz_from_pitch(pitch: f64) -> f64 {
    440.0 * 2f64.powf((pitch - 69.0) / 12.0)
}

/// `value` with at most `decimals` decimals and no trailing zeros: `"1.5"`, `"2"`.
pub fn trim(value: f64, decimals: usize) -> String {
    let text = format!("{value:.decimals$}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Beats to ticks, rounded to the nearest tick.
pub fn ticks(beats: f64) -> Tick {
    (beats.max(0.0) * TICKS_PER_BEAT as f64).round() as Tick
}

//! Parameter builders in the contract's plain units, and the enums several effects share.
//!
//! No nih-plug smoothers: the fx-core effects glide to new values themselves.

use std::ops::RangeInclusive;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use fx_core::cut::{highcut_is_off, lowcut_is_off};
use fx_core::lfo::{LfoRate, LfoWave};
use fx_core::tempo::NoteDivision;
use nih_plug::prelude::*;
use plugin_ui::format;

/// The dry/wet crossfade every effect has: 0..1, shown as a percentage.
pub fn mix(default: f32) -> FloatParam {
    percentage("Mix", default)
}

/// 0..1 shown as a percentage.
pub fn percentage(name: &str, default: f32) -> FloatParam {
    percentage_between(name, default, 0.0, 1.0)
}

/// A fraction in `min..max` shown as a percentage, "-50%" to "200%".
pub fn percentage_between(name: &str, default: f32, min: f32, max: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Linear { min, max })
        .with_unit("%")
        .with_value_to_string(Arc::new(|value| {
            format!("{:.0}", format::round_to(value * 100.0, 0))
        }))
        .with_string_to_value(formatters::s2v_f32_percentage())
}

/// The [`Grid`] a synced delay counts its steps in, shared with its step knobs so they can show
/// "3/32" instead of "3/16".
#[derive(Clone, Default)]
pub struct GridCell(Arc<AtomicUsize>);

impl GridCell {
    fn get(&self) -> Grid {
        Grid::from_index(self.0.load(Ordering::Relaxed))
    }
}

/// The note value a synced delay's steps count in; the knobs made by [`steps`] with the same
/// cell follow it.
pub fn grid(name: &str, cell: &GridCell) -> EnumParam<Grid> {
    let cell = cell.clone();
    cell.0.store(Grid::Sixteenth.to_index(), Ordering::Relaxed);
    EnumParam::new(name, Grid::Sixteenth).with_callback(Arc::new(move |grid: Grid| {
        cell.0.store(grid.to_index(), Ordering::Relaxed)
    }))
}

/// A whole number of steps of the grid in `cell`, shown as "3/16", "2/16T" or "5/32".
pub fn steps(name: &str, default: i32, max: i32, cell: &GridCell) -> IntParam {
    let cell = cell.clone();
    IntParam::new(name, default, IntRange::Linear { min: 1, max })
        .with_value_to_string(Arc::new(move |steps| {
            format!("{steps}{}", cell.get().suffix())
        }))
        .with_string_to_value(Arc::new(|text| {
            let text = text.trim();
            let number = Grid::SUFFIXES
                .iter()
                .find_map(|suffix| text.strip_suffix(suffix))
                .unwrap_or(text);
            number.trim().parse().ok()
        }))
}

/// A frequency in Hz on a logarithmic knob, shown as "440 Hz" or "2.5 kHz".
pub fn frequency(name: &str, default: f32, min: f32, max: f32) -> FloatParam {
    logarithmic(name, default, min, max)
        .with_value_to_string(format::hz_then_khz(0))
        .with_string_to_value(formatters::s2v_f32_hz_then_khz())
}

/// A high-pass corner that reads "Off" at the bottom of `range`, where the DSP bypasses it.
pub fn lowcut(name: &str, default: f32, range: RangeInclusive<f32>) -> FloatParam {
    let off = *range.start();
    cut(name, default, range, off, lowcut_is_off)
}

/// A low-pass corner that reads "Off" at the top of `range`, where the DSP bypasses it.
pub fn highcut(name: &str, default: f32, range: RangeInclusive<f32>) -> FloatParam {
    let off = *range.end();
    cut(name, default, range, off, highcut_is_off)
}

fn cut(
    name: &str,
    default: f32,
    range: RangeInclusive<f32>,
    off: f32,
    is_off: fn(f32, &RangeInclusive<f32>) -> bool,
) -> FloatParam {
    // Whole hertz, or more digits where rounding would carry a corner just short of the Off
    // end into it, so the text of a corner that is on never reads back as off.
    let texts: Vec<format::ValueToString> = (0..=3).map(format::hz_then_khz).collect();
    let parse_hz = formatters::s2v_f32_hz_then_khz();
    let reads_on = {
        let (parse_hz, range) = (parse_hz.clone(), range.clone());
        move |text: &String| parse_hz(text).is_some_and(|hz| !is_off(hz, &range))
    };
    frequency(name, default, *range.start(), *range.end())
        .with_value_to_string(Arc::new(move |value| {
            if is_off(value, &range) {
                return String::from("Off");
            }
            let mut candidates = texts.iter().map(|text| text(value));
            let fewest = candidates.next().unwrap_or_default();
            if reads_on(&fewest) {
                fewest
            } else {
                candidates.find(&reads_on).unwrap_or(fewest)
            }
        }))
        .with_string_to_value(Arc::new(move |text| {
            if text.trim().eq_ignore_ascii_case("off") {
                Some(off)
            } else {
                parse_hz(text)
            }
        }))
}

/// A level in dB on a linear knob.
pub fn decibels(name: &str, default: f32, min: f32, max: f32) -> FloatParam {
    linear(name, default, min, max, " dB", 1)
}

/// A plain value on a linear knob with `digits` decimals.
pub fn linear(
    name: &str,
    default: f32,
    min: f32,
    max: f32,
    unit: &'static str,
    digits: usize,
) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Linear { min, max })
        .with_unit(unit)
        .with_value_to_string(rounded(digits))
}

/// A whole number shown with its sign: "+7", "0", "-5".
pub fn signed(name: &str, default: f32, min: f32, max: f32, unit: &'static str) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Linear { min, max })
        .with_unit(unit)
        .with_value_to_string(Arc::new(|value| {
            let rounded = format::round_to(value, 0);
            if rounded > 0.0 {
                format!("+{rounded:.0}")
            } else {
                format!("{rounded:.0}")
            }
        }))
}

/// -1..1 for a knob between two opposites, shown in words: "Dark 40%", "0%", "Bright 70%".
/// Typing a signed number ("-40") works too.
pub fn leaning(name: &str, low: &'static str, high: &'static str) -> FloatParam {
    FloatParam::new(
        name,
        0.0,
        FloatRange::Linear {
            min: -1.0,
            max: 1.0,
        },
    )
    .with_value_to_string(Arc::new(move |value| {
        let percent = format::round_to(value.abs() * 100.0, 0);
        if percent == 0.0 {
            String::from("0%")
        } else if value < 0.0 {
            format!("{low} {percent:.0}%")
        } else {
            format!("{high} {percent:.0}%")
        }
    }))
    .with_string_to_value(Arc::new(move |text| {
        let text = text.trim();
        let starts = |word: &str| {
            text.get(..word.len())
                .filter(|start| start.eq_ignore_ascii_case(word))
                .map(|_| &text[word.len()..])
        };
        let (sign, number) = match (starts(low), starts(high)) {
            (Some(rest), _) => (-1.0, rest),
            (_, Some(rest)) => (1.0, rest),
            _ => (1.0, text),
        };
        let number: f32 = number.trim().trim_end_matches('%').trim().parse().ok()?;
        Some((sign * number / 100.0).clamp(-1.0, 1.0))
    }))
}

/// A pitch shift the knob steps in whole semitones, shown as "+7 st". Fractions from a saved
/// state are kept and heard, and show rounded.
pub fn semitones(name: &str, default: f32, min: f32, max: f32) -> FloatParam {
    signed(name, default, min, max, " st").with_step_size(1.0)
}

/// A plain value on a logarithmic knob with `digits` decimals, for the times and rates the
/// contract calls "log". `min` must be above zero.
pub fn skewed(
    name: &str,
    default: f32,
    min: f32,
    max: f32,
    unit: &'static str,
    digits: usize,
) -> FloatParam {
    logarithmic(name, default, min, max)
        .with_unit(unit)
        .with_value_to_string(rounded(digits))
}

/// A plain value on a knob that puts `centre` at its middle and spreads either side evenly, for
/// times where a logarithmic knob would not fit (ranges from zero, or a middle of its own).
pub fn centred(
    name: &str,
    default: f32,
    min: f32,
    max: f32,
    centre: f32,
    unit: &'static str,
    digits: usize,
) -> FloatParam {
    let range = FloatRange::Skewed {
        min,
        max,
        factor: skew_for_centre(min, max, centre),
    };
    FloatParam::new(name, default, range)
        .with_unit(unit)
        .with_value_to_string(rounded(digits))
}

/// A knob with the geometric mean of the range at its middle, as on a log scale.
fn logarithmic(name: &str, default: f32, min: f32, max: f32) -> FloatParam {
    let range = FloatRange::Skewed {
        min,
        max,
        factor: skew_for_centre(min, max, (min * max).sqrt()),
    };
    FloatParam::new(name, default, range)
}

/// The skew factor that puts `centre` at the middle of the knob: nih-plug's skewed range maps a
/// value to `((value - min) / (max - min))^factor`, which this makes 0.5 at `centre`.
fn skew_for_centre(min: f32, max: f32, centre: f32) -> f32 {
    0.5f32.ln() / ((centre - min) / (max - min)).ln()
}

/// Rounds first, so "-0.0" never shows and the text survives a host's round trip.
fn rounded(digits: usize) -> format::ValueToString {
    Arc::new(move |value| format!("{:.digits$}", format::round_to(value, digits)))
}

/// Note divisions for synced rates; ids from the contract.
#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Division {
    #[id = "8bar"]
    #[name = "8 bars"]
    EightBars,
    #[id = "4bar"]
    #[name = "4 bars"]
    FourBars,
    #[id = "2bar"]
    #[name = "2 bars"]
    TwoBars,
    #[id = "1"]
    #[name = "1/1"]
    Whole,
    #[id = "2"]
    #[name = "1/2"]
    Half,
    #[id = "4d"]
    #[name = "1/4."]
    DottedQuarter,
    #[id = "4"]
    #[name = "1/4"]
    Quarter,
    #[id = "4t"]
    #[name = "1/4T"]
    QuarterTriplet,
    #[id = "8d"]
    #[name = "1/8."]
    DottedEighth,
    #[id = "8"]
    #[name = "1/8"]
    Eighth,
    #[id = "8t"]
    #[name = "1/8T"]
    EighthTriplet,
    #[id = "16"]
    #[name = "1/16"]
    Sixteenth,
    #[id = "16t"]
    #[name = "1/16T"]
    SixteenthTriplet,
    #[id = "32"]
    #[name = "1/32"]
    ThirtySecond,
    // Appended: hosts automate enums by index, so new values go at the end.
    #[id = "32t"]
    #[name = "1/32T"]
    ThirtySecondTriplet,
    #[id = "64"]
    #[name = "1/64"]
    SixtyFourth,
}

impl From<Division> for NoteDivision {
    fn from(division: Division) -> Self {
        // Same order as `NoteDivision::ALL`; a test in `testing.rs` checks the ids agree.
        NoteDivision::ALL[division.to_index()]
    }
}

/// The note value one synced delay step lasts; ids from the contract's divisions.
#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grid {
    #[id = "16"]
    #[name = "1/16"]
    Sixteenth,
    #[id = "16t"]
    #[name = "1/16T"]
    SixteenthTriplet,
    #[id = "32"]
    #[name = "1/32"]
    ThirtySecond,
    #[id = "64"]
    #[name = "1/64"]
    SixtyFourth,
}

impl Grid {
    /// What a step count shows after it, longest first so "/16T" is not read as "/16".
    const SUFFIXES: [&'static str; 4] = ["/16T", "/16", "/32", "/64"];

    fn suffix(self) -> &'static str {
        match self {
            Self::Sixteenth => "/16",
            Self::SixteenthTriplet => "/16T",
            Self::ThirtySecond => "/32",
            Self::SixtyFourth => "/64",
        }
    }
}

impl From<Grid> for NoteDivision {
    fn from(grid: Grid) -> Self {
        match grid {
            Grid::Sixteenth => NoteDivision::Sixteenth,
            Grid::SixteenthTriplet => NoteDivision::SixteenthTriplet,
            Grid::ThirtySecond => NoteDivision::ThirtySecond,
            Grid::SixtyFourth => NoteDivision::SixtyFourth,
        }
    }
}

/// Synced reverb predelays, none to an eighth note; ids from the contract.
#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum PredelayDivision {
    #[id = "0"]
    #[name = "None"]
    None,
    #[id = "64"]
    #[name = "1/64"]
    SixtyFourth,
    #[id = "32t"]
    #[name = "1/32T"]
    ThirtySecondTriplet,
    #[id = "32"]
    #[name = "1/32"]
    ThirtySecond,
    #[id = "16t"]
    #[name = "1/16T"]
    SixteenthTriplet,
    #[id = "16"]
    #[name = "1/16"]
    Sixteenth,
    #[id = "8t"]
    #[name = "1/8T"]
    EighthTriplet,
    #[id = "8"]
    #[name = "1/8"]
    Eighth,
}

impl PredelayDivision {
    pub fn beats(self) -> f64 {
        let division = match self {
            Self::None => return 0.0,
            Self::SixtyFourth => NoteDivision::SixtyFourth,
            Self::ThirtySecondTriplet => NoteDivision::ThirtySecondTriplet,
            Self::ThirtySecond => NoteDivision::ThirtySecond,
            Self::SixteenthTriplet => NoteDivision::SixteenthTriplet,
            Self::Sixteenth => NoteDivision::Sixteenth,
            Self::EighthTriplet => NoteDivision::EighthTriplet,
            Self::Eighth => NoteDivision::Eighth,
        };
        division.beats()
    }
}

/// LFO waveforms; ids from the contract.
#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wave {
    #[id = "sine"]
    #[name = "Sine"]
    Sine,
    #[id = "tri"]
    #[name = "Tri"]
    Triangle,
    #[id = "square"]
    #[name = "Sqr"]
    Square,
    #[id = "sh"]
    #[name = "S&H"]
    SampleHold,
}

impl From<Wave> for LfoWave {
    fn from(wave: Wave) -> Self {
        LfoWave::ALL[wave.to_index()]
    }
}

/// An LFO's rate: one cycle per `division` while `sync` is on, `hz` otherwise.
pub fn lfo_rate(sync: &BoolParam, division: impl Into<NoteDivision>, hz: &FloatParam) -> LfoRate {
    if sync.value() {
        LfoRate::Synced(division.into())
    } else {
        LfoRate::Hz(hz.value())
    }
}

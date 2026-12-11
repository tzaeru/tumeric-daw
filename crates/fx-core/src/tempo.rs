//! Musical time for synced effects: note divisions and beat/second/sample conversions.
//!
//! A beat is a quarter note and a bar is four beats (the songs are in 4/4).

pub const DEFAULT_BPM: f32 = 120.0;
/// Host tempos are clamped to this range, which keeps synced times finite.
pub const BPM_MIN: f32 = 20.0;
pub const BPM_MAX: f32 = 999.0;

/// Synced delay times, in steps (sixteenths unless another step is chosen).
pub const SIXTEENTHS: std::ops::RangeInclusive<u32> = 1..=32;
/// Longest delay time; synced times past it (32 sixteenths below 60 BPM) are held here.
pub const MAX_DELAY_SECONDS: f32 = 8.0;
/// Longest synced reverb predelay: an eighth note down to 30 BPM. Slower tempos hold it here.
pub const MAX_SYNCED_PREDELAY_MS: f32 = 1_000.0;

/// A host tempo made safe to divide by: non-finite values fall back to the default.
pub fn sanitize_bpm(bpm: f32) -> f32 {
    if bpm.is_finite() {
        bpm.clamp(BPM_MIN, BPM_MAX)
    } else {
        DEFAULT_BPM
    }
}

/// Seconds that `beats` quarter notes last at `bpm`.
pub fn beats_to_seconds(beats: f64, bpm: f32) -> f64 {
    beats * 60.0 / sanitize_bpm(bpm) as f64
}

/// Milliseconds to samples (fractional).
pub fn ms_to_samples(ms: f32, sample_rate: f32) -> f32 {
    ms * 0.001 * sample_rate
}

/// A delay time in samples: `steps` (held to [`SIXTEENTHS`]) of `step` at `bpm` when synced,
/// `ms` otherwise; never longer than [`MAX_DELAY_SECONDS`].
pub fn delay_samples(
    steps: Option<u32>,
    step: NoteDivision,
    ms: f32,
    bpm: f32,
    sample_rate: f32,
) -> f32 {
    let seconds = match steps {
        Some(steps) => {
            let steps = steps.clamp(*SIXTEENTHS.start(), *SIXTEENTHS.end()) as f64;
            beats_to_seconds(steps * step.beats(), bpm) as f32
        }
        None => ms * 0.001,
    };
    seconds.min(MAX_DELAY_SECONDS) * sample_rate
}

/// A synced predelay in ms: `beats` (0 is none) at `bpm`, never longer than
/// [`MAX_SYNCED_PREDELAY_MS`].
pub fn synced_predelay_ms(beats: f64, bpm: f32) -> f32 {
    let ms = 1000.0 * beats_to_seconds(beats.max(0.0), bpm) as f32;
    ms.min(MAX_SYNCED_PREDELAY_MS)
}

/// The note divisions of the contract's `div` enums, longest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteDivision {
    EightBars,
    FourBars,
    TwoBars,
    Whole,
    Half,
    DottedQuarter,
    Quarter,
    QuarterTriplet,
    DottedEighth,
    Eighth,
    EighthTriplet,
    Sixteenth,
    SixteenthTriplet,
    ThirtySecond,
    ThirtySecondTriplet,
    SixtyFourth,
}

impl NoteDivision {
    pub const ALL: [Self; 16] = [
        Self::EightBars,
        Self::FourBars,
        Self::TwoBars,
        Self::Whole,
        Self::Half,
        Self::DottedQuarter,
        Self::Quarter,
        Self::QuarterTriplet,
        Self::DottedEighth,
        Self::Eighth,
        Self::EighthTriplet,
        Self::Sixteenth,
        Self::SixteenthTriplet,
        Self::ThirtySecond,
        Self::ThirtySecondTriplet,
        Self::SixtyFourth,
    ];

    /// The contract id, as stored in plugin state.
    pub fn id(self) -> &'static str {
        match self {
            Self::EightBars => "8bar",
            Self::FourBars => "4bar",
            Self::TwoBars => "2bar",
            Self::Whole => "1",
            Self::Half => "2",
            Self::DottedQuarter => "4d",
            Self::Quarter => "4",
            Self::QuarterTriplet => "4t",
            Self::DottedEighth => "8d",
            Self::Eighth => "8",
            Self::EighthTriplet => "8t",
            Self::Sixteenth => "16",
            Self::SixteenthTriplet => "16t",
            Self::ThirtySecond => "32",
            Self::ThirtySecondTriplet => "32t",
            Self::SixtyFourth => "64",
        }
    }

    /// Length in beats (quarter notes).
    pub fn beats(self) -> f64 {
        match self {
            Self::EightBars => 32.0,
            Self::FourBars => 16.0,
            Self::TwoBars => 8.0,
            Self::Whole => 4.0,
            Self::Half => 2.0,
            Self::DottedQuarter => 1.5,
            Self::Quarter => 1.0,
            Self::QuarterTriplet => 2.0 / 3.0,
            Self::DottedEighth => 0.75,
            Self::Eighth => 0.5,
            Self::EighthTriplet => 1.0 / 3.0,
            Self::Sixteenth => 0.25,
            Self::SixteenthTriplet => 1.0 / 6.0,
            Self::ThirtySecond => 0.125,
            Self::ThirtySecondTriplet => 1.0 / 12.0,
            Self::SixtyFourth => 0.0625,
        }
    }
}

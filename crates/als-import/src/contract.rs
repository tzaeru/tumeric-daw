//! The plugin contract (see `ableton-import.md`): CLAP ids, parameter ids, kinds and ranges
//! of the plugins the importer writes state for, and how nih-plug exposes them to hosts.

pub const FILTER: &str = "tumeric-quest.fx.filter";
pub const DELAY: &str = "tumeric-quest.fx.delay";
pub const REVERB: &str = "tumeric-quest.fx.reverb";
pub const CHORUS: &str = "tumeric-quest.fx.chorus";
pub const DRIVE: &str = "tumeric-quest.fx.drive";
pub const COMPRESSOR: &str = "tumeric-quest.fx.compressor";
pub const EQ: &str = "tumeric-quest.fx.eq";
pub const UTILITY: &str = "tumeric-quest.fx.utility";
pub const PITCH: &str = "tumeric-quest.fx.pitch";
pub const SAMPLER: &str = "tumeric-quest.sampler";
pub const FM: &str = "tumeric-quest.fm-synth";
pub const BIT_SFX: &str = "tumeric-quest.bit-sfx";

/// The version nih-plug writes into the state (the plugins' crate version).
pub const STATE_VERSION: &str = "0.1.0";

/// Note divisions with their length in beats, longest first.
pub const DIVISIONS: [(&str, f64); 14] = [
    ("8bar", 32.0),
    ("4bar", 16.0),
    ("2bar", 8.0),
    ("1", 4.0),
    ("2", 2.0),
    ("4d", 1.5),
    ("4", 1.0),
    ("4t", 2.0 / 3.0),
    ("8d", 0.75),
    ("8", 0.5),
    ("8t", 1.0 / 3.0),
    ("16", 0.25),
    ("16t", 1.0 / 6.0),
    ("32", 0.125),
];

/// The division closest to `beats` (on a log scale).
pub fn nearest_division(beats: f64) -> &'static str {
    let beats = beats.max(1e-6);
    DIVISIONS
        .iter()
        .min_by(|a, b| {
            (a.1.ln() - beats.ln())
                .abs()
                .total_cmp(&(b.1.ln() - beats.ln()).abs())
        })
        .map(|d| d.0)
        .unwrap_or("4")
}

/// The division that is `beats` long (within 1 %), if there is one.
pub fn exact_division(beats: f64) -> Option<&'static str> {
    DIVISIONS
        .iter()
        .find(|(_, length)| (beats / length - 1.0).abs() < 0.01)
        .map(|d| d.0)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// `skew` is nih-plug's skew exponent: normalized = linear position ^ skew (1 = linear).
    Float {
        min: f64,
        max: f64,
        skew: f64,
    },
    Int {
        min: i32,
        max: i32,
    },
    Bool,
    Choice(&'static [&'static str]),
}

const fn lin(min: f64, max: f64) -> Kind {
    Kind::Float {
        min,
        max,
        skew: 1.0,
    }
}

/// "Log" in the contract: Tumeric Effects' knobs put the range's geometric mean at their
/// middle (nih-plug's skewed range with the factor that makes it so).
fn log(min: f64, max: f64) -> Kind {
    centred(min, max, (min * max).sqrt())
}

/// A skewed knob with `centre` at its middle: `((centre - min) / (max - min))^skew = 0.5`.
fn centred(min: f64, max: f64, centre: f64) -> Kind {
    let skew = 0.5f64.ln() / ((centre - min) / (max - min)).ln();
    Kind::Float { min, max, skew }
}

/// Bit SFX's frequency knobs, `FloatRange::skew_factor(-2.0)`.
const fn bit_sfx_log(min: f64, max: f64) -> Kind {
    Kind::Float {
        min,
        max,
        skew: 0.25,
    }
}

/// A gentler skew, `FloatRange::skew_factor(-1.5)`.
const fn half_log(min: f64, max: f64) -> Kind {
    Kind::Float {
        min,
        max,
        skew: 0.353_553_390_593_273_8,
    }
}

const UNIT: Kind = lin(0.0, 1.0);
const SLOPES: &[&str] = &["12", "24"];
const WAVES: &[&str] = &["sine", "tri", "square", "sh"];
/// The Filter's division enum: [`DIVISIONS`] and two shorter values added at its end later,
/// which the importer does not write.
const DIVISION_IDS: &[&str] = &[
    "8bar", "4bar", "2bar", "1", "2", "4d", "4", "4t", "8d", "8", "8t", "16", "16t", "32", "32t",
    "64",
];
/// The Chorus's synced sweeps: 8 bars to a sixteenth.
const SWEEP_DIVISION_IDS: &[&str] = &[
    "8bar", "4bar", "2bar", "1", "2", "4d", "4", "4t", "8d", "8", "8t", "16",
];
/// The note value of a synced Delay or Pitch step.
const GRID_IDS: &[&str] = &["16", "16t", "32", "64"];
/// Synced reverb predelays; "0" is none.
const PREDELAY_DIVISION_IDS: &[&str] = &["0", "64", "32t", "32", "16t", "16", "8t", "8"];

/// The kind of `param` on `plugin`, for every plugin but Tumeric FM (whose kinds come from
/// its own parameter definitions).
pub fn kind(plugin: &str, param: &str) -> Option<Kind> {
    Some(match (plugin, param) {
        (FILTER, "type") => Kind::Choice(&["lp", "hp", "bp", "notch"]),
        (FILTER, "slope") => Kind::Choice(SLOPES),
        (FILTER, "cutoff") => log(20.0, 20_000.0),
        (FILTER, "res") => UNIT,
        (FILTER, "drive") => lin(0.0, 24.0),
        (FILTER, "lfo_amt") => lin(0.0, 4.0),
        (FILTER, "lfo_wave") => Kind::Choice(WAVES),
        (FILTER, "lfo_sync") => Kind::Bool,
        (FILTER, "lfo_rate") => log(0.01, 20.0),
        (FILTER, "lfo_div") => Kind::Choice(DIVISION_IDS),
        (FILTER, "lfo_stereo") => lin(0.0, 180.0),
        (FILTER, "mix") => UNIT,

        (DELAY, "sync") | (DELAY, "pingpong") => Kind::Bool,
        (DELAY, "grid") => Kind::Choice(GRID_IDS),
        (DELAY, "steps_l") | (DELAY, "steps_r") => Kind::Int { min: 1, max: 32 },
        (DELAY, "ms_l") | (DELAY, "ms_r") => centred(1.0, 2000.0, 250.0),
        (DELAY, "feedback") => lin(0.0, 0.99),
        (DELAY, "lowcut") | (DELAY, "highcut") => log(20.0, 20_000.0),
        (DELAY, "wobble") | (DELAY, "mix") => UNIT,

        (REVERB, "decay") => log(0.2, 20.0),
        (REVERB, "size") | (REVERB, "width") | (REVERB, "mix") => UNIT,
        (REVERB, "predelay") => centred(0.0, 250.0, 25.0),
        (REVERB, "sync") => Kind::Bool,
        (REVERB, "predelay_div") => Kind::Choice(PREDELAY_DIVISION_IDS),
        (REVERB, "damp") => log(500.0, 20_000.0),
        (REVERB, "lowcut") => log(20.0, 2000.0),

        (CHORUS, "voices") => Kind::Int { min: 1, max: 3 },
        (CHORUS, "rate") => log(0.01, 10.0),
        (CHORUS, "sync") => Kind::Bool,
        (CHORUS, "div") => Kind::Choice(SWEEP_DIVISION_IDS),
        (CHORUS, "depth") | (CHORUS, "spread") | (CHORUS, "mix") => UNIT,
        (CHORUS, "delay") => centred(1.0, 40.0, 8.0),
        (CHORUS, "feedback") => lin(-0.95, 0.95),

        (DRIVE, "curve") => Kind::Choice(&["soft", "hard", "tube", "fold", "rectify"]),
        (DRIVE, "drive") => lin(0.0, 48.0),
        (DRIVE, "tone") => lin(-1.0, 1.0),
        (DRIVE, "out") => lin(-48.0, 12.0),
        (DRIVE, "mix") => UNIT,

        (COMPRESSOR, "threshold") => lin(-60.0, 0.0),
        (COMPRESSOR, "ratio") => half_log(1.0, 20.0),
        (COMPRESSOR, "attack") => log(0.1, 200.0),
        (COMPRESSOR, "release") => log(5.0, 2000.0),
        (COMPRESSOR, "knee") => lin(0.0, 12.0),
        (COMPRESSOR, "makeup") => lin(0.0, 24.0),
        (COMPRESSOR, "mix") => UNIT,
        (COMPRESSOR, "sidechain") => Kind::Bool,

        (EQ, "lowcut") => log(20.0, 2000.0),
        (EQ, "low_hz") => log(20.0, 1000.0),
        (EQ, "mid_hz") => log(100.0, 10_000.0),
        (EQ, "high_hz") => log(1000.0, 20_000.0),
        (EQ, "low_db") | (EQ, "mid_db") | (EQ, "high_db") | (EQ, "out") => lin(-24.0, 24.0),
        (EQ, "mid_q") => log(0.2, 10.0),
        (EQ, "highcut") => log(1000.0, 20_000.0),

        (PITCH, "semitones") => lin(-24.0, 24.0),
        (PITCH, "fine") => lin(-100.0, 100.0),
        (PITCH, "grain") => log(10.0, 200.0),
        (PITCH, "spray") | (PITCH, "mix") => UNIT,
        (PITCH, "sync") => Kind::Bool,
        (PITCH, "grid") => Kind::Choice(GRID_IDS),
        (PITCH, "steps") => Kind::Int { min: 1, max: 32 },
        (PITCH, "ms") => centred(0.0, 2000.0, 250.0),
        (PITCH, "feedback") => lin(0.0, 0.95),

        (UTILITY, "gain") => lin(-60.0, 24.0),
        (UTILITY, "pan") => lin(-1.0, 1.0),
        (UTILITY, "width") => lin(0.0, 2.0),

        (SAMPLER, "volume") => lin(-60.0, 12.0),
        (SAMPLER, "tune") => lin(-24.0, 24.0),

        (BIT_SFX, "rate_on" | "bits_on" | "tone_on" | "norm_on") => Kind::Bool,
        (BIT_SFX, "rate_hz") => bit_sfx_log(50.0, 48_000.0),
        (BIT_SFX, "bits") => lin(1.0, 16.0),
        (BIT_SFX, "bits_strength" | "mix" | "norm_strength") => UNIT,
        (BIT_SFX, "tone_lp") => bit_sfx_log(200.0, 20_000.0),
        (BIT_SFX, "tone_hp") => bit_sfx_log(5.0, 2000.0),
        (BIT_SFX, "out_gain") => lin(-24.0, 12.0),
        _ => return None,
    })
}

impl Kind {
    /// Clamps a plain value into the parameter's range.
    pub fn clamp(&self, value: f64) -> f64 {
        match *self {
            Kind::Float { min, max, .. } => value.clamp(min, max),
            Kind::Int { min, max } => value.round().clamp(min as f64, max as f64),
            Kind::Bool => (value >= 0.5) as u8 as f64,
            Kind::Choice(ids) => value.round().clamp(0.0, ids.len().saturating_sub(1) as f64),
        }
    }

    /// The value a CLAP host sees for plain `value`: nih-plug reports continuous parameters
    /// as 0..1 and stepped ones (ints, bools, choices) as 0..step count.
    pub fn clap_value(&self, value: f64) -> f64 {
        let value = self.clamp(value);
        match *self {
            Kind::Float { min, max, skew } => {
                let linear = if max > min {
                    (value - min) / (max - min)
                } else {
                    0.0
                };
                linear.powf(skew)
            }
            Kind::Int { min, .. } => value - min as f64,
            Kind::Bool | Kind::Choice(_) => value,
        }
    }

    /// The plain value of a CLAP value, the inverse of [`clap_value`](Self::clap_value).
    pub fn plain_value(&self, clap: f64) -> f64 {
        match *self {
            Kind::Float { min, max, skew } => {
                min + (max - min) * clap.clamp(0.0, 1.0).powf(1.0 / skew)
            }
            Kind::Int { min, .. } => self.clamp(clap + min as f64),
            Kind::Bool | Kind::Choice(_) => self.clamp(clap),
        }
    }
}

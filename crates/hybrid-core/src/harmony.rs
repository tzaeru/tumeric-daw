//! Musical relations made easy: the chains' intervals, chords across the three oscillators,
//! starting ratios for FM, and what an oscillator-to-modulator ratio does to the harmonics.

/// The twelve intervals within an octave, for a chain's pitch above the note.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Interval {
    #[default]
    Root,
    MinorSecond,
    MajorSecond,
    MinorThird,
    MajorThird,
    Fourth,
    Tritone,
    Fifth,
    MinorSixth,
    MajorSixth,
    MinorSeventh,
    MajorSeventh,
}

impl Interval {
    pub const ALL: [Self; 12] = [
        Self::Root,
        Self::MinorSecond,
        Self::MajorSecond,
        Self::MinorThird,
        Self::MajorThird,
        Self::Fourth,
        Self::Tritone,
        Self::Fifth,
        Self::MinorSixth,
        Self::MajorSixth,
        Self::MinorSeventh,
        Self::MajorSeventh,
    ];

    pub fn semitones(self) -> i32 {
        self as i32
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Root => "Root",
            Self::MinorSecond => "Minor 2nd",
            Self::MajorSecond => "Major 2nd",
            Self::MinorThird => "Minor 3rd",
            Self::MajorThird => "Major 3rd",
            Self::Fourth => "4th",
            Self::Tritone => "Tritone",
            Self::Fifth => "5th",
            Self::MinorSixth => "Minor 6th",
            Self::MajorSixth => "Major 6th",
            Self::MinorSeventh => "Minor 7th",
            Self::MajorSeventh => "Major 7th",
        }
    }
}

/// Semitones as an octave (rounded down) and an interval within it: -5 is octave -1, 5th.
pub fn split_semitones(semitones: i32) -> (i32, Interval) {
    (
        semitones.div_euclid(12),
        Interval::ALL[semitones.rem_euclid(12) as usize],
    )
}

/// A chord across the three oscillators: Osc 1 keeps its pitch, Osc 2 and Osc 3 go to the
/// chord's intervals above it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chord {
    Unison,
    Octaves,
    SubOctaves,
    Power,
    StackedFifths,
    Major,
    Minor,
    Sus2,
    Sus4,
    Diminished,
    Augmented,
    OpenMajor,
    OpenMinor,
    MajorSeventh,
    MinorSeventh,
    DominantSeventh,
    Quartal,
}

impl Chord {
    pub const ALL: [Self; 17] = [
        Self::Unison,
        Self::Octaves,
        Self::SubOctaves,
        Self::Power,
        Self::StackedFifths,
        Self::Major,
        Self::Minor,
        Self::Sus2,
        Self::Sus4,
        Self::Diminished,
        Self::Augmented,
        Self::OpenMajor,
        Self::OpenMinor,
        Self::MajorSeventh,
        Self::MinorSeventh,
        Self::DominantSeventh,
        Self::Quartal,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Unison => "Unison  1 1 1",
            Self::Octaves => "Octaves  1 8va 8vb",
            Self::SubOctaves => "Sub octaves  1 8vb 15mb",
            Self::Power => "Power  1 5 8",
            Self::StackedFifths => "Stacked 5ths  1 5 9",
            Self::Major => "Major  1 3 5",
            Self::Minor => "Minor  1 ♭3 5",
            Self::Sus2 => "Sus2  1 2 5",
            Self::Sus4 => "Sus4  1 4 5",
            Self::Diminished => "Diminished  1 ♭3 ♭5",
            Self::Augmented => "Augmented  1 3 ♯5",
            Self::OpenMajor => "Open major  1 5 10",
            Self::OpenMinor => "Open minor  1 5 ♭10",
            Self::MajorSeventh => "Major 7  1 3 7",
            Self::MinorSeventh => "Minor 7  1 ♭3 ♭7",
            Self::DominantSeventh => "Dominant 7  1 3 ♭7",
            Self::Quartal => "Quartal  1 4 ♭7",
        }
    }

    /// Semitones of Osc 2 and Osc 3 above Osc 1.
    pub fn offsets(self) -> [i32; 2] {
        match self {
            Self::Unison => [0, 0],
            Self::Octaves => [12, -12],
            Self::SubOctaves => [-12, -24],
            Self::Power => [7, 12],
            Self::StackedFifths => [7, 14],
            Self::Major => [4, 7],
            Self::Minor => [3, 7],
            Self::Sus2 => [2, 7],
            Self::Sus4 => [5, 7],
            Self::Diminished => [3, 6],
            Self::Augmented => [4, 8],
            Self::OpenMajor => [7, 16],
            Self::OpenMinor => [7, 15],
            Self::MajorSeventh => [4, 11],
            Self::MinorSeventh => [3, 10],
            Self::DominantSeventh => [4, 10],
            Self::Quartal => [5, 10],
        }
    }

    /// The chord whose offsets these are, with Osc 2 and Osc 3 either way round.
    pub fn of(offsets: [i32; 2]) -> Option<Self> {
        let [two, three] = offsets;
        Self::ALL
            .into_iter()
            .find(|chord| chord.offsets() == [two, three] || chord.offsets() == [three, two])
    }

    /// Osc 2's and Osc 3's semitones for Osc 1 at `root` semitones, each kept within
    /// ±`octaves` octaves by moving it a whole octave.
    pub fn semitones(self, root: i32, octaves: i32) -> [i32; 2] {
        let limit = 12 * octaves;
        self.offsets().map(|offset| {
            let mut semitones = root + offset;
            while semitones > limit + 11 {
                semitones -= 12;
            }
            while semitones < -limit {
                semitones += 12;
            }
            semitones
        })
    }
}

/// Starting ratios for an oscillator and its modulator, by what they sound like. FM with
/// whole-number ratios gives harmonic spectra; which harmonics depends on the ratio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FmHarmony {
    AllHarmonics,
    OddHarmonics,
    NoThirds,
    SecondFormant,
    ThirdFormant,
    FifthFormant,
    OctaveDown,
    Bell,
    Metallic,
    Tine,
}

impl FmHarmony {
    pub const ALL: [Self; 10] = [
        Self::AllHarmonics,
        Self::OddHarmonics,
        Self::NoThirds,
        Self::SecondFormant,
        Self::ThirdFormant,
        Self::FifthFormant,
        Self::OctaveDown,
        Self::Bell,
        Self::Metallic,
        Self::Tine,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::AllHarmonics => "1:1  All harmonics, saw-like",
            Self::OddHarmonics => "1:2  Odd harmonics, hollow",
            Self::NoThirds => "1:3  Every 3rd missing, reedy",
            Self::SecondFormant => "2:1  Peak at the 2nd, bright",
            Self::ThirdFormant => "3:1  Peak at the 3rd, brassy",
            Self::FifthFormant => "5:1  Peak at the 5th, nasal",
            Self::OctaveDown => "1:½  An octave down, full",
            Self::Bell => "1:3.5  Bell",
            Self::Metallic => "1:1.41  Metallic, inharmonic",
            Self::Tine => "1:14  Tine, a struck metal attack",
        }
    }

    /// The oscillator's and the modulator's ratio to the note.
    pub fn ratios(self) -> (f32, f32) {
        match self {
            Self::AllHarmonics => (1.0, 1.0),
            Self::OddHarmonics => (1.0, 2.0),
            Self::NoThirds => (1.0, 3.0),
            Self::SecondFormant => (2.0, 1.0),
            Self::ThirdFormant => (3.0, 1.0),
            Self::FifthFormant => (5.0, 1.0),
            Self::OctaveDown => (1.0, 0.5),
            Self::Bell => (1.0, 3.5),
            Self::Metallic => (1.0, 1.41),
            Self::Tine => (1.0, 14.0),
        }
    }

    /// The preset these ratios are, if any.
    pub fn of(osc_ratio: f32, mod_ratio: f32) -> Option<Self> {
        let close = |a: f32, b: f32| (a - b).abs() < 1e-3;
        Self::ALL.into_iter().find(|harmony| {
            let (osc, modulator) = harmony.ratios();
            close(osc, osc_ratio) && close(modulator, mod_ratio)
        })
    }
}

/// Where FM puts its partials for an oscillator at `osc_ratio` modulated at `mod_ratio`: the
/// sidebands `osc ± n · mod` of the note frequency.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Partials {
    /// Harmonics `k` of `fundamental` (a multiple of the note frequency) with
    /// `k ≡ ±carrier (mod spacing)`; `carrier` is the strongest at low depths.
    Harmonic {
        fundamental: f32,
        carrier: u32,
        spacing: u32,
    },
    /// No common fundamental within two octaves below the note: heard as inharmonic.
    Inharmonic,
}

/// Up to this denominator, ratios count as fractions (3.5 is 7/2).
const MAX_DENOMINATOR: u32 = 8;
const RATIO_TOLERANCE: f32 = 2e-3;
/// A common fundamental further below the note than this is not heard as one: 1:1.4 has one at
/// a fifth of the note, and sounds clangorous.
const LOWEST_FUNDAMENTAL: f32 = 0.25;

pub fn fm_partials(osc_ratio: f32, mod_ratio: f32) -> Partials {
    for denominator in 1..=MAX_DENOMINATOR {
        let scale = denominator as f32;
        let (osc, modulator) = (osc_ratio * scale, mod_ratio * scale);
        let whole = |x: f32| (x - x.round()).abs() < RATIO_TOLERANCE * scale;
        if !(whole(osc) && whole(modulator)) || osc.round() < 1.0 || modulator.round() < 1.0 {
            continue;
        }
        let (osc, modulator) = (osc.round() as u32, modulator.round() as u32);
        let common = gcd(osc, modulator);
        let fundamental = common as f32 / scale;
        if fundamental < LOWEST_FUNDAMENTAL {
            break;
        }
        return Partials::Harmonic {
            fundamental,
            carrier: osc / common,
            spacing: modulator / common,
        };
    }
    Partials::Inharmonic
}

impl Partials {
    /// The harmonics present among the first `count`, for a `Harmonic` spectrum.
    pub fn harmonics(&self, count: u32) -> Vec<u32> {
        match *self {
            Self::Harmonic {
                carrier, spacing, ..
            } => (1..=count)
                .filter(|k| {
                    let residue = k % spacing;
                    residue == carrier % spacing
                        || residue == (spacing - carrier % spacing) % spacing
                })
                .collect(),
            Self::Inharmonic => Vec::new(),
        }
    }

    /// A one-line description for the editor: "At the note · all harmonics".
    pub fn describe(&self) -> String {
        let Self::Harmonic {
            fundamental,
            carrier,
            ..
        } = *self
        else {
            return "Inharmonic · bell and metal partials".into();
        };
        let pitch = pitch_name(fundamental);
        let present = self.harmonics(12);
        let which = if present.len() == 12 {
            "all harmonics".to_owned()
        } else if present.iter().all(|k| k % 2 == 1) && present.len() == 6 {
            "odd harmonics".to_owned()
        } else {
            // Sparse spectra list their first few, however far up they are.
            let listed: Vec<String> = self
                .harmonics(64)
                .iter()
                .take(5)
                .map(u32::to_string)
                .collect();
            format!("harmonics {}…", listed.join(" "))
        };
        if carrier > 1 {
            format!("{pitch} · {which}, peak at {carrier}")
        } else {
            format!("{pitch} · {which}")
        }
    }
}

/// Where a fundamental at `ratio` times the note sits: "At the note", "An octave below".
fn pitch_name(ratio: f32) -> String {
    let close = |value: f32| (ratio - value).abs() < 1e-3;
    if close(1.0) {
        "At the note".into()
    } else if close(0.5) {
        "An octave below".into()
    } else if close(0.25) {
        "Two octaves below".into()
    } else if close(1.0 / 3.0) {
        "An octave and a 5th below".into()
    } else if close(2.0) {
        "An octave above".into()
    } else if close(3.0) {
        "An octave and a 5th above".into()
    } else if ratio < 1.0 {
        format!("At 1/{:.0} of the note", 1.0 / ratio)
    } else {
        format!("At {ratio:.0}× the note")
    }
}

/// The musical name of a frequency ratio to the note, if it is a simple one: harmonics up to the
/// 16th, the just intervals within the octave and a couple of octaves down.
pub fn ratio_name(ratio: f32) -> Option<&'static str> {
    const NAMES: [(f32, &str); 26] = [
        (0.25, "2 octaves down"),
        (0.5, "octave down"),
        (0.75, "4th down"),
        (1.0, "the note"),
        (1.125, "major 2nd"),
        (1.2, "minor 3rd"),
        (1.25, "major 3rd"),
        (4.0 / 3.0, "4th"),
        (1.5, "5th"),
        (1.6, "minor 6th"),
        (5.0 / 3.0, "major 6th"),
        (1.75, "harmonic 7th"),
        (2.0, "octave"),
        (3.0, "octave + 5th"),
        (4.0, "2 octaves"),
        (5.0, "2 oct + major 3rd"),
        (6.0, "2 oct + 5th"),
        (7.0, "2 oct + harmonic 7th"),
        (8.0, "3 octaves"),
        (9.0, "3 oct + 2nd"),
        (10.0, "3 oct + major 3rd"),
        (11.0, "3 oct + 11th harmonic"),
        (12.0, "3 oct + 5th"),
        (14.0, "3 oct + harmonic 7th"),
        (15.0, "3 oct + major 7th"),
        (16.0, "4 octaves"),
    ];
    NAMES
        .iter()
        .find(|(value, _)| (ratio - value).abs() < 2e-3 * value.max(1.0))
        .map(|&(_, name)| name)
}

fn gcd(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

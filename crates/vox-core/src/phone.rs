//! The sounds the voice can make and what each asks of the mouth: a tract shape to aim for, how
//! much voice and hiss, and how long it normally lasts.
//!
//! Formants are those of an adult man; the character scales them. Vowel targets are Finnish
//! vowels (after Iivonen 2012 and Eerola & Savela 2012), consonant targets those of Klatt's
//! synthesizer ("Software for a cascade/parallel formant synthesizer", 1980, Table III).

/// Formants the articulation moves. The tract adds fixed higher ones.
pub const FORMANTS: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phone {
    A,
    E,
    I,
    O,
    U,
    Y,
    /// ä
    Ae,
    /// ö
    Oe,
    /// The neutral vowel of "uh".
    Schwa,
    J,
    W,
    /// The Finnish v, a soft approximant.
    V,
    L,
    /// A trilled r.
    R,
    M,
    N,
    Ng,
    H,
    S,
    Sh,
    F,
    Z,
    P,
    T,
    K,
    B,
    D,
    G,
    /// The glottal stop in "uh-oh".
    Stop,
    Pause,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Vowel,
    /// j, w, v, l: voiced, the mouth narrower than for a vowel.
    Glide,
    Trill,
    Nasal,
    /// h: breath through whatever shape comes next.
    Breath,
    Fricative,
    Plosive,
    GlottalStop,
    Pause,
}

impl Class {
    /// The mouth is open and moves smoothly into and out of the sound.
    pub fn is_open(self) -> bool {
        matches!(
            self,
            Class::Vowel | Class::Glide | Class::Trill | Class::Breath
        )
    }

    /// The sound has a tract shape of its own; the others borrow a neighbour's.
    pub fn has_shape(self) -> bool {
        !matches!(self, Class::Breath | Class::GlottalStop | Class::Pause)
    }
}

/// A vocal tract shape: its resonances, and how far the nose is coupled in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub formants: [f32; FORMANTS],
    pub bandwidths: [f32; FORMANTS],
    /// 0 is a closed velum, 1 a nasal murmur.
    pub nasal: f32,
}

impl Shape {
    /// A shape with the bandwidths a formant at each frequency naturally has.
    pub fn open(f1: f32, f2: f32, f3: f32, f4: f32) -> Self {
        Self {
            formants: [f1, f2, f3, f4, 4300.0],
            bandwidths: [
                50.0 + 0.035 * f1,
                60.0 + 0.025 * f2,
                70.0 + 0.035 * f3,
                200.0,
                260.0,
            ],
            nasal: 0.0,
        }
    }

    /// `self` moved `amount` (0..1) of the way to `other`.
    pub fn toward(&self, other: &Shape, amount: f32) -> Shape {
        let mix = |a: f32, b: f32| a + (b - a) * amount;
        let mut shape = *self;
        for i in 0..FORMANTS {
            shape.formants[i] = mix(self.formants[i], other.formants[i]);
            shape.bandwidths[i] = mix(self.bandwidths[i], other.bandwidths[i]);
        }
        shape.nasal = mix(self.nasal, other.nasal);
        shape
    }
}

/// Noise made at a narrowing in the mouth: a peak, and a share of unfiltered hiss.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hiss {
    pub level: f32,
    pub peak_hz: f32,
    pub q: f32,
    /// 0..1: how much of the noise skips the peak filter.
    pub flat: f32,
}

impl Hiss {
    pub const NONE: Hiss = Hiss {
        level: 0.0,
        peak_hz: 4000.0,
        q: 1.0,
        flat: 0.0,
    };
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spec {
    pub class: Class,
    pub shape: Shape,
    /// Voicing, 0..1 of a vowel's.
    pub voice: f32,
    pub hiss: Hiss,
    /// The usual length in milliseconds; for a plosive, of its closure.
    pub ms: f32,
}

impl Phone {
    pub fn spec(self) -> Spec {
        use Phone::*;
        let vowel = |f1, f2, f3, f4| Spec {
            class: Class::Vowel,
            shape: Shape::open(f1, f2, f3, f4),
            voice: 1.0,
            hiss: Hiss::NONE,
            ms: 105.0,
        };
        let glide = |f1, f2, f3, voice| Spec {
            class: Class::Glide,
            shape: Shape::open(f1, f2, f3, 3400.0),
            voice,
            hiss: Hiss::NONE,
            ms: 65.0,
        };
        let nasal = |f2, f3, b| Spec {
            class: Class::Nasal,
            shape: Shape {
                formants: [480.0, f2, f3, 3400.0, 4300.0],
                bandwidths: [50.0, b, b, 300.0, 350.0],
                nasal: 1.0,
            },
            voice: 1.0,
            hiss: Hiss::NONE,
            ms: 85.0,
        };
        // A closed mouth: the formants are where the neighbouring vowels' transitions point.
        let closed = |f2, f3| Shape {
            formants: [220.0, f2, f3, 3400.0, 4300.0],
            bandwidths: [70.0, 110.0, 160.0, 220.0, 280.0],
            nasal: 0.0,
        };
        let fricative = |f2, f3, voice, hiss, ms| Spec {
            class: Class::Fricative,
            shape: Shape {
                formants: [300.0, f2, f3, 3400.0, 4300.0],
                ..closed(f2, f3)
            },
            voice,
            hiss,
            ms,
        };
        let plosive = |f2, f3, voice, hiss| Spec {
            class: Class::Plosive,
            shape: closed(f2, f3),
            voice,
            hiss,
            ms: 55.0,
        };
        let hiss = |level, peak_hz, q, flat| Hiss {
            level,
            peak_hz,
            q,
            flat,
        };
        let gap = |class, ms| Spec {
            class,
            shape: SCHWA,
            voice: 0.0,
            hiss: Hiss::NONE,
            ms,
        };
        match self {
            A => vowel(680.0, 1200.0, 2550.0, 3400.0),
            E => vowel(450.0, 1950.0, 2700.0, 3600.0),
            I => vowel(300.0, 2300.0, 3000.0, 3700.0),
            O => vowel(470.0, 920.0, 2550.0, 3300.0),
            U => vowel(320.0, 700.0, 2500.0, 3350.0),
            Y => vowel(310.0, 1750.0, 2350.0, 3350.0),
            Ae => vowel(680.0, 1580.0, 2500.0, 3450.0),
            Oe => vowel(450.0, 1580.0, 2450.0, 3500.0),
            Schwa => Spec {
                shape: SCHWA,
                ..vowel(0.0, 0.0, 0.0, 0.0)
            },
            J => glide(260.0, 2070.0, 3020.0, 0.65),
            W => glide(290.0, 610.0, 2150.0, 0.65),
            V => glide(300.0, 1000.0, 2300.0, 0.6),
            L => glide(310.0, 1050.0, 2880.0, 0.7),
            R => Spec {
                class: Class::Trill,
                ms: 60.0,
                ..glide(450.0, 1350.0, 2300.0, 0.8)
            },
            M => nasal(1270.0, 2130.0, 200.0),
            N => nasal(1340.0, 2470.0, 300.0),
            Ng => nasal(2000.0, 2900.0, 300.0),
            H => Spec {
                voice: 0.0,
                ..gap(Class::Breath, 75.0)
            },
            S => fricative(1500.0, 2530.0, 0.0, hiss(0.55, 5800.0, 2.5, 0.1), 105.0),
            Sh => fricative(1840.0, 2750.0, 0.0, hiss(0.6, 2900.0, 2.0, 0.15), 105.0),
            F => fricative(1100.0, 2080.0, 0.0, hiss(0.22, 4500.0, 0.6, 0.6), 100.0),
            Z => fricative(1500.0, 2530.0, 0.3, hiss(0.3, 5800.0, 2.5, 0.1), 75.0),
            P => plosive(1100.0, 2150.0, 0.0, hiss(0.35, 1200.0, 0.6, 0.6)),
            T => plosive(1600.0, 2600.0, 0.0, hiss(0.6, 4800.0, 1.5, 0.2)),
            K => plosive(1990.0, 2850.0, 0.0, hiss(0.6, 2400.0, 3.0, 0.1)),
            B => plosive(1100.0, 2150.0, 0.15, hiss(0.25, 1200.0, 0.6, 0.6)),
            D => plosive(1600.0, 2600.0, 0.15, hiss(0.4, 4800.0, 1.5, 0.2)),
            G => plosive(1990.0, 2850.0, 0.15, hiss(0.4, 2400.0, 3.0, 0.1)),
            Stop => gap(Class::GlottalStop, 55.0),
            Pause => gap(Class::Pause, 60.0),
        }
    }

    pub fn class(self) -> Class {
        self.spec().class
    }

    /// The breath after a voiceless plosive's release, in milliseconds: short, as in Finnish,
    /// and longer the further back the closure is.
    pub fn puff_ms(self) -> f32 {
        match self {
            Phone::P => 10.0,
            Phone::T => 14.0,
            Phone::K => 22.0,
            _ => 0.0,
        }
    }
}

/// The mouth at rest: a uniform tube.
pub const SCHWA: Shape = Shape {
    formants: [500.0, 1500.0, 2500.0, 3500.0, 4300.0],
    bandwidths: [67.5, 97.5, 157.5, 200.0, 260.0],
    nasal: 0.0,
};

//! The four structures the tank can take: the MT-32's Room, Hall, Plate and Tap Delay.
//!
//! Room, Hall and Plate follow the layout of the MT-32's reverb as the Munt emulator documents
//! it: three allpasses, an entrance delay with a low-pass, three combs with low-passes in their
//! loops, and output taps read from inside the comb lines. The lengths are in the same range,
//! not copied. Tap Delay is one long loop heard half way on the left and at its end on the right.

/// Which structure the tank takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VintageMode {
    Room,
    Hall,
    Plate,
    TapDelay,
}

impl VintageMode {
    pub const ALL: [Self; 4] = [Self::Room, Self::Hall, Self::Plate, Self::TapDelay];

    /// The contract id, as stored in plugin state.
    pub fn id(self) -> &'static str {
        match self {
            Self::Room => "room",
            Self::Hall => "hall",
            Self::Plate => "plate",
            Self::TapDelay => "tap",
        }
    }
}

pub(super) const ALLPASSES: usize = 3;
pub(super) const COMBS: usize = 3;
pub(super) const TAPS: usize = 3;

/// One output tap: `sign` times comb `comb`'s line, `ms` back from its newest sample.
#[derive(Clone, Copy, Debug)]
pub(super) struct Tap {
    pub comb: usize,
    pub ms: f32,
    pub sign: f32,
}

const fn tap(comb: usize, ms: f32, sign: f32) -> Tap {
    Tap { comb, ms, sign }
}

/// Room, Hall and Plate.
#[derive(Clone, Copy, Debug)]
pub(super) struct CombShape {
    pub allpass_ms: [f32; ALLPASSES],
    pub entrance_ms: f32,
    /// Corner of the low-pass on the way into the combs.
    pub entrance_hz: f32,
    pub comb_ms: [f32; COMBS],
    /// Corner of the low-pass in every comb's loop.
    pub damping_hz: f32,
    pub left: [Tap; TAPS],
    pub right: [Tap; TAPS],
    /// Output gain, so the modes sound about equally loud.
    pub level: f32,
}

/// Mid-sized, dark entrance, early taps close to the entrance.
pub(super) const ROOM: CombShape = CombShape {
    allpass_ms: [30.7, 22.9, 2.6],
    entrance_ms: 21.4,
    entrance_hz: 5_000.0,
    comb_ms: [73.1, 88.9, 113.3],
    damping_hz: 6_000.0,
    left: [tap(0, 73.1, 1.0), tap(1, 4.4, 1.0), tap(2, 61.3, -1.0)],
    right: [tap(0, 36.7, 1.0), tap(1, 49.1, -1.0), tap(2, 4.6, 1.0)],
    level: 0.5,
};

/// Longer lines, a later entrance, the darkest loop.
pub(super) const HALL: CombShape = CombShape {
    allpass_ms: [41.3, 25.1, 5.6],
    entrance_ms: 30.2,
    entrance_hz: 4_000.0,
    comb_ms: [81.7, 110.9, 141.1],
    damping_hz: 4_500.0,
    left: [tap(0, 81.7, 1.0), tap(1, 55.0, -1.0), tap(2, 141.1, 1.0)],
    right: [tap(0, 40.6, 1.0), tap(1, 110.3, 1.0), tap(2, 71.0, -1.0)],
    level: 0.56,
};

/// Almost no entrance delay and a bright loop: the metallic sheen of a plate.
pub(super) const PLATE: CombShape = CombShape {
    allpass_ms: [30.2, 20.3, 4.8],
    entrance_ms: 3.7,
    entrance_hz: 12_000.0,
    comb_ms: [70.5, 88.3, 110.7],
    damping_hz: 9_000.0,
    left: [tap(0, 70.5, 1.0), tap(1, 22.4, -1.0), tap(2, 55.3, 1.0)],
    right: [tap(0, 35.5, 1.0), tap(1, 66.5, 1.0), tap(2, 9.1, -1.0)],
    level: 0.46,
};

/// The shape of Room, Hall or Plate. Tap Delay has none; it gets Room's, which it never uses.
pub(super) fn comb_shape(mode: VintageMode) -> &'static CombShape {
    match mode {
        VintageMode::Room | VintageMode::TapDelay => &ROOM,
        VintageMode::Hall => &HALL,
        VintageMode::Plate => &PLATE,
    }
}

/// Tap Delay's loop gain: each pass round the loop is this much quieter (−6.9 dB), so the
/// echoes fall 60 dB in about nine passes.
pub(super) const TAP_FEEDBACK: f32 = 0.45;
pub(super) const TAP_ENTRANCE_HZ: f32 = 6_000.0;
pub(super) const TAP_DAMPING_HZ: f32 = 5_000.0;
pub(super) const TAP_LEVEL: f32 = 0.85;

/// Tap Delay's loop length for a decay of `time_s`: with the gain fixed, the time sets the
/// spacing, as on the MT-32, and the echoes still fall 60 dB in `time_s`. Left echoes every
/// half loop, alternating with the right.
pub(super) fn tap_loop_ms(time_s: f32) -> f32 {
    1000.0 * time_s * tap_db_per_pass() / 60.0
}

/// The time whose loop is `loop_ms` long: the inverse of [`tap_loop_ms`].
pub(super) fn tap_time_s(loop_ms: f32) -> f32 {
    60.0 * loop_ms / (1000.0 * tap_db_per_pass())
}

fn tap_db_per_pass() -> f32 {
    -20.0 * TAP_FEEDBACK.log10()
}

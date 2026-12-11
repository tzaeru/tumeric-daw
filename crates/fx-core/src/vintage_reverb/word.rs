//! The tank's fixed-point word: every value it stores or passes on is truncated to a grid of
//! 2^(1 − bits), as the era's integer arithmetic did.
//!
//! The word is staged against programme level, not full scale: the tank works [`TANK_GAIN`]
//! times hotter than its input, so a mix at −18 dBFS RMS sits at the top of the word, where
//! 12 bits leave the tail its full decay and 8 bits a grainy but audible one at −30 dBFS.

/// The level of the tank against its input: +18 dB.
pub(super) const TANK_GAIN: f32 = 8.0;
/// Values beyond this are held there, as saturating fixed-point arithmetic would: room for
/// 12 dB above a full-scale input, which only a sustained full-scale tone at a comb's resonance
/// reaches.
pub(super) const HEADROOM: f32 = 4.0 * TANK_GAIN;

#[derive(Clone, Copy, Debug)]
pub(super) struct Word {
    step: f32,
    steps_per_unit: f32,
}

impl Word {
    pub fn new(bits: u32) -> Self {
        let steps_per_unit = 2f32.powi(bits as i32 - 1);
        Self {
            step: 1.0 / steps_per_unit,
            steps_per_unit,
        }
    }

    /// Truncates toward zero. A value can only lose magnitude, so a loop with gain below one dies
    /// to exact silence instead of hanging in a limit cycle, as rounding to nearest could.
    #[inline]
    pub fn apply(&self, x: f32) -> f32 {
        (x.clamp(-HEADROOM, HEADROOM) * self.steps_per_unit).trunc() * self.step
    }
}

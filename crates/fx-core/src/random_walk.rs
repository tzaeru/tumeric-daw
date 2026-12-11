//! A slow random wander in about −1..1: a new random level every so often, at random within a
//! range of holds, smoothed by two one-pole low-passes so it never steps. The same seed always
//! walks the same way, so renders repeat exactly. The Delay's wobble and the Ambience's drift
//! are each one.

use crate::one_pole::OnePole;
use crate::rng::Rng;

#[derive(Clone, Copy, Debug)]
pub struct RandomWalk {
    rng: Rng,
    seed: u32,
    level: f32,
    countdown: u32,
    smoothing: [OnePole; 2],
    shortest_hold_s: f32,
    hold_spread_s: f32,
    smoothing_hz: f32,
    /// How often [`next`](Self::next) is called, per second.
    update_rate: f32,
}

impl RandomWalk {
    /// Holds each level `shortest_hold_s` plus up to `hold_spread_s` seconds, smoothed at
    /// `smoothing_hz`, for [`next`](Self::next) called `update_rate` times a second.
    pub fn new(
        seed: u32,
        shortest_hold_s: f32,
        hold_spread_s: f32,
        smoothing_hz: f32,
        update_rate: f32,
    ) -> Self {
        Self {
            rng: Rng::new(seed),
            seed,
            level: 0.0,
            countdown: 0,
            smoothing: [OnePole::new(smoothing_hz, update_rate); 2],
            shortest_hold_s,
            hold_spread_s,
            smoothing_hz,
            update_rate,
        }
    }

    /// Back to the start of its walk.
    pub fn reset(&mut self) {
        *self = Self::new(
            self.seed,
            self.shortest_hold_s,
            self.hold_spread_s,
            self.smoothing_hz,
            self.update_rate,
        );
    }

    #[inline]
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> f32 {
        if self.countdown == 0 {
            self.level = self.rng.next_bipolar();
            let seconds = self.shortest_hold_s + self.hold_spread_s * self.rng.next_unit();
            self.countdown = ((seconds * self.update_rate) as u32).max(1);
        }
        self.countdown -= 1;
        let once = self.smoothing[0].lowpass(self.level);
        self.smoothing[1].lowpass(once)
    }
}

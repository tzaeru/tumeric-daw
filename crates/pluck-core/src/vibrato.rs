//! A light vibrato that starts after a delay and fades in, as a player's would.

use std::f32::consts::TAU;

/// After the delay, the vibrato reaches its full depth over this time.
const FADE_SECONDS: f32 = 0.4;

#[derive(Clone, Copy, Debug, Default)]
pub struct Vibrato {
    /// Seconds since the note started.
    time: f32,
}

impl Vibrato {
    pub fn restart(&mut self) {
        self.time = 0.0;
    }

    /// Moves on by `seconds` and returns the pitch factor there.
    pub fn advance(&mut self, cents: f32, hz: f32, delay: f32, seconds: f32) -> f32 {
        self.time += seconds;
        let since = self.time - delay;
        if cents <= 0.0 || since <= 0.0 {
            return 1.0;
        }
        let depth = cents * (since / FADE_SECONDS).min(1.0);
        let swing = depth * (TAU * hz * since).sin();
        (swing / 1200.0).exp2()
    }
}

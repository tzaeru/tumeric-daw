//! A value that moves in a straight line to each new target over a fixed number of steps, for
//! controls an effect recomputes on a control tick (delay lengths, loop gains, tap positions)
//! and must not step in between.

#[derive(Clone, Copy, Debug, Default)]
pub struct Ramp {
    current: f32,
    step: f32,
}

impl Ramp {
    /// Starts moving to `target`, arriving after `steps` calls to [`advance`](Self::advance); jumps
    /// there at once when `snap` is set.
    pub fn retarget(&mut self, target: f32, steps: usize, snap: bool) {
        if snap {
            self.current = target;
        }
        self.step = (target - self.current) / steps.max(1) as f32;
    }

    /// Moves one step and returns the value.
    #[inline]
    pub fn advance(&mut self) -> f32 {
        self.current += self.step;
        self.current
    }
}

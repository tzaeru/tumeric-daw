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

/// `N` ramps that move together, side by side so that they advance at once.
#[derive(Clone, Copy, Debug)]
pub struct RampBank<const N: usize> {
    current: [f32; N],
    step: [f32; N],
}

impl<const N: usize> Default for RampBank<N> {
    fn default() -> Self {
        Self {
            current: [0.0; N],
            step: [0.0; N],
        }
    }
}

impl<const N: usize> RampBank<N> {
    /// As [`Ramp::retarget`], for each ramp.
    pub fn retarget(&mut self, targets: &[f32; N], steps: usize, snap: bool) {
        if snap {
            self.current = *targets;
        }
        let steps = steps.max(1) as f32;
        self.step = std::array::from_fn(|i| (targets[i] - self.current[i]) / steps);
    }

    /// Moves every ramp one step and returns the values.
    #[inline]
    pub fn advance(&mut self) -> &[f32; N] {
        for (current, step) in self.current.iter_mut().zip(&self.step) {
            *current += step;
        }
        &self.current
    }
}

//! The tank's own, slower clock, with the era's cheap conversion around it: the host signal is
//! read at each internal tick by linear interpolation, and the tank's output is interpolated
//! linearly back to the host rate. The low-passes on either side (in the parent module) keep
//! most, not all, of what lies above the internal Nyquist out.

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Clock {
    /// How far into the current internal period the host is, 0..1.
    phase: f64,
    previous_input: f32,
    /// The tank's last two outputs, older first.
    outputs: [[f32; 2]; 2],
}

impl Clock {
    /// Advances one host sample of `input`. `ratio` is the internal rate over the host rate,
    /// held to 0..=1; `tick` runs the tank for one internal sample. Returns the tank's output at
    /// the host rate, one internal sample late.
    #[inline]
    pub fn advance(
        &mut self,
        input: f32,
        ratio: f64,
        mut tick: impl FnMut(f32) -> [f32; 2],
    ) -> [f32; 2] {
        // Above 1 the phase would creep past one tick per sample and the interpolation below
        // would turn into an ever wilder extrapolation.
        let ratio = ratio.clamp(f64::MIN_POSITIVE, 1.0);
        self.phase += ratio;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
            // The tick fell this many host samples ago, between the previous input and this one.
            let ago = (self.phase / ratio) as f32;
            let sample = input + (self.previous_input - input) * ago;
            self.outputs = [self.outputs[1], tick(sample)];
        }
        self.previous_input = input;
        let t = self.phase as f32;
        let [older, newer] = self.outputs;
        [
            older[0] + (newer[0] - older[0]) * t,
            older[1] + (newer[1] - older[1]) * t,
        ]
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Whether the tank's last two outputs were exact silence, so the output is too.
    pub fn is_silent(&self) -> bool {
        self.outputs == [[0.0; 2]; 2]
    }
}

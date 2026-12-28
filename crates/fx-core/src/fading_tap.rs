//! A read position on a delay line that moves by crossfading from the old position to the new
//! one, instead of sliding there and bending the pitch of what passes (or, sliding away faster
//! than the line fills, playing it backwards). The Delay's echoes, the reverbs' predelays and
//! taps, and the vintage reverb's tap-delay loop all read through one.

use crate::delay_line::DelayLine;

#[derive(Clone, Copy, Debug)]
pub struct FadingTap {
    /// The delay in use, in samples.
    delay: f32,
    /// The delay being faded to, while fading.
    next: f32,
    /// The delay asked for.
    target: f32,
    /// Progress of the crossfade from `delay` to `next`, 0..1, while fading.
    fade: f32,
    step: f32,
    fading: bool,
    /// Moves smaller than this many samples slide instead of crossfading.
    slide_below: f32,
}

impl FadingTap {
    /// A tap at `delay` samples that crossfades over `fade_samples`.
    pub fn new(delay: f32, fade_samples: f32) -> Self {
        Self {
            delay,
            next: delay,
            target: delay,
            fade: 0.0,
            step: 1.0 / fade_samples.max(1.0),
            fading: false,
            slide_below: 0.0,
        }
    }

    /// Lets moves smaller than `samples` slide there instead, for delays that follow a gliding
    /// control in tiny steps.
    pub fn sliding_below(mut self, samples: f32) -> Self {
        self.slide_below = samples;
        self
    }

    /// Asks for a new delay: a crossfade there starts once any running one ends. `snap` jumps
    /// at once.
    pub fn set(&mut self, delay: f32, snap: bool) {
        if snap {
            self.delay = delay;
            self.next = delay;
            self.fading = false;
        }
        self.target = delay;
    }

    /// The delay in use, in samples.
    pub fn delay(&self) -> f32 {
        self.delay
    }

    /// The longest delay it reads now or is heading for.
    pub fn longest(&self) -> f32 {
        self.delay.max(self.next).max(self.target)
    }

    /// The line's output at the tap, advancing any crossfade by one sample. Call it before
    /// pushing this sample, as [`DelayLine::read`].
    #[inline]
    pub fn read(&mut self, line: &DelayLine) -> f32 {
        self.read_offset(line, 0.0)
    }

    /// [`read`](Self::read) `offset` samples further back, as a wobble or a share of the delay.
    #[inline]
    pub fn read_offset(&mut self, line: &DelayLine, offset: f32) -> f32 {
        self.read_with(|delay| line.read(delay + offset))
    }

    /// [`read`](Self::read) at the nearest whole sample, without interpolation: cheaper, for
    /// taps that stand still between moves.
    #[inline]
    pub fn read_whole(&mut self, line: &DelayLine) -> f32 {
        // `round` would be a library call, for every tap and sample.
        self.read_with(|delay| line.at((delay + 0.5).max(1.0) as usize))
    }

    #[inline]
    fn read_with(&mut self, read: impl Fn(f32) -> f32) -> f32 {
        if !self.fading && self.target != self.delay {
            if (self.target - self.delay).abs() < self.slide_below {
                self.delay = self.target;
            } else {
                self.next = self.target;
                self.fade = 0.0;
                self.fading = true;
            }
        }
        let from = read(self.delay);
        if !self.fading {
            return from;
        }
        let to = read(self.next);
        self.fade += self.step;
        if self.fade >= 1.0 {
            self.delay = self.next;
            self.fading = false;
            return to;
        }
        from + (to - from) * self.fade
    }
}

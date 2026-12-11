//! One SID oscillator: a 24-bit phase accumulator and the 23-bit noise register it clocks.
//!
//! The accumulator lives in the top 24 bits of a `u32`, with 8 fractional bits below, so the
//! pitch is exact at any internal sample rate while the waveforms read the same bits as on the
//! chip. The noise register is clocked on every rising edge of accumulator bit 19, sixteen
//! times per cycle, while a waveform reads it; otherwise its sequence pauses.

/// Accumulator bit 19, the noise clock, in the `u32` phase.
const NOISE_CLOCK_BIT: u32 = 1 << 27;
/// Accumulator bit 23, the most significant: sync and ring modulation read it.
const MSB: u32 = 1 << 31;

/// The noise register's state after power-on.
pub(crate) const NOISE_RESET: u32 = 0x7F_FFF8;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Oscillator {
    phase: u32,
    noise: Noise,
}

impl Oscillator {
    pub const fn new() -> Self {
        Self {
            phase: 0,
            noise: Noise(NOISE_RESET),
        }
    }

    /// Phase 0 and the noise register at `noise_seed` (any non-zero 23-bit value).
    pub fn reset(&mut self, noise_seed: u32) {
        self.phase = 0;
        let seed = noise_seed & 0x7F_FFFF;
        self.noise = Noise(if seed == 0 { NOISE_RESET } else { seed });
    }

    /// Advances by `increment` (phase units per sample, see `increment`) and returns whether
    /// the most significant bit rose, which syncs the next oscillator. The noise register is
    /// only clocked when `clock_noise` is set: when nothing reads it, its sequence just pauses.
    #[inline]
    pub fn step(&mut self, increment: u32, clock_noise: bool) -> bool {
        let old = self.phase;
        let new = old.wrapping_add(increment);
        self.phase = new;
        if clock_noise {
            for _ in 0..noise_clocks(old, increment as u64) {
                self.noise.clock();
            }
        }
        // The increment is under half a cycle, so the top bit can only have risen if it was
        // clear before and is set now.
        !old & new & MSB != 0
    }

    /// `steps` steps at once, for a voice that is silent: no sync, so it cannot report the top
    /// bit rising.
    #[inline]
    pub fn skip(&mut self, increment: u32, steps: u32, clock_noise: bool) {
        let distance = increment as u64 * steps as u64;
        if clock_noise {
            for _ in 0..noise_clocks(self.phase, distance) {
                self.noise.clock();
            }
        }
        self.phase = self.phase.wrapping_add(distance as u32);
    }

    /// Steps once per entry of `accumulators`, writing the accumulator after each step, and the
    /// noise register's output into `noise` when given (which also clocks the register). No
    /// sync: with no noise to clock, the phases are worked out directly.
    #[inline]
    pub fn run(&mut self, increment: u32, accumulators: &mut [u32], noise: Option<&mut [u16]>) {
        match noise {
            Some(noise) => {
                for (accumulator, noise) in accumulators.iter_mut().zip(noise) {
                    self.step(increment, true);
                    *accumulator = self.accumulator();
                    *noise = self.noise();
                }
            }
            None => {
                let start = self.phase;
                for (step, accumulator) in accumulators.iter_mut().enumerate() {
                    *accumulator = start.wrapping_add(increment.wrapping_mul(step as u32 + 1)) >> 8;
                }
                let steps = accumulators.len() as u32;
                self.phase = start.wrapping_add(increment.wrapping_mul(steps));
            }
        }
    }

    /// Hard sync: restart the cycle.
    #[inline]
    pub fn sync(&mut self) {
        self.phase = 0;
    }

    /// The 24-bit accumulator.
    #[inline]
    pub fn accumulator(&self) -> u32 {
        self.phase >> 8
    }

    /// The noise register's 12-bit output.
    #[inline]
    pub fn noise(&self) -> u16 {
        self.noise.output()
    }
}

/// How many times the noise clock bit rises while the phase advances by `distance` from `old`:
/// once wherever the phase passes an odd multiple of the bit.
#[inline]
fn noise_clocks(old: u32, distance: u64) -> u32 {
    const SHIFT: u32 = NOISE_CLOCK_BIT.trailing_zeros() + 1;
    let start = old as u64 + NOISE_CLOCK_BIT as u64;
    (((start + distance) >> SHIFT) - (start >> SHIFT)) as u32
}

/// Phase increment per sample for `hz` at `sample_rate`.
pub(crate) fn increment(hz: f32, sample_rate: f32) -> u32 {
    let cycles = (hz as f64 / sample_rate as f64).clamp(0.0, 0.49);
    (cycles * 4_294_967_296.0) as u32
}

/// The 23-bit linear feedback shift register (taps at bits 22 and 17).
#[derive(Clone, Copy, Debug)]
struct Noise(u32);

impl Noise {
    #[inline]
    fn clock(&mut self) {
        let register = self.0;
        let feedback = ((register >> 22) ^ (register >> 17)) & 1;
        self.0 = ((register << 1) & 0x7F_FFFF) | feedback;
    }

    /// Register bits 22, 20, 16, 13, 11, 7, 4 and 2 as output bits 11 to 4.
    #[inline]
    fn output(&self) -> u16 {
        let r = self.0;
        (((r & 0x40_0000) >> 11)
            | ((r & 0x10_0000) >> 10)
            | ((r & 0x01_0000) >> 7)
            | ((r & 0x00_2000) >> 5)
            | ((r & 0x00_0800) >> 4)
            | ((r & 0x00_0080) >> 1)
            | ((r & 0x00_0010) << 1)
            | ((r & 0x00_0004) << 2)) as u16
    }
}

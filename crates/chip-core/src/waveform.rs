//! The SID's waveforms, read from the oscillator's 24-bit accumulator as 12-bit values.
//!
//! - Sawtooth: the accumulator's top 12 bits.
//! - Triangle: bits 22..11, inverted while the top bit is set, so it rises and falls once per
//!   cycle. Ring modulation replaces that top bit with its XOR against the source oscillator's.
//! - Pulse: all ones while the top 12 bits are at or above the 12-bit pulse width, else zero.
//! - Noise: eight bits of the 23-bit noise register (see `Noise`).
//!
//! Selecting several waveforms ANDs their outputs bit by bit, the usual approximation of what the
//! chip's shared output lines do.

/// Bits of one waveform in the chip's control register order.
const TRIANGLE: u8 = 1;
const SAW: u8 = 2;
const PULSE: u8 = 4;
const NOISE: u8 = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Waveform {
    Triangle,
    Saw,
    #[default]
    Pulse,
    Noise,
    TriangleSaw,
    TrianglePulse,
    SawPulse,
    TriangleSawPulse,
}

impl Waveform {
    pub const ALL: [Self; 8] = [
        Self::Triangle,
        Self::Saw,
        Self::Pulse,
        Self::Noise,
        Self::TriangleSaw,
        Self::TrianglePulse,
        Self::SawPulse,
        Self::TriangleSawPulse,
    ];

    fn bits(self) -> u8 {
        match self {
            Self::Triangle => TRIANGLE,
            Self::Saw => SAW,
            Self::Pulse => PULSE,
            Self::Noise => NOISE,
            Self::TriangleSaw => TRIANGLE | SAW,
            Self::TrianglePulse => TRIANGLE | PULSE,
            Self::SawPulse => SAW | PULSE,
            Self::TriangleSawPulse => TRIANGLE | SAW | PULSE,
        }
    }

    pub fn uses_pulse(self) -> bool {
        self.bits() & PULSE != 0
    }

    pub fn uses_triangle(self) -> bool {
        self.bits() & TRIANGLE != 0
    }

    /// The 12-bit output for a 24-bit `accumulator`. `ring_source` is the accumulator of the
    /// oscillator that ring-modulates this one, if ring modulation is on; `pulse_width` is the
    /// 12-bit register; `noise` the noise register's current 12-bit output.
    #[inline]
    pub fn output(
        self,
        accumulator: u32,
        ring_source: Option<u32>,
        pulse_width: u16,
        noise: u16,
    ) -> u16 {
        let bits = self.bits();
        let top12 = (accumulator >> 12) as u16 & 0xFFF;
        let mut out = 0xFFF;
        if bits & TRIANGLE != 0 {
            let msb_source = match ring_source {
                Some(source) => accumulator ^ source,
                None => accumulator,
            };
            let folded = if msb_source & 0x80_0000 != 0 {
                !accumulator
            } else {
                accumulator
            };
            out &= (folded >> 11) as u16 & 0xFFF;
        }
        if bits & SAW != 0 {
            out &= top12;
        }
        if bits & PULSE != 0 && top12 < pulse_width {
            out = 0;
        }
        if bits & NOISE != 0 {
            out &= noise;
        }
        out
    }
}

impl Waveform {
    /// `output` for a block of accumulator values, as -1..1 samples, with the waveform chosen
    /// once for the block so the common single waveforms run as plain loops. `ring` holds the
    /// ring source's accumulators when ring modulation is on, `noise` the noise register's
    /// outputs when the waveform is noise.
    #[inline]
    pub fn render(
        self,
        accumulators: &[u32],
        ring: Option<&[u32]>,
        pulse_width: u16,
        noise: &[u16],
        out: &mut [f32],
    ) {
        let samples = out.iter_mut().zip(accumulators);
        match (self, ring) {
            (Self::Saw, _) => {
                for (out, &accumulator) in samples {
                    *out = to_unit((accumulator >> 12) as u16 & 0xFFF);
                }
            }
            (Self::Pulse, _) => {
                for (out, &accumulator) in samples {
                    let high = (accumulator >> 12) as u16 & 0xFFF >= pulse_width;
                    *out = if high { to_unit(0xFFF) } else { to_unit(0) };
                }
            }
            (Self::Triangle, None) => {
                for (out, &accumulator) in samples {
                    let fold = if accumulator & 0x80_0000 != 0 {
                        0x7F_FFFF
                    } else {
                        0
                    };
                    *out = to_unit(((accumulator ^ fold) >> 11) as u16 & 0xFFF);
                }
            }
            (Self::Noise, _) => {
                for (out, &noise) in out.iter_mut().zip(noise) {
                    *out = to_unit(noise);
                }
            }
            (waveform, ring) => {
                for (i, (out, &accumulator)) in samples.enumerate() {
                    let ring_source = ring.map(|ring| ring[i]);
                    let noise = noise.get(i).copied().unwrap_or(0);
                    *out = to_unit(waveform.output(accumulator, ring_source, pulse_width, noise));
                }
            }
        }
    }
}

/// 12-bit waveform value to -1..1, centred like the chip's DAC.
#[inline]
pub fn to_unit(value: u16) -> f32 {
    (value as f32 - 2048.0) * (1.0 / 2048.0)
}

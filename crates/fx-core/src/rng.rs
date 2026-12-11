//! Small deterministic random numbers for modulation: no allocation, no global state.

/// A xorshift32 generator. The same seed always gives the same sequence.
#[derive(Clone, Copy, Debug)]
pub struct Rng(u32);

impl Rng {
    pub fn new(seed: u32) -> Self {
        Self(seed.max(1))
    }

    pub fn next_u32(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }

    /// Uniform in 0..1.
    pub fn next_unit(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 / (1u32 << 24) as f32
    }

    /// Uniform in -1..1.
    pub fn next_bipolar(&mut self) -> f32 {
        2.0 * self.next_unit() - 1.0
    }
}

/// A fixed random value in -1..1 for each `index`: the same index and seed always give the same
/// value, so a sample-and-hold sequence can be read at any position.
pub fn hash_bipolar(index: i64, seed: u32) -> f32 {
    // splitmix64
    let mut z = (index as u64)
        .wrapping_add((seed as u64) << 32)
        .wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    ((z >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0
}

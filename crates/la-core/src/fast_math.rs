//! A cheap `2^x` for the audio path: the pitch moves every sample under vibrato, and the
//! library `exp2` is a function call that costs several times this polynomial.

/// `2^x` for |x| < 126, accurate to about 2e-7 relative (a ten-thousandth of a cent).
#[inline]
pub(crate) fn exp2(x: f32) -> f32 {
    let x = x.clamp(-125.0, 125.0);
    // Whole part by truncation of a positive number, which is a plain conversion.
    let whole = (x + 126.0) as i32 - 126;
    let fraction = x - whole as f32 - 0.5;
    // 2^(f - 0.5) for f - 0.5 in -0.5..0.5, by its Taylor series.
    let y = fraction * std::f32::consts::LN_2;
    let series = 1.0
        + y * (1.0
            + y * (0.5 + y * (1.0 / 6.0 + y * (1.0 / 24.0 + y * (1.0 / 120.0 + y / 720.0)))));
    let scale = f32::from_bits(((whole + 127) as u32) << 23);
    series * std::f32::consts::SQRT_2 * scale
}

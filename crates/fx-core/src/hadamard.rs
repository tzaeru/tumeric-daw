//! The Hadamard matrix that mixes a feedback delay network's lines, applied in place by the
//! fast transform: orthogonal once scaled by 1/√N, so it moves energy between the lines without
//! adding or losing any.

/// Multiplies `values` by the N×N Sylvester Hadamard matrix (N a power of two) and by `scale`,
/// 1/√N to keep it orthogonal.
#[inline]
pub fn hadamard<const N: usize>(values: &mut [f32; N], scale: f32) {
    let mut half = 1;
    while half < N {
        for start in (0..N).step_by(2 * half) {
            for i in start..start + half {
                let (a, b) = (values[i], values[i + half]);
                values[i] = a + b;
                values[i + half] = a - b;
            }
        }
        half *= 2;
    }
    for value in values.iter_mut() {
        *value *= scale;
    }
}

/// The sign of the Sylvester Hadamard matrix's entry at `row`, `column`.
pub fn sign(row: usize, column: usize) -> f32 {
    if (row & column).count_ones().is_multiple_of(2) {
        1.0
    } else {
        -1.0
    }
}

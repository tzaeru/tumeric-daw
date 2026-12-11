//! Base64 (standard alphabet, padded) for plugin state in song files.

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Decodes canonical padded base64 and nothing else: no whitespace, padding only at the
/// end, and zero bits in a final partial group, so every text has exactly one meaning.
pub fn decode(text: &str) -> Result<Vec<u8>, String> {
    let bytes = text.as_bytes();
    if !bytes.len().is_multiple_of(4) {
        return Err(format!("length {} is not a multiple of 4", bytes.len()));
    }
    let padding = bytes.iter().rev().take_while(|&&b| b == b'=').count();
    if padding > 2 {
        return Err("too much padding".into());
    }
    let digits: Vec<u32> = bytes[..bytes.len() - padding]
        .iter()
        .map(|&b| {
            ALPHABET
                .iter()
                .position(|&a| a == b)
                .map(|p| p as u32)
                .ok_or_else(|| format!("invalid character {:?}", b as char))
        })
        .collect::<Result<_, _>>()?;
    let mut out = Vec::with_capacity(digits.len() * 3 / 4);
    for chunk in digits.chunks(4) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, &d)| n | d << (18 - 6 * i));
        let kept = chunk.len() - 1;
        let unused_bits = n & ((1u32 << (24 - 8 * kept)) - 1);
        if kept < 3 && unused_bits != 0 {
            return Err("non-zero bits after the last byte".into());
        }
        out.extend_from_slice(&n.to_be_bytes()[1..1 + kept]);
    }
    Ok(out)
}

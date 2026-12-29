//! The finished parts as the browser keeps them: 16-bit interleaved stereo, little-endian
//! (card #1816). Clipped to full scale as the desktop's parts are; anything not a number is silence.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

const FULL: f32 = 32767.0;

/// `samples` as bytes.
pub fn to_bytes(samples: &[f32]) -> Vec<u8> {
    samples
        .iter()
        .flat_map(|s| {
            let s = if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 };
            ((s * FULL).round() as i16).to_le_bytes()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_scale_clips_and_nan_is_silence() {
        let b = to_bytes(&[0.0, 1.0, -1.0, 2.0, -3.0, f32::NAN, 0.5]);
        let v: Vec<i16> = b.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect();
        assert_eq!(v, [0, 32767, -32767, 32767, -32767, 0, 16384]);
    }
}

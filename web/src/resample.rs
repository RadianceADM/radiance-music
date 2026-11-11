//! Linear interpolation to 44 100 Hz: enough for parts (Opus songs never come through here).

/// Streaming resampler of interleaved stereo; the state carries across `push` calls.
pub struct Resampler {
    /// Input frames advanced per output frame.
    step: f64,
    /// Position of the next output frame, in input frames from the start of `held`.
    phase: f64,
    held: Vec<f32>,
}

impl Resampler {
    pub fn new(from_hz: u32, to_hz: u32) -> Self {
        Resampler { step: from_hz as f64 / to_hz as f64, phase: 0.0, held: Vec::new() }
    }

    /// Append the resampled frames of `input` (interleaved stereo) to `out`.
    pub fn push(&mut self, input: &[f32], out: &mut Vec<f32>) {
        self.held.extend_from_slice(input);
        let frames = self.held.len() / 2;
        while self.phase + 1.0 < frames as f64 {
            let i = self.phase as usize;
            let f = (self.phase - i as f64) as f32;
            for c in 0..2 {
                let a = self.held[i * 2 + c];
                let b = self.held[(i + 1) * 2 + c];
                out.push(a + (b - a) * f);
            }
            self.phase += self.step;
        }
        let used = (self.phase as usize).min(frames);
        self.held.drain(..used * 2);
        self.phase -= used as f64;
    }

    pub fn reset(&mut self) {
        self.phase = 0.0;
        self.held.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_rate_is_a_copy_and_chunks_do_not_matter() {
        let input: Vec<f32> = (0..2000).map(|i| (i as f32 * 0.01).sin()).collect();
        let mut whole = Vec::new();
        Resampler::new(44_100, 44_100).push(&input, &mut whole);
        let mut chunked = Vec::new();
        let mut r = Resampler::new(44_100, 44_100);
        for c in input.chunks(246) {
            r.push(c, &mut chunked);
        }
        assert_eq!(whole, chunked);
        assert_eq!(&whole[..], &input[..whole.len()]);
    }

    #[test]
    fn down_rate_makes_the_right_count() {
        let input = vec![0.25f32; 2 * 48_000];
        let mut out = Vec::new();
        Resampler::new(48_000, 44_100).push(&input, &mut out);
        assert!((out.len() / 2).abs_diff(44_100) <= 2);
        assert!(out.iter().all(|s| (*s - 0.25).abs() < 1e-6));
    }
}

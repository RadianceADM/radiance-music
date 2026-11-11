//! The web player's mixer: a song's split parts summed sample-aligned, each with its slider gain
//! (gliding over 10 ms, so no clicks), then the loudness kept as the apps keep it: each part's power
//! is measured before its gain, the make-up gain is raised to match, and the look-ahead limiter keeps
//! the peaks under the ceiling. The sound comes out `LOOKAHEAD` (8 ms) late, as in the apps.
//!
//! Interleaved stereo f32. Pure Rust: the AudioWorklet binding comes later.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use radiance_core::loudness::{average, keep, makeup, Limiter, CEILING};

const CHANNELS: usize = 2;
/// A gain change glides in over this long (seconds).
const RAMP_S: f64 = 0.010;

pub struct Mixer {
    rate: u32,
    /// Each part's gain now (gliding), and where it is going.
    now: Vec<f32>,
    target: Vec<f64>,
    /// Each part's loudness (mean power before its gain) and how much of it has been heard.
    power: Vec<f64>,
    heard: Vec<f64>,
    /// (power, gain) per part for `makeup`, refilled each block (never grows after `new`).
    levels: Vec<(f64, f64)>,
    limiter: Limiter,
}

impl Mixer {
    pub fn new(parts: Vec<String>, rate: u32) -> Mixer {
        let n = parts.len();
        Mixer {
            rate,
            now: vec![1.0; n],
            target: vec![1.0; n],
            power: vec![0.0; n],
            heard: vec![0.0; n],
            levels: Vec::with_capacity(n),
            limiter: Limiter::new(CHANNELS, rate),
        }
    }

    /// The gains (0-1), in the order of the parts; each glides to its new value over 10 ms.
    pub fn set_gains(&mut self, gains: &[f64]) {
        for (t, g) in self.target.iter_mut().zip(gains) {
            *t = g.clamp(0.0, 1.0);
        }
    }

    /// Mixes `inputs` (one interleaved stereo block per part, in order) into `out`. A block shorter
    /// than `out` is silence past its end.
    pub fn process(&mut self, inputs: &[&[f32]], out: &mut [f32]) {
        out.fill(0.0);
        let frames = out.len() / CHANNELS;
        let step = (1.0 / (RAMP_S * self.rate as f64)) as f32;
        for (i, input) in inputs.iter().enumerate().take(self.now.len()) {
            let input = &input[..input.len().min(frames * CHANNELS)];
            // the loudness, before the gain; the part's own length is what was heard
            if !input.is_empty() {
                let mean = input.iter().map(|&x| x as f64 * x as f64).sum::<f64>() / input.len() as f64;
                let dt = (input.len() / CHANNELS) as f64 / self.rate as f64;
                self.heard[i] += dt;
                self.power[i] = average(self.power[i], mean, dt, self.heard[i]);
            }
            let target = self.target[i] as f32;
            let mut g = self.now[i];
            for (o, frame) in out.chunks_exact_mut(CHANNELS).zip(input.chunks_exact(CHANNELS)) {
                g = if g < target { (g + step).min(target) } else { (g - step).max(target) };
                for (o, s) in o.iter_mut().zip(frame) {
                    *o += s * g;
                }
            }
            // the gain keeps gliding over the silent rest of the block
            let rest = (frames - input.len() / CHANNELS) as f32;
            self.now[i] = if g < target { (g + step * rest).min(target) } else { (g - step * rest).max(target) };
        }
        self.levels.clear();
        self.levels.extend(self.power.iter().zip(&self.target).map(|(&p, &g)| (p, g)));
        // the song's own file is never heard in a split song: whole = 0
        let (make, ceiling) = keep(makeup(&self.levels), 0.0);
        debug_assert_eq!(ceiling, CEILING);
        self.limiter.process(out, make, ceiling);
    }

    /// After a seek: every part's loudness is heard afresh.
    pub fn seeked(&mut self) {
        self.heard.fill(0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 44_100;
    const LOOKAHEAD: usize = (0.008 * RATE as f32) as usize;

    fn names(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("p{i}")).collect()
    }

    fn sine(hz: f32, amp: f32, frames: usize) -> Vec<f32> {
        (0..frames)
            .flat_map(|i| {
                let s = amp * (std::f32::consts::TAU * hz * i as f32 / RATE as f32).sin();
                [s, s]
            })
            .collect()
    }

    #[test]
    fn all_at_full_is_the_song() {
        let frames = 4410;
        let parts: Vec<Vec<f32>> = [110.0, 220.0, 330.0, 440.0].iter().map(|&h| sine(h, 0.2, frames)).collect();
        let sum: Vec<f32> = (0..frames * 2).map(|i| parts.iter().map(|p| p[i]).sum()).collect();
        assert!(sum.iter().all(|s| s.abs() < 0.97));
        assert_eq!(makeup(&[(0.02, 1.0), (0.02, 1.0), (0.02, 1.0), (0.02, 1.0)]), 1.0);
        let mut mixer = Mixer::new(names(4), RATE);
        mixer.set_gains(&[1.0; 4]);
        let mut out = vec![0.0; frames * 2];
        let inputs: Vec<&[f32]> = parts.iter().map(|p| p.as_slice()).collect();
        mixer.process(&inputs, &mut out);
        // the limiter's look-ahead delays the sound
        let d = LOOKAHEAD * 2;
        for i in d..out.len() {
            assert!((out[i] - sum[i - d]).abs() < 1e-4, "at {i}: {} vs {}", out[i], sum[i - d]);
        }
    }

    #[test]
    fn no_vocals_leaves_out_the_vocals() {
        let frames = 22_050;
        let vocals = sine(330.0, 0.5, frames);
        let music = sine(110.0, 0.2, frames);
        let mut mixer = Mixer::new(names(2), RATE);
        mixer.set_gains(&[1.0, 0.0]);
        let mut out = vec![0.0; frames * 2];
        mixer.process(&[&music, &vocals], &mut out);
        let from = 2000 * 2; // after the ramp and the look-ahead
        let delayed = &vocals[from - LOOKAHEAD * 2..out.len() - LOOKAHEAD * 2];
        let o = &out[from..];
        // the music alone must be heard, so the check isn't of silence
        assert!(o.iter().any(|s| s.abs() > 0.1));
        let dot: f64 = o.iter().zip(delayed).map(|(a, b)| *a as f64 * *b as f64).sum();
        let norm = |x: &[f32]| x.iter().map(|a| (*a as f64).powi(2)).sum::<f64>().sqrt();
        let corr = dot / (norm(o) * norm(delayed));
        assert!(corr.abs() < 0.01, "correlation {corr}");
    }

    #[test]
    fn the_ceiling_holds() {
        let frames = 22_050;
        let parts: Vec<Vec<f32>> = (0..4).map(|_| vec![0.6; frames * 2]).collect();
        let inputs: Vec<&[f32]> = parts.iter().map(|p| p.as_slice()).collect();
        let mut mixer = Mixer::new(names(4), RATE);
        mixer.set_gains(&[1.0; 4]);
        let mut out = vec![0.0; frames * 2];
        mixer.process(&inputs, &mut out);
        assert!(out.iter().any(|s| s.abs() > 0.5), "something is heard");
        assert!(out.iter().all(|s| s.abs() <= 0.97 + 1e-6), "peak {}", out.iter().fold(0.0f32, |p, s| p.max(s.abs())));
    }

    #[test]
    fn a_gain_change_ramps_without_a_jump() {
        let frames = 4410;
        let input = vec![0.5f32; frames * 2];
        let mut mixer = Mixer::new(names(1), RATE);
        let mut out = vec![0.0; frames * 2];
        mixer.process(&[&input], &mut out); // settled at full
        mixer.set_gains(&[0.0]);
        mixer.process(&[&input], &mut out);
        let worst = out.chunks_exact(2).collect::<Vec<_>>().windows(2).map(|w| (w[1][0] - w[0][0]).abs()).fold(0.0f32, f32::max);
        assert!(worst <= 0.5 / 441.0 + 1e-4, "step {worst}");
        assert!(worst > 0.0, "it did ramp");
    }

    #[test]
    fn parts_of_different_lengths_end_in_silence() {
        let long = vec![0.3f32; 2000];
        let short = vec![0.3f32; 600];
        let empty: Vec<f32> = vec![];
        let mut mixer = Mixer::new(names(3), RATE);
        let mut out = vec![9.0; 2000];
        mixer.process(&[&long, &short, &empty], &mut out);
        assert!(out.iter().all(|s| s.is_finite()));
        // the sound is 8 ms late: look where the short part has ended and where it was playing
        assert!(out[1500] < out[1000] - 0.1, "the short part ends: {} vs {}", out[1500], out[1000]);
        mixer.seeked();
        mixer.process(&[&short], &mut out);
    }

    #[test]
    fn process_does_not_allocate() {
        let input = vec![0.3f32; 1024];
        let mut mixer = Mixer::new(names(4), RATE);
        let mut out = vec![0.0; 1024];
        mixer.process(&[&input, &input, &input, &input], &mut out);
        let (cap, ptr) = (mixer.levels.capacity(), mixer.levels.as_ptr());
        for _ in 0..200 {
            mixer.set_gains(&[1.0, 0.5, 0.0, 1.0]);
            mixer.process(&[&input, &input, &input, &input], &mut out);
        }
        assert_eq!((mixer.levels.capacity(), mixer.levels.as_ptr()), (cap, ptr));
        assert_eq!(cap, 4);
    }
}

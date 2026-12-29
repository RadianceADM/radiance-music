//! The howl guard: with speakers, the mic can hear its own voice back and howl. A howl is one pure note that keeps
//! growing; the guard finds it within ~100 ms and cuts that note with a narrow notch (up to four), and if the sound
//! still keeps growing, turns the voice down (ducks) until it settles.

use crate::dsp::Biquad;

/// What the guard is doing (the Sing view says so).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HowlState {
    Quiet,
    Notching { hz: f32 },
    Ducking,
}

pub struct HowlGuard {
    rate: f32,
    /// The frame being gathered for a look (21 ms at 48 kHz).
    frame: Vec<f32>,
    size: usize,
    /// Samples since the last look.
    fresh: usize,
    /// The last frames' (level dB, strongest note Hz, how much of the sound it is 0..1).
    seen: Vec<(f32, f32, f32)>,
    notches: Vec<(f32, Biquad)>,
    /// When the newest notch went in (samples ago), for how long it's said.
    since_notch: usize,
    /// The voice turned down: its gain now and where it's going; how long it has been calm.
    duck: f32,
    ducking: bool,
    calm: usize,
    /// Levels since the newest notch, to see if it still grows.
    after: Vec<f32>,
    /// The notes looked at: 1/6 octave apart from 100 Hz to 6 kHz.
    bins: Vec<f32>,
    /// A Hann window, the frame's length.
    window: Vec<f32>,
}

const MOST_NOTCHES: usize = 4;
const NOTCH_Q: f64 = 10.0;
/// How long a notch stays after the last howl (s).
const NOTCH_S: f32 = 10.0;
/// A howl: one note, most of the sound, growing a steady ≥ 1 dB a look (half a frame) for 3 looks.
const PURE: f32 = 0.5;
const GROWS_DB: f32 = 1.2;
/// Turned down this much while it still grows after notching.
const DUCK_DB: f32 = -12.0;
/// Half a second of looks.
const HELD_LOOKS: usize = 47;

impl HowlGuard {
    pub fn new(rate: u32) -> Self {
        let rate = rate as f32;
        let size = ((rate * 0.021) as usize).next_power_of_two().min(2048);
        let mut bins = Vec::new();
        let mut f = 100.0f32;
        while f < 6000.0f32.min(rate * 0.45) {
            bins.push(f);
            f *= 2f32.powf(1.0 / 6.0);
        }
        let window = (0..size).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / size as f32).cos()).collect();
        HowlGuard { window, rate, frame: Vec::with_capacity(2 * size), size, fresh: 0, seen: Vec::new(), notches: Vec::new(), since_notch: usize::MAX / 2, duck: 1.0, ducking: false, calm: 0, after: Vec::new(), bins }
    }

    /// The voice, in place.
    pub fn process(&mut self, mono: &mut [f32]) -> HowlState {
        let duck_to = 10f32.powf(DUCK_DB / 20.0);
        let step = 1.0 / (0.010 * self.rate); // ducking moves over ~10 ms
        for v in mono.iter_mut() {
            let mut x = *v as f64;
            for (_, n) in self.notches.iter_mut() {
                x = n.run(x);
            }
            let target = if self.ducking { duck_to } else { 1.0 };
            self.duck += (target - self.duck).clamp(-step, step);
            let y = x as f32 * self.duck;
            *v = y;
            self.frame.push(y);
            self.fresh += 1;
            // a look every half frame, at the newest frame's worth
            if self.frame.len() >= self.size && self.fresh >= self.size / 2 {
                let extra = self.frame.len() - self.size;
                self.frame.drain(..extra);
                self.look();
                self.fresh = 0;
            }
        }
        self.since_notch = self.since_notch.saturating_add(mono.len());
        // long over: the voice gets those notes back (a howl that returns is caught again)
        if !self.ducking && self.since_notch > (self.rate * NOTCH_S) as usize {
            self.notches.clear();
        }
        if self.ducking {
            HowlState::Ducking
        } else if self.since_notch < (self.rate * 3.0) as usize {
            HowlState::Notching { hz: self.notches.last().map(|n| n.0).unwrap_or(0.0) }
        } else {
            HowlState::Quiet
        }
    }

    /// A frame's look: its level, its strongest note and how pure; a howl gets a notch.
    fn look(&mut self) {
        let n = self.frame.len();
        let energy: f32 = self.frame.iter().map(|v| v * v).sum();
        let level = 10.0 * (energy / n as f32 + 1e-12).log10();
        let (hz, purity) = self.strongest(energy);
        self.seen.push((level, hz, purity));
        if self.seen.len() > HELD_LOOKS {
            self.seen.remove(0);
        }
        // still growing after a notch: turn it down; calm for a second: back up
        if !self.notches.is_empty() && self.since_notch < (self.rate * 1.0) as usize {
            self.after.push(level);
            if self.after.len() >= 20 && self.after[self.after.len() - 1] - self.after[self.after.len() - 20] > 6.0 {
                self.ducking = true;
            }
        }
        if self.ducking {
            let k = self.seen.len();
            if k >= 2 && self.seen[k - 1].0 <= self.seen[k - 2].0 + 0.5 {
                self.calm += n / 2;
            } else {
                self.calm = 0;
            }
            if self.calm > 2 * self.rate as usize {
                self.ducking = false;
                self.calm = 0;
            }
        }
        if level < -60.0 || self.seen.len() < 4 {
            return;
        }
        let last = &self.seen[self.seen.len() - 4..];
        let steps: Vec<f32> = last.windows(2).map(|w| w[1].0 - w[0].0).collect();
        // growing at a steady pace (a swell slows as it grows: a howl doesn't)
        let steady = steps.iter().all(|d| *d >= GROWS_DB) && steps[2] >= 0.85 * steps[0];
        let one_note = last.iter().all(|f| f.2 >= PURE && (f.1 / last[3].1 - 1.0).abs() < 0.004);
        // or a slow howl: one loud, very pure note, held dead still for half a second (a voice wavers more)
        let held = self.seen.len() >= HELD_LOOKS
            && self.seen.iter().all(|f| f.2 >= 0.8 && f.0 > -30.0 && (f.1 / hz - 1.0).abs() < 0.002)
            && level >= self.seen[0].0 - 1.0;
        if ((steady && one_note) || held) && !self.notches.iter().any(|(f, _)| (f / hz - 1.0).abs() < 0.03) {
            if self.notches.len() == MOST_NOTCHES {
                self.notches.remove(0);
            }
            self.notches.push((hz, Biquad::notch(hz as f64, NOTCH_Q, self.rate as f64)));
            self.since_notch = 0;
            self.after.clear();
        }
    }

    /// The frame's strongest note (Hz, refined) and how much of the sound it is (1: a pure tone).
    fn strongest(&self, energy: f32) -> (f32, f32) {
        if energy <= 0.0 {
            return (0.0, 0.0);
        }
        // the frame, windowed once (Hann, made in new())
        let shaped: Vec<f32> = self.frame.iter().zip(&self.window).map(|(x, h)| x * h).collect();
        let rate = self.rate;
        let coarse = self.bins.iter().copied().zip(powers(&shaped, &self.bins, rate)).fold((0.0, 0.0), |a, b| if b.1 > a.1 { b } else { a });
        // finer, a 1/48 octave apart around it, then between the three best
        let near: Vec<f32> = (-4..=4).map(|k| coarse.0 * 2f32.powf(k as f32 / 48.0)).collect();
        let fine: Vec<(f32, f32)> = near.iter().copied().zip(powers(&shaped, &near, rate)).collect();
        let best = (0..fine.len()).max_by(|a, b| fine[*a].1.total_cmp(&fine[*b].1)).unwrap_or(4);
        let hz = if best > 0 && best + 1 < fine.len() {
            let (a, b, c) = (fine[best - 1].1.sqrt(), fine[best].1.sqrt(), fine[best + 1].1.sqrt());
            let den = a - 2.0 * b + c;
            let shift = if den.abs() > 1e-12 { (0.5 * (a - c) / den).clamp(-0.5, 0.5) } else { 0.0 };
            fine[best].0 * 2f32.powf(shift / 48.0)
        } else {
            fine[best].0
        };
        let n = self.frame.len() as f32;
        let purity = (8.0 * fine[best].1 / (n * energy)).min(1.0);
        (hz, purity)
    }
}

/// Goertzel's power at each of `freqs` in `x`, eight at a time (one pass over `x` for eight notes, which the
/// compiler runs side by side).
fn powers(x: &[f32], freqs: &[f32], rate: f32) -> Vec<f32> {
    let mut out = Vec::with_capacity(freqs.len());
    for group in freqs.chunks(8) {
        let mut coeff = [0f32; 8];
        for (c, f) in coeff.iter_mut().zip(group) {
            *c = 2.0 * (std::f32::consts::TAU * f / rate).cos();
        }
        let (mut s1, mut s2) = ([0f32; 8], [0f32; 8]);
        for v in x {
            for k in 0..8 {
                let s = v + coeff[k] * s1[k] - s2[k];
                s2[k] = s1[k];
                s1[k] = s;
            }
        }
        for k in 0..group.len() {
            out.push((s1[k] * s1[k] + s2[k] * s2[k] - coeff[k] * s1[k] * s2[k]).max(0.0));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    const RATE: u32 = 48_000;

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    fn db(a: f32, b: f32) -> f32 {
        20.0 * (a / b).log10()
    }

    /// A speaker in a room feeding the mic: the voice's output comes back 10 ms later at 1.2× at 1 kHz (where the
    /// room rings), less around it. A short burst starts it. Returns what the guard let out, and its states.
    fn room_loop(guard: Option<&mut HowlGuard>) -> (Vec<f32>, Vec<(usize, HowlState)>) {
        let n = RATE as usize;
        let delay = (RATE / 100) as usize;
        let mut room = Biquad::band_pass(1000.0, 8.0, RATE as f64); // where the room rings
        let mut out = vec![0f32; n];
        let mut states = Vec::new();
        let mut seed = 7u32;
        let mut guard = guard;
        let block = 64;
        let mut i = 0;
        while i < n {
            let mut b = vec![0f32; block.min(n - i)];
            for (j, v) in b.iter_mut().enumerate() {
                let t = i + j;
                let burst = if t < 960 {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    ((seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 0.02
                } else {
                    0.0
                };
                let back = if t >= delay { out[t - delay] } else { 0.0 };
                let heard = room.run(back as f64) as f32 * 1.2;
                *v = burst + heard;
            }
            if let Some(g) = guard.as_deref_mut() {
                let s = g.process(&mut b);
                states.push((i, s));
            }
            out[i..i + b.len()].copy_from_slice(&b);
            i += b.len();
        }
        (out, states)
    }

    #[test]
    fn feedback_loop_is_caught() {
        let (free, _) = room_loop(None);
        let start = rms(&free[..2400]);
        assert!(db(rms(&free[RATE as usize - 4800..]), start) > 20.0, "the loop doesn't howl by itself");
        let mut g = HowlGuard::new(RATE);
        let (kept, states) = room_loop(Some(&mut g));
        let end = rms(&kept[RATE as usize - 4800..]);
        assert!(db(end, start) < 3.0, "{} dB", db(end, start));
        let caught = states.iter().find(|(_, s)| matches!(s, HowlState::Notching { .. })).map(|(i, _)| *i);
        assert!(caught.is_some_and(|i| i <= 4800), "notched at {caught:?}");
    }

    #[test]
    fn a_notch_goes_once_the_howl_is_long_over() {
        // one loud moment mustn't thin the voice for the rest of the night
        let mut g = HowlGuard::new(RATE);
        room_loop(Some(&mut g));
        assert!(!g.notches.is_empty());
        let mut quiet = vec![0f32; 480];
        for _ in 0..1_200 {
            g.process(&mut quiet); // 12 s
        }
        assert!(g.notches.is_empty(), "{} still cut", g.notches.len());
    }

    #[test]
    fn singing_is_not_notched() {
        // a phrase: three held notes with vibrato, a "ah" voice, each 600 ms
        let mut g = HowlGuard::new(RATE);
        let mut phase = 0f32;
        let mut all = HowlState::Quiet;
        for (k, midi) in [64.0f32, 67.0, 72.0].iter().enumerate() {
            let x: Vec<f32> = (0..(RATE as usize * 6 / 10))
                .map(|i| {
                    let m = midi + 0.3 * (TAU * 5.5 * i as f32 / RATE as f32).sin();
                    let f = 440.0 * 2f32.powf((m - 69.0) / 12.0);
                    phase = (phase + TAU * f / RATE as f32) % (TAU * 1000.0);
                    // it swells in over the first 150 ms, as a singer does
                    let swell = (i as f32 / (0.15 * RATE as f32)).min(1.0);
                    swell * 0.3 * (1..12).map(|h| (h as f32 * phase).sin() / (h * h) as f32 * if h == 2 || h == 3 { 2.0 } else { 1.0 }).sum::<f32>()
                })
                .collect();
            for b in x.chunks(256) {
                let mut b = b.to_vec();
                let s = g.process(&mut b);
                if s != HowlState::Quiet {
                    all = s;
                }
            }
            assert_eq!(all, HowlState::Quiet, "note {k}");
        }
    }
}

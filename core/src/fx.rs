//! The Mixer's effects (low cut, high cut, reverb) on interleaved samples: what the Linux and
//! Windows apps run on their players (engine/src/fx.rs) and the public web version in the browser.
//! Moved here unchanged from engine's effects.rs and fx.rs (card #1816).
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use crate::dsp::{Cut, Room};

/// Each effect's range in Hz (its "off" end first for the low cut, last for the high cut).
pub const LOW_CUT: (f64, f64) = (20.0, 500.0);
pub const HIGH_CUT: (f64, f64) = (1500.0, 20000.0);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sound {
    pub low_cut: f64,
    pub high_cut: f64,
    /// 0-100 %.
    pub reverb: f64,
}

impl Sound {
    pub const OFF: Sound = Sound { low_cut: LOW_CUT.0, high_cut: HIGH_CUT.1, reverb: 0.0 };

    /// All three at their "off" end: the sound passes untouched.
    pub fn is_off(&self) -> bool {
        self.low_cut <= LOW_CUT.0 + 0.5 && self.high_cut >= HIGH_CUT.1 - 0.5 && self.reverb < 0.5
    }

    /// From settings.json's "effects" (missing: all off).
    pub fn from_json(v: &serde_json::Value) -> Sound {
        let get = |k: &str, d: f64| v[k].as_f64().unwrap_or(d);
        Sound {
            low_cut: get("low_cut", LOW_CUT.0).clamp(LOW_CUT.0, LOW_CUT.1),
            high_cut: get("high_cut", HIGH_CUT.1).clamp(HIGH_CUT.0, HIGH_CUT.1),
            reverb: get("reverb", 0.0).clamp(0.0, 100.0),
        }
    }
}

/// One player's effects: its filters' and room's state, made for its rate
/// and channels, set again whenever the Mixer moves.
pub struct Fx {
    rate: u32,
    channels: usize,
    set: Sound,
    low: Option<Vec<Cut>>,
    high: Option<Vec<Cut>>,
    room: Option<Room>,
}

impl Fx {
    pub fn new(rate: u32, channels: usize) -> Fx {
        Fx { rate, channels, set: Sound::OFF, low: None, high: None, room: None }
    }

    pub fn fits(&self, rate: u32, channels: usize) -> bool {
        self.rate == rate && self.channels == channels
    }

    /// The effects last set are all off.
    pub fn is_off(&self) -> bool {
        self.set.is_off()
    }

    /// Interleaved f32 samples, in place, as `now` says.
    pub fn process(&mut self, samples: &mut [f32], now: Sound) {
        if now != self.set {
            self.retune(now);
        }
        if now.is_off() || self.channels == 0 {
            return; // untouched
        }
        let ch = self.channels;
        let wet = (now.reverb / 100.0).clamp(0.0, 1.0) as f32;
        // the room around the music: the dry sound eases down a little as it grows
        let dry = 1.0 - 0.4 * wet;
        // a room "one control": wet up to Freeverb's own full (scale 3)
        let wet_gain = 3.0 * wet / 2.0;
        for frame in samples.chunks_exact_mut(ch) {
            for (c, s) in frame.iter_mut().enumerate() {
                let mut v = *s as f64;
                if let Some(low) = self.low.as_mut() {
                    v = low[c].run(v);
                }
                if let Some(high) = self.high.as_mut() {
                    v = high[c].run(v);
                }
                *s = v as f32;
            }
            if let Some(room) = self.room.as_mut() {
                let mono = frame.iter().sum::<f32>() / ch as f32;
                let [l, r] = room.run(mono);
                if ch == 1 {
                    frame[0] = frame[0] * dry + (l + r) * 0.5 * wet_gain;
                } else {
                    frame[0] = frame[0] * dry + l * wet_gain;
                    frame[1] = frame[1] * dry + r * wet_gain;
                    for extra in frame.iter_mut().skip(2) {
                        *extra *= dry;
                    }
                }
            }
        }
    }

    /// Filters and room as `now` says (a filter switched on starts from rest;
    /// one only moved keeps its state, so a slider glides without clicks).
    fn retune(&mut self, now: Sound) {
        let rate = self.rate as f64;
        let ch = self.channels;
        let low_on = now.low_cut > LOW_CUT.0 + 0.5;
        let high_on = now.high_cut < HIGH_CUT.1 - 0.5;
        let fresh = |hp: bool, f: f64| vec![Cut::new(hp, f, rate); ch];
        let moved = |old: &mut Vec<Cut>, hp: bool, f: f64| {
            for cut in old.iter_mut() {
                let new = Cut::new(hp, f, rate);
                for (b, n) in cut.0.iter_mut().zip(new.0) {
                    (b.b0, b.b1, b.b2, b.a1, b.a2) = (n.b0, n.b1, n.b2, n.a1, n.a2);
                }
            }
        };
        match (&mut self.low, low_on) {
            (Some(old), true) => moved(old, true, now.low_cut),
            (None, true) => self.low = Some(fresh(true, now.low_cut)),
            (_, false) => self.low = None,
        }
        match (&mut self.high, high_on) {
            (Some(old), true) => moved(old, false, now.high_cut),
            (None, true) => self.high = Some(fresh(false, now.high_cut)),
            (_, false) => self.high = None,
        }
        if now.reverb >= 0.5 {
            if self.room.is_none() {
                self.room = Some(Room::new(rate));
            }
        } else {
            self.room = None;
        }
        self.set = now;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(freq: f64, rate: f64, n: usize) -> Vec<f32> {
        (0..n).flat_map(|i| {
            let v = (2.0 * std::f64::consts::PI * freq * i as f64 / rate).sin() as f32 * 0.5;
            [v, v]
        }).collect()
    }

    fn rms(x: &[f32]) -> f64 {
        (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
    }

    #[test]
    fn off_leaves_the_sound_untouched() {
        let mut fx = Fx::new(48_000, 2);
        let mut x = tone(440.0, 48_000.0, 4800);
        let was = x.clone();
        fx.process(&mut x, Sound::OFF);
        assert_eq!(x, was);
    }

    #[test]
    fn low_cut_takes_out_the_bass_and_keeps_the_rest() {
        let s = Sound { low_cut: 400.0, ..Sound::OFF };
        let (mut bass, mut voice) = (tone(60.0, 48_000.0, 48_000), tone(3000.0, 48_000.0, 48_000));
        let (b0, v0) = (rms(&bass), rms(&voice));
        Fx::new(48_000, 2).process(&mut bass, s);
        Fx::new(48_000, 2).process(&mut voice, s);
        let tail = |x: &[f32]| rms(&x[x.len() / 2..]);
        assert!(20.0 * (tail(&bass) / b0).log10() < -60.0, "60 Hz down by 24 dB/octave over 2.7 octaves");
        assert!(20.0 * (tail(&voice) / v0).log10() > -0.5, "3 kHz kept");
    }

    #[test]
    fn high_cut_takes_out_the_top() {
        let s = Sound { high_cut: 1500.0, ..Sound::OFF };
        let mut hiss = tone(12_000.0, 48_000.0, 48_000);
        let h0 = rms(&hiss);
        Fx::new(48_000, 2).process(&mut hiss, s);
        assert!(20.0 * (rms(&hiss[hiss.len() / 2..]) / h0).log10() < -60.0);
    }

    #[test]
    fn reverb_rings_on_after_the_sound_stops() {
        let s = Sound { reverb: 50.0, ..Sound::OFF };
        let mut x = tone(500.0, 48_000.0, 4800);
        x.extend(vec![0.0; 2 * 24_000]); // half a second of silence after
        Fx::new(48_000, 2).process(&mut x, s);
        let after = &x[2 * 4800 + 2 * 2400..2 * 4800 + 2 * 12_000];
        assert!(rms(after) > 1e-3, "a tail in the silence");
        assert!(x.iter().all(|v| v.is_finite() && v.abs() < 2.0));
    }
}

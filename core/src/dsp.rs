//! Small sound filters shared by the Mixer's effects (engine/src/fx.rs) and karaoke's voice (karaoke/voice.rs):
//! a biquad, a 24 dB/octave cut and Freeverb's room. Moved here unchanged from fx.rs (#1758).
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

/// A biquad (RBJ's cookbook), in transposed direct form II, state in f64.
#[derive(Clone, Copy, Default)]
pub struct Biquad {
    pub b0: f64,
    pub b1: f64,
    pub b2: f64,
    pub a1: f64,
    pub a2: f64,
    z1: f64,
    z2: f64,
}

impl Biquad {
    pub fn new(high_pass: bool, freq: f64, q: f64, rate: f64) -> Biquad {
        let w = 2.0 * std::f64::consts::PI * (freq / rate).min(0.49);
        let (cos, alpha) = (w.cos(), w.sin() / (2.0 * q));
        let a0 = 1.0 + alpha;
        let (b0, b1) = if high_pass { ((1.0 + cos) / 2.0, -(1.0 + cos)) } else { ((1.0 - cos) / 2.0, 1.0 - cos) };
        Biquad { b0: b0 / a0, b1: b1 / a0, b2: b0 / a0, a1: -2.0 * cos / a0, a2: (1.0 - alpha) / a0, z1: 0.0, z2: 0.0 }
    }

    /// A notch at `freq` (RBJ): takes out a narrow band, `q` its narrowness.
    pub fn notch(freq: f64, q: f64, rate: f64) -> Biquad {
        let w = 2.0 * std::f64::consts::PI * (freq / rate).min(0.49);
        let (cos, alpha) = (w.cos(), w.sin() / (2.0 * q));
        let a0 = 1.0 + alpha;
        Biquad { b0: 1.0 / a0, b1: -2.0 * cos / a0, b2: 1.0 / a0, a1: -2.0 * cos / a0, a2: (1.0 - alpha) / a0, z1: 0.0, z2: 0.0 }
    }

    /// A band pass at `freq` (RBJ, 0 dB at its peak).
    pub fn band_pass(freq: f64, q: f64, rate: f64) -> Biquad {
        let w = 2.0 * std::f64::consts::PI * (freq / rate).min(0.49);
        let (cos, alpha) = (w.cos(), w.sin() / (2.0 * q));
        let a0 = 1.0 + alpha;
        Biquad { b0: alpha / a0, b1: 0.0, b2: -alpha / a0, a1: -2.0 * cos / a0, a2: (1.0 - alpha) / a0, z1: 0.0, z2: 0.0 }
    }

    #[inline]
    pub fn run(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

/// A 4th-order Butterworth cut: two biquads (Q 0.541, 1.307), 24 dB an octave.
#[derive(Clone, Copy)]
pub struct Cut(pub [Biquad; 2]);

impl Cut {
    pub fn new(high_pass: bool, freq: f64, rate: f64) -> Cut {
        Cut([Biquad::new(high_pass, freq, 0.541_196_1, rate), Biquad::new(high_pass, freq, 1.306_563, rate)])
    }

    #[inline]
    pub fn run(&mut self, x: f64) -> f64 {
        let y = self.0[0].run(x);
        self.0[1].run(y)
    }
}

/// A delay line with feedback, low-passed (Freeverb's comb).
struct Comb {
    buf: Vec<f32>,
    at: usize,
    store: f32,
}

impl Comb {
    #[inline]
    fn run(&mut self, x: f32, feedback: f32, damp: f32) -> f32 {
        let out = self.buf[self.at];
        self.store = out * (1.0 - damp) + self.store * damp;
        if self.store.abs() < 1e-20 {
            self.store = 0.0;
        }
        self.buf[self.at] = x + self.store * feedback;
        self.at = (self.at + 1) % self.buf.len();
        out
    }
}

/// Freeverb's allpass.
struct Allpass {
    buf: Vec<f32>,
    at: usize,
}

impl Allpass {
    #[inline]
    fn run(&mut self, x: f32) -> f32 {
        let held = self.buf[self.at];
        let out = held - x;
        let mut keep = x + held * 0.5;
        if keep.abs() < 1e-20 {
            keep = 0.0;
        }
        self.buf[self.at] = keep;
        self.at = (self.at + 1) % self.buf.len();
        out
    }
}

/// Jezar's Freeverb (public domain): eight combs and four allpasses a side,
/// the right side's lines a little longer (stereo spread). A room, one size.
pub struct Room {
    combs: [Vec<Comb>; 2],
    allpasses: [Vec<Allpass>; 2],
}

const COMBS: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
const ALLPASSES: [usize; 4] = [556, 441, 341, 225];
const SPREAD: usize = 23;
/// Freeverb's room size 0.75 and damping 0.5, in its own terms.
const FEEDBACK: f32 = 0.75 * 0.28 + 0.7;
const DAMP: f32 = 0.5 * 0.4;
const INPUT_GAIN: f32 = 0.015;

impl Room {
    pub fn new(rate: f64) -> Room {
        let len = |n: usize| ((n as f64 * rate / 44_100.0).round() as usize).max(1);
        let side = |extra: usize| -> (Vec<Comb>, Vec<Allpass>) {
            (
                COMBS.iter().map(|&n| Comb { buf: vec![0.0; len(n + extra)], at: 0, store: 0.0 }).collect(),
                ALLPASSES.iter().map(|&n| Allpass { buf: vec![0.0; len(n + extra)], at: 0 }).collect(),
            )
        };
        let (cl, al) = side(0);
        let (cr, ar) = side(SPREAD);
        Room { combs: [cl, cr], allpasses: [al, ar] }
    }

    /// The room's sound for this frame's input (both sides hear the mono mix).
    #[inline]
    pub fn run(&mut self, mono: f32) -> [f32; 2] {
        let x = mono * INPUT_GAIN;
        let mut out = [0.0f32; 2];
        for side in 0..2 {
            let mut s: f32 = self.combs[side].iter_mut().map(|c| c.run(x, FEEDBACK, DAMP)).sum();
            for a in self.allpasses[side].iter_mut() {
                s = a.run(s);
            }
            out[side] = s;
        }
        out
    }
}


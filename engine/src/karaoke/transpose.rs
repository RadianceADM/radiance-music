//! Transpose in Sing: the song moved up or down by whole semitones (−6…+6), its length and tempo kept.

use std::f32::consts::TAU;
use std::sync::atomic::{AtomicI8, Ordering};
use std::sync::Arc;

use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};

/// The FFT's size and how many times its frames overlap: 4096 at 44.1/48 kHz, a hop of 1024.
const N: usize = 4096;
const OVERLAP: usize = 4;
const HOP: usize = N / OVERLAP;

/// The semitones Sing has the song moved by now (0: as it is).
static SEMIS: AtomicI8 = AtomicI8::new(0);

/// Moves the song up or down by `semis` (−6…+6); 0 leaves it as it is.
pub fn set_transpose(semis: i8) {
    SEMIS.store(semis.clamp(-6, 6), Ordering::Relaxed);
}

pub fn transpose() -> i8 {
    SEMIS.load(Ordering::Relaxed)
}

/// One channel's pitch shifter, streaming: as many samples out as in, `N - HOP` samples late (70 ms at
/// 44.1 kHz). A phase vocoder: each frame's partials are found by their phase's advance, moved to their new
/// frequency, and the frames are made again at the same hop (Bernsee's frequency-domain method).
pub struct Shifter {
    rate: f32,
    forward: Arc<dyn RealToComplex<f32>>,
    inverse: Arc<dyn ComplexToReal<f32>>,
    window: Vec<f32>,
    inp: Vec<f32>,
    out: Vec<f32>,
    acc: Vec<f32>,
    at: usize,
    last_phase: Vec<f32>,
    sum_phase: Vec<f32>,
    /// The semitones it's shifting by (state is reset when they change).
    semis: i8,
}

impl Shifter {
    pub fn new(rate: u32) -> Self {
        let mut planner = RealFftPlanner::<f32>::new();
        let window = (0..N).map(|i| 0.5 - 0.5 * (TAU * i as f32 / N as f32).cos()).collect();
        Shifter {
            rate: rate as f32,
            forward: planner.plan_fft_forward(N),
            inverse: planner.plan_fft_inverse(N),
            window,
            inp: vec![0.0; N],
            out: vec![0.0; N],
            acc: vec![0.0; 2 * N],
            at: N - HOP,
            last_phase: vec![0.0; N / 2 + 1],
            sum_phase: vec![0.0; N / 2 + 1],
            semis: 0,
        }
    }

    /// Starts afresh (a seek: the song before it isn't heard again).
    pub fn reset(&mut self) {
        let semis = self.semis;
        *self = Shifter { semis, ..Shifter::new(self.rate as u32) };
    }

    /// `x` moved by `semis`, in place. 0: untouched.
    pub fn process(&mut self, x: &mut [f32], semis: i8) {
        if semis != self.semis {
            self.semis = semis;
            self.reset();
        }
        if semis == 0 {
            return;
        }
        let ratio = 2f32.powf(semis as f32 / 12.0);
        let latency = N - HOP;
        for v in x.iter_mut() {
            self.inp[self.at] = *v;
            *v = self.out[self.at - latency];
            self.at += 1;
            if self.at >= N {
                self.at = latency;
                self.frame(ratio);
            }
        }
    }

    fn frame(&mut self, ratio: f32) {
        let half = N / 2;
        let per_bin = self.rate / N as f32;
        let expected = TAU * HOP as f32 / N as f32;
        let mut frame: Vec<f32> = self.inp.iter().zip(&self.window).map(|(x, w)| x * w).collect();
        let mut spec = self.forward.make_output_vec();
        let _ = self.forward.process(&mut frame, &mut spec);
        // analysis: each bin's magnitude and true frequency
        let mut mag = vec![0f32; half + 1];
        let mut freq = vec![0f32; half + 1];
        for k in 0..=half {
            let (m, ph) = (spec[k].norm(), spec[k].arg());
            let mut d = ph - self.last_phase[k];
            self.last_phase[k] = ph;
            d -= k as f32 * expected;
            d -= TAU * (d / TAU).round();
            mag[k] = m;
            freq[k] = (k as f32 + d * OVERLAP as f32 / TAU) * per_bin;
        }
        // moved to their new places
        let mut syn_mag = vec![0f32; half + 1];
        let mut syn_freq = vec![0f32; half + 1];
        for k in 0..=half {
            let i = (k as f32 * ratio).round() as usize;
            if i <= half {
                syn_mag[i] += mag[k];
                syn_freq[i] = freq[k] * ratio;
            }
        }
        // synthesis
        for k in 0..=half {
            let d = (syn_freq[k] / per_bin - k as f32) * TAU / OVERLAP as f32 + k as f32 * expected;
            self.sum_phase[k] = (self.sum_phase[k] + d) % (TAU * 1024.0);
            spec[k] = Complex32::from_polar(syn_mag[k], self.sum_phase[k]);
        }
        spec[0].im = 0.0;
        spec[half].im = 0.0;
        let mut back = self.inverse.make_output_vec();
        let _ = self.inverse.process(&mut spec, &mut back);
        // Hann twice at a quarter overlap adds up to 1.5; the inverse FFT is N times over
        let scale = 1.0 / (N as f32 * 1.5);
        for k in 0..N {
            self.acc[k] += back[k] * self.window[k] * scale;
        }
        self.out[..HOP].copy_from_slice(&self.acc[..HOP]);
        self.acc.copy_within(HOP.., 0);
        let len = self.acc.len();
        self.acc[len - HOP..].fill(0.0);
        self.inp.copy_within(HOP.., 0);
    }
}

/// The song's transposer in a parts pipeline: on an interleaved F32 stream, a shifter per channel; a seek
/// starts it afresh.
pub fn listen(element: &gst::Element) {
    use gst::prelude::*;
    use std::sync::Mutex;
    let Some(pad) = element.static_pad("src") else { return };
    let state: Mutex<Vec<Shifter>> = Mutex::new(Vec::new());
    pad.add_probe(gst::PadProbeType::BUFFER | gst::PadProbeType::EVENT_FLUSH, move |pad, info| {
        let semis = transpose();
        let mut shifters = state.lock().unwrap();
        if let Some(gst::PadProbeData::Event(e)) = info.data.as_ref() {
            if e.type_() == gst::EventType::FlushStop {
                shifters.iter_mut().for_each(Shifter::reset);
            }
            return gst::PadProbeReturn::Ok;
        }
        if semis == 0 && shifters.iter().all(|s| s.semis == 0) {
            return gst::PadProbeReturn::Ok; // nothing to do, not even a copy
        }
        let Some(caps) = pad.current_caps() else { return gst::PadProbeReturn::Ok };
        let Some(st) = caps.structure(0) else { return gst::PadProbeReturn::Ok };
        if st.get::<&str>("format").ok() != Some("F32LE") {
            return gst::PadProbeReturn::Ok;
        }
        let (Ok(rate), Ok(ch)) = (st.get::<i32>("rate"), st.get::<i32>("channels")) else { return gst::PadProbeReturn::Ok };
        let ch = ch.max(1) as usize;
        if shifters.len() != ch || shifters.first().is_some_and(|s| s.rate as i32 != rate) {
            *shifters = (0..ch).map(|_| Shifter::new(rate.max(1) as u32)).collect();
        }
        let Some(gst::PadProbeData::Buffer(buffer)) = info.data.as_mut() else { return gst::PadProbeReturn::Ok };
        let buffer = buffer.make_mut();
        let Ok(mut map) = buffer.map_writable() else { return gst::PadProbeReturn::Ok };
        let bytes = map.as_mut_slice();
        let frames = bytes.len() / (4 * ch);
        for (c, s) in shifters.iter_mut().enumerate() {
            let mut x: Vec<f32> = (0..frames).map(|i| { let o = 4 * (i * ch + c); f32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]]) }).collect();
            s.process(&mut x, semis);
            for (i, v) in x.into_iter().enumerate() {
                let o = 4 * (i * ch + c);
                bytes[o..o + 4].copy_from_slice(&v.to_le_bytes());
            }
        }
        gst::PadProbeReturn::Ok
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 44_100;

    fn tone(hz: f32, n: usize) -> Vec<f32> {
        (0..n).map(|i| 0.4 * (std::f32::consts::TAU * hz * i as f32 / RATE as f32).sin()).collect()
    }

    /// The tone's frequency, from its zero crossings (rising) over the middle of `x`.
    fn frequency(x: &[f32]) -> f32 {
        let x = &x[x.len() / 4..x.len() * 3 / 4];
        let ups: Vec<f32> = x.windows(2).enumerate().filter(|(_, w)| w[0] < 0.0 && w[1] >= 0.0).map(|(i, w)| i as f32 + w[0] / (w[0] - w[1])).collect();
        (ups.len() - 1) as f32 * RATE as f32 / (ups[ups.len() - 1] - ups[0])
    }

    fn run(x: &[f32], semis: i8) -> Vec<f32> {
        let mut s = Shifter::new(RATE);
        let mut out = Vec::new();
        for b in x.chunks(1024) {
            let mut b = b.to_vec();
            s.process(&mut b, semis);
            out.extend(b);
        }
        out
    }

    #[test]
    fn transpose_keeps_length() {
        let x = tone(440.0, 3 * RATE as usize);
        let y = run(&x, 3);
        assert_eq!(y.len(), x.len());
        // and it's the song all along, not quiet (past the shifter's own delay)
        let tail = &y[RATE as usize..];
        let rms = (tail.iter().map(|v| v * v).sum::<f32>() / tail.len() as f32).sqrt();
        assert!(rms > 0.2, "rms {rms}");
    }

    #[test]
    fn transpose_plus_3_raises_440_to_523() {
        let y = run(&tone(440.0, 3 * RATE as usize), 3);
        let f = frequency(&y);
        let cents = 1200.0 * (f / 523.2511).log2();
        assert!(cents.abs() <= 5.0, "{f} Hz, {cents} cents");
    }

    #[test]
    fn transpose_minus_6_and_zero() {
        let y = run(&tone(440.0, 3 * RATE as usize), -6);
        let f = frequency(&y);
        assert!((1200.0 * (f / 311.127).log2()).abs() <= 5.0, "{f} Hz");
        let x = tone(440.0, RATE as usize);
        assert_eq!(run(&x, 0), x, "0 leaves the song untouched");
    }

    #[test]
    #[cfg_attr(debug_assertions, ignore = "timed in a release build")]
    fn processing_cost() {
        // 1 s of stereo: two channels' shifters under 40 ms (4 % of a core)
        let x = tone(440.0, RATE as usize);
        let start = std::time::Instant::now();
        for _ in 0..2 {
            run(&x, 3);
        }
        let took = start.elapsed();
        assert!(took.as_millis() < 40, "1 s of stereo took {took:?}");
    }
}

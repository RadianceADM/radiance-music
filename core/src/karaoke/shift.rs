//! A pitch shifter for a live voice, with little delay: one read head running at the shifted speed through a short
//! delay line, jumping back or ahead by exactly one pitch period (with a 1.5 ms crossfade) when it drifts out of
//! its range. A voice is periodic, so the jump lands on the same point of the next or the last cycle and isn't
//! heard; unshifted (ratio 1), the voice passes through untouched.

/// The shortest delay kept (and the crossfade's length): 1.5 ms at 48 kHz.
const FADE_MS: f32 = 1.5;
/// The longest period followed: 80 Hz.
const LOWEST_HZ: f32 = 80.0;

pub struct Shifter {
    rate: f32,
    buf: Vec<f32>,
    /// Samples written so far (the next one's place).
    written: i64,
    /// Where the head reads (samples, fractional), and the head being faded out after a jump.
    read: f64,
    old: Option<f64>,
    fade_left: usize,
    fade: usize,
    least: f64,
}

/// The delay line: 2^12 samples (85 ms at 48 kHz), far more than the longest delay held.
const LEN: usize = 4096;

impl Shifter {
    pub fn new(rate: u32) -> Self {
        let rate = rate as f32;
        let fade = (rate * FADE_MS / 1000.0).ceil() as usize;
        let least = fade as f64 + 1.0;
        // it starts a little over its least delay (3 ms more): unshifted, it stays there
        let start = least + (rate as f64 * 0.003);
        Shifter { rate, buf: vec![0.0; LEN], written: 0, read: -start, old: None, fade_left: 0, fade, least }
    }

    /// The delay on average, at the longest period (samples).
    pub fn latency_samples(&self) -> usize {
        self.fade + 1 + (self.rate / LOWEST_HZ / 2.0).ceil() as usize
    }

    #[inline]
    fn at(&self, pos: f64) -> f32 {
        let i = pos.floor();
        let f = (pos - i) as f32;
        let i = i as i64;
        let a = self.buf[(i.rem_euclid(LEN as i64)) as usize];
        let b = self.buf[((i + 1).rem_euclid(LEN as i64)) as usize];
        a + (b - a) * f
    }

    /// Shifts `mono` in place by `ratio` (2 = an octave up), the voice's period being `period` samples.
    pub fn process(&mut self, mono: &mut [f32], ratio: f32, period: f32) {
        let longest = (self.rate / LOWEST_HZ) as f64;
        let period = (period as f64).clamp(self.fade as f64 * 2.0, longest);
        let ratio = ratio.clamp(0.5, 2.0) as f64;
        for x in mono.iter_mut() {
            self.buf[(self.written.rem_euclid(LEN as i64)) as usize] = *x;
            self.written += 1;
            let now = self.written as f64 - 1.0;
            let delay = now - self.read;
            // out of range: a period back (or ahead), crossfaded from where it was
            if self.old.is_none() {
                if delay < self.least {
                    self.old = Some(self.read);
                    self.read -= period;
                    self.fade_left = self.fade;
                } else if delay > self.least + period {
                    self.old = Some(self.read);
                    self.read += period;
                    self.fade_left = self.fade;
                }
            }
            let mut y = self.at(self.read);
            if let Some(o) = self.old {
                // the old head fades out as the new one comes in (eased)
                let p = 1.0 - self.fade_left as f32 / self.fade as f32;
                let w = 0.5 - 0.5 * (std::f32::consts::PI * p).cos();
                y = self.at(o.min(now)) * (1.0 - w) + y * w;
                self.old = Some(o + ratio);
                self.fade_left -= 1;
                if self.fade_left == 0 {
                    self.old = None;
                }
            }
            *x = y;
            self.read += ratio;
        }
    }
}

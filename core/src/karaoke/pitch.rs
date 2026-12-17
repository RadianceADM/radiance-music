//! Live pitch tracking: the singer's note, from the mic's samples as they come.

/// A pitch estimate: its frequency and how sure (0..1: how periodic the window was).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pitch {
    pub hz: f32,
    pub clarity: f32,
}

pub fn hz_to_midi(hz: f32) -> f32 {
    69.0 + 12.0 * (hz / 440.0).log2()
}

pub fn midi_to_hz(m: f32) -> f32 {
    440.0 * 2f32.powf((m - 69.0) / 12.0)
}

/// Follows the pitch of a stream of mono samples (YIN, on a copy brought down to about 16 kHz: a voice's note is
/// under 1 kHz, and the smaller copy keeps the work small). The estimate looks at the last ~32 ms; nothing here
/// holds the audio back.
pub struct PitchTracker {
    /// How many input samples make one of the copy's (48 kHz: 3).
    step: usize,
    rate: f32,
    /// The copy: its newest `need` samples.
    buf: Vec<f32>,
    /// Input samples gathered for the copy's next one.
    acc: f32,
    acc_n: usize,
    /// The window compared against itself, and the longest period looked for (70 Hz).
    window: usize,
    tau_max: usize,
    tau_min: usize,
    diff: Vec<f32>,
    /// The previous estimate (it holds a moment through a brief unclear frame).
    last: Option<Pitch>,
}

/// Quieter than this (RMS) is silence.
const GATE: f32 = 2e-3;
/// YIN's threshold: a dip this low is the period.
const THRESHOLD: f32 = 0.15;

impl PitchTracker {
    pub fn new(rate: u32) -> Self {
        let step = ((rate as f32 / 16_000.0).round() as usize).max(1);
        let r = rate as f32 / step as f32;
        let tau_max = (r / 70.0).ceil() as usize;
        let window = (r * 0.024).ceil() as usize;
        PitchTracker {
            step,
            rate: r,
            buf: Vec::with_capacity(window + tau_max + 1),
            acc: 0.0,
            acc_n: 0,
            window,
            tau_max,
            tau_min: (r / 1100.0).floor().max(2.0) as usize,
            diff: vec![0.0; tau_max + 2],
            last: None,
        }
    }

    /// Takes the next block; the latest estimate after it (None: silence, or no clear note).
    pub fn push(&mut self, mono: &[f32]) -> Option<Pitch> {
        let need = self.window + self.tau_max + 1;
        for &x in mono {
            self.acc += x;
            self.acc_n += 1;
            if self.acc_n == self.step {
                self.buf.push(self.acc / self.step as f32);
                self.acc = 0.0;
                self.acc_n = 0;
            }
        }
        if self.buf.len() > need {
            let extra = self.buf.len() - need;
            self.buf.drain(..extra);
        }
        if self.buf.len() < need {
            return None;
        }
        self.last = self.estimate();
        self.last
    }

    fn estimate(&mut self) -> Option<Pitch> {
        let w = self.window;
        let x = &self.buf[self.buf.len() - (w + self.tau_max + 1)..];
        let n = x.len();
        // the newest `w` samples, compared with themselves `tau` earlier
        let energy: f32 = x[n - w..].iter().map(|v| v * v).sum::<f32>() / w as f32;
        if energy.sqrt() < GATE {
            return None;
        }
        // the difference function and its cumulative-mean normalisation
        let d = &mut self.diff;
        d[0] = 1.0;
        let mut running = 0.0;
        for tau in 1..=self.tau_max {
            let mut s = 0.0;
            for j in n - w..n {
                let v = x[j] - x[j - tau];
                s += v * v;
            }
            running += s;
            d[tau] = if running > 0.0 { s * tau as f32 / running } else { 1.0 };
        }
        // the first dip under the threshold, then down to its bottom
        let mut tau = self.tau_min;
        let mut found = None;
        while tau < self.tau_max {
            if d[tau] < THRESHOLD {
                while tau + 1 < self.tau_max && d[tau + 1] < d[tau] {
                    tau += 1;
                }
                found = Some(tau);
                break;
            }
            tau += 1;
        }
        let tau = found?;
        // between samples: a parabola through the bottom and its neighbours
        let (a, b, c) = (d[tau - 1], d[tau], d[tau + 1]);
        let den = a - 2.0 * b + c;
        let shift = if den.abs() > 1e-9 { (0.5 * (a - c) / den).clamp(-0.5, 0.5) } else { 0.0 };
        let period = tau as f32 + shift;
        Some(Pitch { hz: self.rate / period, clarity: (1.0 - b).clamp(0.0, 1.0) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    const RATE: u32 = 48_000;

    fn cents(got: f32, want: f32) -> f32 {
        1200.0 * (got / want).log2()
    }

    /// A voice-like tone: a glottal pulse train (harmonics falling 12 dB an octave) shaped by two formants
    /// (an "ah": 700 Hz and 1 200 Hz), the way a sung vowel's spectrum looks.
    fn voice(f0: impl Fn(usize) -> f32, n: usize) -> Vec<f32> {
        let formant = |f: f32, c: f32, bw: f32| 1.0 / (1.0 + ((f - c) / bw).powi(2));
        let mut phase = 0f32;
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let f = f0(i);
            phase = (phase + TAU * f / RATE as f32) % (TAU * 1000.0);
            let mut s = 0.0;
            let mut k = 1;
            while (k as f32) * f < 5000.0 {
                let fk = k as f32 * f;
                let amp = (1.0 / (k * k) as f32) * (0.3 + formant(fk, 700.0, 130.0) + 0.7 * formant(fk, 1200.0, 150.0));
                s += amp * (k as f32 * phase).sin();
                k += 1;
            }
            out.push(0.3 * s);
        }
        out
    }

    /// The last estimate after feeding `x` in 256-sample blocks.
    fn track(x: &[f32]) -> Option<Pitch> {
        let mut t = PitchTracker::new(RATE);
        let mut last = None;
        for block in x.chunks(256) {
            last = t.push(block);
        }
        last
    }

    #[test]
    fn sine_220_within_10_cents() {
        let x: Vec<f32> = (0..9600).map(|i| 0.5 * (TAU * 220.0 * i as f32 / RATE as f32).sin()).collect();
        let p = track(&x).expect("a note");
        assert!(cents(p.hz, 220.0).abs() < 10.0, "{} Hz", p.hz);
        assert!(p.clarity > 0.8);
    }

    #[test]
    fn sung_clip_within_10_cents() {
        // a phrase: five held notes across a voice's range, each 300 ms
        for want in [98.0, 146.8, 220.0, 329.6, 523.3] {
            let p = track(&voice(|_| want, 14_400)).expect("a note");
            assert!(cents(p.hz, want).abs() < 10.0, "{want} Hz read as {} Hz", p.hz);
        }
        // with vibrato (5.5 Hz, ±30 cents): within 10 cents of where the note is at that moment
        let base = 261.6f32;
        let f0 = |i: usize| base * 2f32.powf(30.0 / 1200.0 * (TAU * 5.5 * i as f32 / RATE as f32).sin());
        let x = voice(f0, 14_400);
        let p = track(&x).expect("a note");
        // the estimate compares the newest 24 ms with the same a period earlier: the note at the middle of that
        let now = f0(14_400 - 660);
        assert!(cents(p.hz, now).abs() < 10.0, "{} vs {now}", p.hz);
    }

    #[test]
    fn silence_gives_none() {
        assert_eq!(track(&vec![0.0; 9600]), None);
        // the room's hiss, far under a voice
        let mut seed = 1u32;
        let hiss: Vec<f32> = (0..9600)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 8) as f32 / (1u32 << 24) as f32 * 2e-4 - 1e-4
            })
            .collect();
        assert_eq!(track(&hiss), None);
    }

    #[test]
    fn octave_errors_under_2_percent() {
        let steps = 100;
        let mut wrong = 0;
        for i in 0..steps {
            let want = 80.0 * 10f32.powf(i as f32 / (steps - 1) as f32); // 80 … 800 Hz
            match track(&voice(|_| want, 9600)) {
                Some(p) if cents(p.hz, want).abs() < 600.0 => {}
                _ => wrong += 1,
            }
        }
        assert!(wrong * 100 < 2 * steps, "{wrong} of {steps} an octave (or more) off, or missed");
    }

    #[test]
    fn midi_round_trips() {
        assert!((hz_to_midi(440.0) - 69.0).abs() < 1e-4);
        assert!((midi_to_hz(60.0) - 261.6256).abs() < 1e-2);
    }
}

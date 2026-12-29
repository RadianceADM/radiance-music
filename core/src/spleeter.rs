//! The two-part split's signal processing (#43; moved from engine/src/spleeter.rs for the web
//! player, card #1816), shared by the desktop app and the browser. As Spleeter does it: the song's
//! spectrum (4096-sample frames, 1024 apart, a Hann window); the two models see its loudness in the
//! lower 1024 bins, 512 frames at a time, and each says how much of every bin is the voice and how
//! much the rest; the shares (squared, so they add up to 1) shape the song's own spectrum into
//! Vocals and Music, the higher bins taking each frame's average share. Vocals and Music add up to
//! the song. Block by block: a song is never held whole.
//!
//! [`Splitter`] is one step at a time (the browser's model runs are asynchronous); [`separate`]
//! drives it for a caller whose models answer at once.

use std::sync::Arc;

use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};

/// A frame's length and the step between frames (samples).
pub const N: usize = 4096;
pub const H: usize = 1024;
/// The bins the models see, and the frames they see at once.
pub const F: usize = 1024;
pub const T: usize = 512;
const BINS: usize = N / 2 + 1;
const EPS: f32 = 1e-10;

/// The periodic Hann window.
fn window() -> Vec<f32> {
    (0..N).map(|i| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / N as f64).cos() as f32).collect()
}

/// How many frames a channel of `n` samples has (padded with a frame before and a frame and a
/// step after, as Spleeter pads it).
pub fn frames(n: usize) -> usize {
    1 + (n + 2 * N + H - N) / H
}

/// How many times the models run (each of them) for a song of `n` samples.
pub fn blocks(n: usize) -> usize {
    frames(n).div_ceil(T)
}

/// Each bin's share of the voice and of the rest, from the models' two answers: squared, so
/// the two shares add up to 1.
pub fn shares(yv: &[f32], ya: &[f32]) -> (Vec<f32>, Vec<f32>) {
    yv.iter()
        .zip(ya)
        .map(|(v, a)| {
            let den = v * v + a * a + EPS;
            ((v * v + EPS / 2.0) / den, (a * a + EPS / 2.0) / den)
        })
        .unzip()
}

/// A split under way. Feed it the song ([`push`](Splitter::push) while
/// [`needs_more`](Splitter::needs_more), [`end`](Splitter::end) after the last piece), then take
/// each [`block`](Splitter::block) to both models and give their answers to
/// [`answer`](Splitter::answer), until [`done`](Splitter::done).
pub struct Splitter {
    win: Vec<f32>,
    fwd: Arc<dyn RealToComplex<f32>>,
    inv: Arc<dyn ComplexToReal<f32>>,
    frame_in: Vec<f32>,
    frame_out: Vec<f32>,
    bins: Vec<Complex32>,
    /// The song as it comes: each channel from song sample `base` on; its length once it ended.
    song: [Vec<f32>; 2],
    base: usize,
    ended: Option<usize>,
    /// The parts' sums ([vocals, music][channel]) from padded position `out_base` on
    /// (padded = song + N).
    acc: [[Vec<f32>; 2]; 2],
    out_base: usize,
    emitted: usize,
    spec: Vec<Complex32>,
    mag: Vec<f32>,
    /// The next block's first frame.
    t0: usize,
    /// The frames of the block that awaits its answer.
    count: Option<usize>,
    finished: bool,
}

impl Default for Splitter {
    fn default() -> Self {
        Self::new()
    }
}

impl Splitter {
    pub fn new() -> Splitter {
        let mut planner = RealFftPlanner::<f32>::new();
        let fwd = planner.plan_fft_forward(N);
        let inv = planner.plan_fft_inverse(N);
        Splitter {
            win: window(),
            frame_in: fwd.make_input_vec(),
            frame_out: inv.make_output_vec(),
            bins: fwd.make_output_vec(),
            fwd,
            inv,
            song: [Vec::new(), Vec::new()],
            base: 0,
            ended: None,
            acc: Default::default(),
            out_base: 0,
            emitted: 0,
            spec: vec![Complex32::new(0.0, 0.0); 2 * T * BINS],
            mag: vec![0f32; 2 * T * F],
            t0: 0,
            count: None,
            finished: false,
        }
    }

    /// Whether the next block needs more of the song first.
    pub fn needs_more(&self) -> bool {
        // the block's last frame reads the song up to (its start) samples in
        !self.finished && self.ended.is_none() && self.base + self.song[0].len() < (self.t0 + T - 1) * H
    }

    /// The song's next piece (interleaved stereo).
    pub fn push(&mut self, piece: &[f32]) {
        for f in piece.chunks_exact(2) {
            self.song[0].push(f[0]);
            self.song[1].push(f[1]);
        }
    }

    /// The song is over.
    pub fn end(&mut self) {
        if self.ended.is_none() {
            self.ended = Some(self.base + self.song[0].len());
        }
    }

    /// The loudness of the next block, for the models (2 channels x [T] frames x [F] bins, in that
    /// order); none when more of the song is needed, a block still awaits its answer, or all is done.
    pub fn block(&mut self) -> Result<Option<&[f32]>, String> {
        if self.finished || self.count.is_some() || self.needs_more() {
            return Ok(None);
        }
        let t0 = self.t0;
        let total = self.ended.map(frames);
        if total.is_some_and(|fr| t0 >= fr) {
            self.finished = true;
            return Ok(None);
        }
        let count = total.map_or(T, |fr| (fr - t0).min(T));
        // the block's spectrum and loudness (frames past the song's end stay silent, as Spleeter pads them)
        self.spec.iter_mut().for_each(|c| *c = Complex32::new(0.0, 0.0));
        self.mag.iter_mut().for_each(|m| *m = 0.0);
        let base = self.base;
        for ch in 0..2 {
            for k in 0..count {
                let start = (t0 + k) * H; // padded; the song's sample i is padded i + N
                for (i, x) in self.frame_in.iter_mut().enumerate() {
                    let at = (start + i).checked_sub(N).filter(|s| *s >= base && *s < base + self.song[ch].len());
                    *x = at.map_or(0.0, |s| self.song[ch][s - base]) * self.win[i];
                }
                self.fwd.process(&mut self.frame_in, &mut self.bins).map_err(|e| e.to_string())?;
                let at = (ch * T + k) * BINS;
                self.spec[at..at + BINS].copy_from_slice(&self.bins);
                for f in 0..F {
                    self.mag[(ch * T + k) * F + f] = self.bins[f].norm();
                }
            }
        }
        self.count = Some(count);
        Ok(Some(&self.mag))
    }

    /// The models' answers for the block: `vocals` and `music` get the parts that are now finished
    /// (interleaved stereo, the same length, added at their ends).
    pub fn answer(&mut self, yv: &[f32], ya: &[f32], vocals: &mut Vec<f32>, music: &mut Vec<f32>) -> Result<(), String> {
        if yv.len() != self.mag.len() || ya.len() != self.mag.len() {
            return Err(format!("the model answered {} and {} values, not {}", yv.len(), ya.len(), self.mag.len()));
        }
        let count = self.count.take().ok_or("no block awaits an answer")?;
        let t0 = self.t0;
        let total = self.ended.map(frames);
        // each frame's two parts, back into sound, added up where the frames overlap
        let end = (t0 + count - 1) * H + N - self.out_base;
        for part in self.acc.iter_mut() {
            for c in part.iter_mut() {
                if c.len() < end {
                    c.resize(end, 0.0);
                }
            }
        }
        for ch in 0..2 {
            for k in 0..count {
                let (mv, ma) = shares(&yv[(ch * T + k) * F..][..F], &ya[(ch * T + k) * F..][..F]);
                let at = (ch * T + k) * BINS;
                let from = (t0 + k) * H - self.out_base;
                for (part, mask) in [&mv, &ma].into_iter().enumerate() {
                    let rest = mask.iter().sum::<f32>() / F as f32;
                    for (f, s) in self.bins.iter_mut().enumerate() {
                        *s = self.spec[at + f] * if f < F { mask[f] } else { rest };
                    }
                    // (the first and last bins of a real signal's spectrum have no imaginary part)
                    self.bins[0].im = 0.0;
                    self.bins[BINS - 1].im = 0.0;
                    self.inv.process(&mut self.bins, &mut self.frame_out).map_err(|e| e.to_string())?;
                    let out = &mut self.acc[part][ch][from..from + N];
                    for i in 0..N {
                        out[i] += self.frame_out[i] / N as f32 * self.win[i];
                    }
                }
            }
        }
        // what no later frame touches is done: given out, then let go of
        let last = total.is_some_and(|fr| t0 + count >= fr);
        let done = if last { (t0 + count - 1) * H + N } else { (t0 + count) * H };
        let upto = self.ended.map_or(done - N, |n| (done - N).min(n));
        if upto > self.emitted {
            vocals.reserve(2 * (upto - self.emitted));
            music.reserve(2 * (upto - self.emitted));
            for i in self.emitted..upto {
                let p = i + N;
                // the window's square, summed over the frames that cover this sample
                let lo = (p + 1).saturating_sub(N).div_ceil(H);
                let hi = (p / H).min(t0 + count - 1);
                let w: f32 = (lo..=hi).map(|t| self.win[p - t * H] * self.win[p - t * H]).sum::<f32>().max(1e-8);
                for ch in 0..2 {
                    vocals.push(self.acc[0][ch][p - self.out_base] / w);
                    music.push(self.acc[1][ch][p - self.out_base] / w);
                }
            }
            let gone = upto + N - self.out_base;
            for part in self.acc.iter_mut() {
                for c in part.iter_mut() {
                    c.drain(..gone.min(c.len()));
                }
            }
            self.out_base += gone;
            self.emitted = upto;
        }
        // the song before the next block's first frame is let go of
        let keep = ((t0 + T) * H).saturating_sub(N);
        if keep > self.base {
            let gone = (keep - self.base).min(self.song[0].len());
            for c in self.song.iter_mut() {
                c.drain(..gone);
            }
            self.base += gone;
        }
        self.t0 += T;
        self.finished = last;
        Ok(())
    }

    /// Nothing is left to do.
    pub fn done(&self) -> bool {
        self.finished
    }

    /// How many samples (each channel) of the parts have been given out.
    pub fn emitted(&self) -> usize {
        self.emitted
    }

    /// The song's length (samples, each channel); until it ended, what has been given out.
    pub fn length(&self) -> usize {
        self.ended.unwrap_or(self.emitted)
    }
}

/// What the models answer for one block of frames: given the loudness `mag`
/// (2 channels x [T] frames x [F] bins, in that order), the voice's and the rest's (same shape).
pub type Run<'a> = dyn FnMut(&[f32]) -> Result<(Vec<f32>, Vec<f32>), String> + 'a;
/// The song's next piece (interleaved stereo); empty at its end.
pub type Feed<'a> = dyn FnMut() -> Result<Vec<f32>, String> + 'a;
/// The parts as they're ready, in order: (vocals, music), interleaved stereo, the same length.
pub type Emit<'a> = dyn FnMut(&[f32], &[f32]) -> Result<(), String> + 'a;

/// Splits the song `feed` gives into Vocals and Music, given to `emit` as they're ready; `run`
/// is the models; `report` hears how many samples (each channel) are done. The song's length.
pub fn separate(feed: &mut Feed, run: &mut Run, emit: &mut Emit, report: &dyn Fn(usize)) -> Result<usize, String> {
    let mut s = Splitter::new();
    let (mut vocals, mut music) = (Vec::new(), Vec::new());
    loop {
        while s.needs_more() {
            let piece = feed()?;
            if piece.is_empty() {
                s.end();
            } else {
                s.push(&piece);
            }
        }
        let Some(mag) = s.block()? else { break };
        let (yv, ya) = run(mag)?;
        vocals.clear();
        music.clear();
        s.answer(&yv, &ya, &mut vocals, &mut music)?;
        if !vocals.is_empty() {
            emit(&vocals, &music)?;
        }
        report(s.emitted());
        if s.done() {
            break;
        }
    }
    Ok(s.length())
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: usize = 44_100;

    fn noise(n: usize) -> Vec<f32> {
        let mut r = 1u32;
        (0..2 * n)
            .map(|_| {
                r = r.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (r >> 8) as f32 / (1u32 << 24) as f32 - 0.5
            })
            .collect()
    }

    /// A step at a time, in pieces of any size: the parts add up to the song, the models run as
    /// often as `blocks` says, and a block waits for its answer.
    #[test]
    fn a_step_at_a_time() {
        for n in [1, H, RATE, (T - 1) * H, T * H, RATE * 25 + 7] {
            let x = noise(n);
            let mut s = Splitter::new();
            let mut pieces = x.chunks(2 * 3001);
            let (mut v, mut m, mut runs) = (Vec::new(), Vec::new(), 0);
            loop {
                while s.needs_more() {
                    match pieces.next() {
                        Some(p) => s.push(p),
                        None => s.end(),
                    }
                }
                let Some(mag) = s.block().unwrap() else { break };
                let yv: Vec<f32> = mag.to_vec();
                let ya = vec![0.5; mag.len()];
                assert!(s.block().unwrap().is_none(), "the block awaits its answer");
                s.answer(&yv, &ya, &mut v, &mut m).unwrap();
                runs += 1;
            }
            assert!(s.done());
            // the desktop's reader may end exactly on a block's edge: pieces left unread are read
            for p in pieces {
                s.push(p);
            }
            s.end();
            assert_eq!(s.length(), n, "length of {n}");
            assert_eq!((v.len(), m.len()), (2 * n, 2 * n), "parts of {n}");
            assert_eq!(runs, blocks(n), "runs for {n}");
            let off = x.iter().zip(v.iter().zip(&m)).map(|(x, (v, m))| (x - v - m).abs()).fold(0.0f32, f32::max);
            assert!(off < 1e-3, "{n}: off by {off}");
        }
    }

    #[test]
    fn an_answer_nobody_asked_for_is_an_error() {
        let mut s = Splitter::new();
        let y = vec![0.0; 2 * T * F];
        assert!(s.answer(&y, &y, &mut Vec::new(), &mut Vec::new()).is_err());
    }
}

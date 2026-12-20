//! The voice's chain in Sing: howl guard → gate → low cut (100 Hz) → pitch → auto-tune (the shifter) → reverb → gain → limiter. It works
//! on the mic's blocks in place; nothing waits for a pitch estimate (the shifter follows the last one).

use super::howl::{HowlGuard, HowlState};
use super::key::Scale;
use super::pitch::{hz_to_midi, Pitch, PitchTracker};
use super::shift::Shifter;
use super::tune::target_midi;
use crate::dsp::{Cut, Room};

/// Sing's voice settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VoiceSettings {
    pub tune_on: bool,
    pub scale: Scale,
    /// 0 gentle (a 120 ms glide to the note) … 1 hard (at once).
    pub strength: f32,
    /// 0 … 1: keeps the singer's vibrato and long notes' own shape.
    pub humanize: f32,
    /// 0 … 1: the room around the voice.
    pub reverb: f32,
    pub gain_db: f32,
}

impl Default for VoiceSettings {
    fn default() -> Self {
        VoiceSettings { tune_on: true, scale: Scale::Chromatic, strength: 0.6, humanize: 0.5, reverb: 0.25, gain_db: 0.0 }
    }
}

pub struct VoiceChain {
    rate: f32,
    howl: HowlGuard,
    howl_now: HowlState,
    tracker: PitchTracker,
    low_cut: Cut,
    gate: f32,
    shifter: Shifter,
    room: Room,
    /// The correction applied now (semitones), gliding to the wanted one at the strength's pace.
    correction: f32,
    /// The note's slow-moving centre (MIDI), and how long it has been near one note (s).
    centre: Option<f32>,
    held: f32,
    held_on: Option<f32>,
    period: f32,
    last: Option<Pitch>,
    /// How much of the shifter is heard (1: auto-tune on, 0: off), and the block before it.
    tuned: f32,
    dry: Vec<f32>,
    limiter: Limiter,
}

/// The loudest the voice leaves the chain (−1 dB under full scale).
const LOUDEST: f32 = 0.89;

/// Keeps a loud voice under full scale by turning it down, never by cutting its tops off.
struct Limiter {
    /// The voice's peak, falling slowly.
    peak: f32,
    fall: f32,
}

impl Limiter {
    fn new(rate: f32) -> Limiter {
        Limiter { peak: 0.0, fall: (-1.0 / (0.150 * rate)).exp() }
    }
    #[inline]
    fn run(&mut self, x: f32) -> f32 {
        self.peak = x.abs().max(self.peak * self.fall);
        if self.peak > LOUDEST { x * LOUDEST / self.peak } else { x }
    }
}

/// Quieter than this (RMS of a block) is closed off: the room's hiss, the next room.
const GATE_OPEN: f32 = 0.003;
/// The centre follows the note over ~150 ms: a 4–8 Hz vibrato passes it by.
const CENTRE_S: f32 = 0.150;
/// How much nearer (semitones) another note must be before auto-tune moves to it.
const STAY: f32 = 0.2;
/// The gentlest retune glides over 120 ms.
const GENTLEST_S: f32 = 0.120;

impl VoiceChain {
    pub fn new(rate: u32) -> Self {
        VoiceChain {
            rate: rate as f32,
            howl: HowlGuard::new(rate),
            howl_now: HowlState::Quiet,
            tracker: PitchTracker::new(rate),
            low_cut: Cut::new(true, 100.0, rate as f64),
            gate: 0.0,
            shifter: Shifter::new(rate),
            room: Room::new(rate as f64),
            correction: 0.0,
            centre: None,
            held: 0.0,
            held_on: None,
            period: rate as f32 / 200.0,
            last: None,
            tuned: 1.0,
            dry: Vec::new(),
            limiter: Limiter::new(rate as f32),
        }
    }

    /// The voice, in place; the singer's pitch now (for the pitch line and the score).
    pub fn process(&mut self, mono: &mut [f32], s: &VoiceSettings) -> Option<Pitch> {
        if mono.is_empty() {
            return self.last;
        }
        let dt = mono.len() as f32 / self.rate;
        // first: the howl guard (speakers heard back)
        self.howl_now = self.howl.process(mono);
        // gate: opens at once, closes over ~50 ms
        let rms = (mono.iter().map(|v| v * v).sum::<f32>() / mono.len() as f32).sqrt();
        let want = if rms > GATE_OPEN { 1.0 } else { 0.0 };
        // low cut
        for v in mono.iter_mut() {
            *v = self.low_cut.run(*v as f64) as f32;
        }
        // the singer's pitch, from this block
        let pitch = self.tracker.push(mono).filter(|p| p.clarity > 0.5);
        self.last = pitch;
        // auto-tune
        let wanted = match (s.tune_on, pitch) {
            (true, Some(p)) => {
                self.period = self.rate / p.hz;
                // the mic's own pitch: the tracker listens before the shifter
                let sung = hz_to_midi(p.hz);
                let centre = match self.centre {
                    Some(c) if (sung - c).abs() < 1.0 => c + (sung - c) * (1.0 - (-dt / CENTRE_S).exp()),
                    _ => sung,
                };
                self.centre = Some(centre);
                let h = s.humanize.clamp(0.0, 1.0);
                let follow = sung + (centre - sung) * h;
                // a voice between two notes stays on the one it has until it's clearly nearer the other
                let nearest = target_midi(follow, &s.scale);
                let target = match self.held_on {
                    Some(h) if target_midi(h, &s.scale) == h && (follow - h).abs() < (follow - nearest).abs() + STAY => h,
                    _ => nearest,
                };
                if self.held_on == Some(target) {
                    self.held += dt;
                } else {
                    self.held_on = Some(target);
                    self.held = 0.0;
                }
                // long notes keep more of their own shape as humanize grows
                let long = ((self.held - 0.3) / 0.7).clamp(0.0, 1.0);
                (target - follow) * (1.0 - 0.5 * h * long)
            }
            (true, None) => self.correction, // unclear for a moment: hold the correction
            (false, _) => 0.0,
        };
        let pace = (1.0 - s.strength.clamp(0.0, 1.0)) * GENTLEST_S;
        self.correction = if pace <= 1e-4 { wanted } else { self.correction + (wanted - self.correction) * (1.0 - (-dt / pace).exp()) };
        if pitch.is_none() && s.tune_on {
            self.centre = None;
        }
        let ratio = 2f32.powf(self.correction / 12.0);
        // auto-tune off: the voice as it comes, without the shifter's delay (eased over 10 ms)
        self.dry.clear();
        self.dry.extend_from_slice(mono);
        self.shifter.process(mono, ratio, self.period);
        let (tuned, step) = (if s.tune_on { 1.0 } else { 0.0 }, 1.0 / (0.010 * self.rate));
        for (v, d) in mono.iter_mut().zip(&self.dry) {
            self.tuned += (tuned - self.tuned).clamp(-step, step);
            *v = d + (*v - d) * self.tuned;
        }
        // reverb, then gain (and the gate)
        let wet = s.reverb.clamp(0.0, 1.0);
        let (dry, wet_gain) = (1.0 - 0.4 * wet, 1.5 * wet);
        let gain = 10f32.powf(s.gain_db / 20.0);
        let close = (-1.0 / (0.050 * self.rate)).exp();
        for v in mono.iter_mut() {
            self.gate = if want > self.gate { want } else { self.gate * close };
            let x = *v * self.gate;
            let y = if wet > 0.0 {
                let [l, r] = self.room.run(x);
                x * dry + (l + r) * 0.5 * wet_gain
            } else {
                x
            };
            *v = self.limiter.run(y * gain);
        }
        pitch
    }

    /// What the howl guard is doing.
    pub fn howl(&self) -> HowlState {
        self.howl_now
    }

    /// The chain's own delay with auto-tune on (samples; off: none).
    pub fn latency_samples(&self) -> usize {
        self.shifter.latency_samples()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::karaoke::key::Key;
    use crate::karaoke::pitch::{hz_to_midi, midi_to_hz};
    use std::f32::consts::TAU;

    const RATE: u32 = 48_000;

    /// A voice-like tone following `midi(i)`: harmonics falling 12 dB an octave, with an "ah"'s formants.
    fn sing(midi: impl Fn(usize) -> f32, n: usize) -> Vec<f32> {
        let formant = |f: f32, c: f32, bw: f32| 1.0 / (1.0 + ((f - c) / bw).powi(2));
        let mut phase = 0f32;
        (0..n)
            .map(|i| {
                let f = midi_to_hz(midi(i));
                phase = (phase + TAU * f / RATE as f32) % (TAU * 1000.0);
                let mut s = 0.0;
                let mut k = 1;
                while (k as f32) * f < 5000.0 {
                    let fk = k as f32 * f;
                    s += (1.0 / (k * k) as f32) * (0.3 + formant(fk, 700.0, 130.0) + 0.7 * formant(fk, 1200.0, 150.0)) * (k as f32 * phase).sin();
                    k += 1;
                }
                0.3 * s
            })
            .collect()
    }

    /// Runs the chain on `x` in 256-sample blocks; the output's pitch (MIDI) after each block, read by a tracker of
    /// its own (None while unclear).
    fn run(x: &[f32], s: &VoiceSettings) -> Vec<Option<f32>> {
        let mut chain = VoiceChain::new(RATE);
        let mut listen = PitchTracker::new(RATE);
        x.chunks(256)
            .map(|b| {
                let mut b = b.to_vec();
                chain.process(&mut b, s);
                listen.push(&b).filter(|p| p.clarity > 0.7).map(|p| hz_to_midi(p.hz))
            })
            .collect()
    }

    fn hard(scale: Scale) -> VoiceSettings {
        VoiceSettings { tune_on: true, scale, strength: 1.0, humanize: 0.0, reverb: 0.0, gain_db: 0.0 }
    }

    const C_MAJOR: Scale = Scale::Key(Key { root: 0, minor: false });

    #[test]
    fn sliding_tone_lands_on_scale_notes() {
        // C4 up to E4 over 2 s
        let n = 2 * RATE as usize;
        let out = run(&sing(|i| 60.0 + 4.0 * i as f32 / n as f32, n), &hard(C_MAJOR));
        let heard: Vec<f32> = out.iter().skip(20).flatten().copied().collect();
        assert!(heard.len() > 200, "{} clear frames", heard.len());
        let on = heard.iter().filter(|m| [60.0, 62.0, 64.0].iter().any(|n| (*m - n).abs() * 100.0 <= 15.0)).count();
        assert!(on * 100 >= 90 * heard.len(), "{on} of {} frames on C, D or E", heard.len());
    }

    #[test]
    fn tune_off_leaves_pitch() {
        let s = VoiceSettings { tune_on: false, ..hard(C_MAJOR) };
        let out = run(&sing(|_| 61.4, RATE as usize), &s);
        let heard: Vec<f32> = out.iter().skip(20).flatten().copied().collect();
        assert!(!heard.is_empty());
        assert!(heard.iter().all(|m| (m - 61.4).abs() * 100.0 < 5.0), "{heard:?}");
    }

    #[test]
    fn a_loud_voice_is_turned_down_not_cut_off() {
        // a hot mic at +12 dB: four times over full scale before
        let x: Vec<f32> = sing(|_| 57.0, RATE as usize).iter().map(|v| v * 3.0).collect();
        let sung = |gain_db: f32| {
            let s = VoiceSettings { tune_on: false, gain_db, ..hard(C_MAJOR) };
            let mut chain = VoiceChain::new(RATE);
            let mut out = x.clone();
            for b in out.chunks_mut(120) {
                chain.process(b, &s);
            }
            out
        };
        let out = sung(12.0);
        let peak = out.iter().fold(0f32, |a, v| a.max(v.abs()));
        assert!(peak <= 0.95, "peak {peak}");
        // the shape stays the voice's own: beside the same voice at a low level, only the level differs
        let low = sung(-24.0);
        let (o, i) = (&out[24_000..], &low[24_000..]);
        let k = o.iter().zip(i).map(|(o, i)| o * i).sum::<f32>() / i.iter().map(|v| v * v).sum::<f32>();
        let off = o.iter().zip(i).map(|(o, i)| (o - k * i).powi(2)).sum::<f32>() / o.iter().map(|v| v * v).sum::<f32>();
        // (tops cut off at full scale, as before: far more)
        let cut: Vec<f32> = i.iter().map(|v| (v * 63.1).clamp(-1.0, 1.0)).collect();
        let kc = cut.iter().zip(i).map(|(o, i)| o * i).sum::<f32>() / i.iter().map(|v| v * v).sum::<f32>();
        let bad = cut.iter().zip(i).map(|(o, i)| (o - kc * i).powi(2)).sum::<f32>() / cut.iter().map(|v| v * v).sum::<f32>();
        assert!(off < 0.01 && bad > 5.0 * off, "{:.2} % distorted (cut off: {:.2} %)", off * 100.0, bad * 100.0);
    }

    #[test]
    fn a_quiet_voice_isnt_touched_by_the_limiter() {
        let mut l = Limiter::new(RATE as f32);
        for v in sing(|_| 57.0, 4_800) {
            assert_eq!(l.run(v), v);
        }
    }

    #[test]
    fn tune_off_is_the_voice_at_once() {
        // noise: only one lag fits. Tune on (the shifter's delay), then off: the voice comes out with no delay at all
        let mut r = 1u32;
        let x: Vec<f32> = (0..RATE as usize)
            .map(|_| {
                r = r.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (r >> 16) as f32 / 65_536.0 * 0.4 - 0.2
            })
            .collect();
        let mut chain = VoiceChain::new(RATE);
        let mut out = Vec::new();
        for (i, b) in x.chunks(120).enumerate() {
            let mut b = b.to_vec();
            chain.process(&mut b, &VoiceSettings { tune_on: i < 100, ..hard(C_MAJOR) });
            out.extend(b);
        }
        let n = 24_000;
        let fit = |lag: usize| (n..n + 8_000).map(|i| out[i] * x[i - lag]).sum::<f32>();
        let best = (0..500).max_by(|a, b| fit(*a).total_cmp(&fit(*b))).unwrap();
        assert_eq!(best, 0, "{best} samples late");
    }

    #[test]
    fn a_voice_between_two_notes_stays_on_one() {
        // half way between C and C sharp, wavering 6 cents either way, 5 times a second
        let x = sing(|i| 60.5 + 0.06 * (TAU * 5.0 * i as f32 / RATE as f32).sin(), 2 * RATE as usize);
        let heard: Vec<f32> = run(&x, &hard(Scale::Chromatic)).iter().skip(40).flatten().copied().collect();
        let (lo, hi) = heard.iter().fold((f32::MAX, f32::MIN), |(lo, hi), m| (lo.min(*m), hi.max(*m)));
        assert!(heard.len() > 200 && hi - lo < 0.4, "it goes {lo} to {hi}");
    }

    #[test]
    fn strength_0_glides_gently_to_the_note() {
        // a held note 30 cents sharp of D: the gentlest retune still lands within 120 ms or so, not at once
        let s = VoiceSettings { strength: 0.0, ..hard(C_MAJOR) };
        let out = run(&sing(|_| 62.3, RATE as usize), &s);
        let late: Vec<f32> = out.iter().skip(60).flatten().copied().collect(); // after 320 ms
        assert!(late.iter().all(|m| (m - 62.0).abs() * 100.0 < 15.0), "{late:?}");
        let early: Vec<f32> = out.iter().take(12).flatten().copied().collect(); // the first 64 ms
        assert!(early.iter().any(|m| (m - 62.0).abs() * 100.0 > 10.0), "it jumped: {early:?}");
    }

    #[test]
    fn humanize_keeps_vibrato() {
        // A4 with a 6 Hz ±50 cent vibrato
        let vib = |i: usize| 69.0 + 0.5 * (TAU * 6.0 * i as f32 / RATE as f32).sin();
        let s = VoiceSettings { humanize: 1.0, ..hard(C_MAJOR) };
        let out = run(&sing(vib, 2 * RATE as usize), &s);
        let heard: Vec<f32> = out.iter().skip(80).flatten().copied().collect();
        let (lo, hi) = heard.iter().fold((f32::MAX, f32::MIN), |(lo, hi), m| (lo.min(*m), hi.max(*m)));
        assert!((hi - lo) * 100.0 / 2.0 >= 35.0, "vibrato depth {} cents", (hi - lo) * 50.0);
        // and without humanize it's flattened
        let flat = run(&sing(vib, 2 * RATE as usize), &hard(C_MAJOR));
        let heard: Vec<f32> = flat.iter().skip(80).flatten().copied().collect();
        let (lo, hi) = heard.iter().fold((f32::MAX, f32::MIN), |(lo, hi), m| (lo.min(*m), hi.max(*m)));
        assert!((hi - lo) * 100.0 / 2.0 < 25.0, "vibrato depth {} cents", (hi - lo) * 50.0);
    }

    #[test]
    fn latency_under_8ms() {
        assert!(VoiceChain::new(RATE).latency_samples() <= 384);
    }

    #[test]
    fn chromatic_snaps_to_semitones() {
        let out = run(&sing(|_| 60.3, RATE as usize), &hard(Scale::Chromatic));
        let heard: Vec<f32> = out.iter().skip(20).flatten().copied().collect();
        assert!(!heard.is_empty());
        assert!(heard.iter().all(|m| (m - 60.0).abs() * 100.0 < 15.0), "{heard:?}");
    }

    #[test]
    #[cfg_attr(debug_assertions, ignore = "timed in a release build")]
    fn processing_cost() {
        let x = sing(|i| 60.0 + 4.0 * i as f32 / RATE as f32, RATE as usize);
        let s = VoiceSettings { reverb: 0.5, humanize: 0.5, ..hard(C_MAJOR) };
        let mut chain = VoiceChain::new(RATE);
        let start = std::time::Instant::now();
        for b in x.chunks(256) {
            let mut b = b.to_vec();
            chain.process(&mut b, &s);
        }
        let took = start.elapsed();
        assert!(took.as_millis() < 30, "1 s of voice took {took:?}");
    }
}

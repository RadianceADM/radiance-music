//! The song's key (for auto-tune's notes): a chromagram of the song against Krumhansl–Schmuckler's key profiles.

use std::fmt;

/// A key: its root (0 = C … 11 = B) and major or minor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    pub root: u8,
    pub minor: bool,
}

/// The notes auto-tune may land on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scale {
    Key(Key),
    /// All twelve ("All notes"): the nearest semitone.
    Chromatic,
}

pub const NOTE_NAMES: [&str; 12] = ["C", "C♯", "D", "E♭", "E", "F", "F♯", "G", "A♭", "A", "B♭", "B"];

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", NOTE_NAMES[(self.root % 12) as usize], if self.minor { "minor" } else { "major" })
    }
}

impl Key {
    /// The key `semis` semitones up (down when negative).
    pub fn transposed(self, semis: i8) -> Key {
        Key { root: (self.root as i16 + semis as i16).rem_euclid(12) as u8, minor: self.minor }
    }

    /// Which of the twelve notes (from C) are in it: major, or natural minor with its raised seventh (the
    /// leading tone sung in most minor-key melodies).
    pub fn notes(self) -> [bool; 12] {
        let steps: &[u8] = if self.minor { &[0, 2, 3, 5, 7, 8, 10, 11] } else { &[0, 2, 4, 5, 7, 9, 11] };
        let mut on = [false; 12];
        for s in steps {
            on[((self.root + s) % 12) as usize] = true;
        }
        on
    }
}

const MAJOR: [f32; 12] = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
const MINOR: [f32; 12] = [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];

fn correlation(a: &[f32; 12], b: &[f32; 12]) -> f32 {
    let (ma, mb) = (a.iter().sum::<f32>() / 12.0, b.iter().sum::<f32>() / 12.0);
    let (mut num, mut da, mut db) = (0.0, 0.0, 0.0);
    for i in 0..12 {
        num += (a[i] - ma) * (b[i] - mb);
        da += (a[i] - ma).powi(2);
        db += (b[i] - mb).powi(2);
    }
    if da <= 0.0 || db <= 0.0 { 0.0 } else { num / (da * db).sqrt() }
}

/// How much of each of the twelve notes the audio has (the notes C3 to C7, frame by frame, louder frames
/// counted no more than quieter ones).
pub fn chroma(mono: &[f32], rate: u32) -> [f32; 12] {
    // brought down to about 11 kHz first: the notes looked at are under 2.1 kHz
    let step = ((rate as f32 / 11_025.0).round() as usize).max(1);
    let r = rate as f32 / step as f32;
    let small: Vec<f32> = mono.chunks(step).map(|c| c.iter().sum::<f32>() / c.len() as f32).collect();
    let frame = 4096usize;
    let window: Vec<f32> = (0..frame).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / frame as f32).cos()).collect();
    let mut total = [0f32; 12];
    for chunk in small.chunks_exact(frame) {
        let mut c = [0f32; 12];
        for midi in 48..=96u32 {
            let f = 440.0 * 2f32.powf((midi as f32 - 69.0) / 12.0);
            // Goertzel at that note
            let w = std::f32::consts::TAU * f / r;
            let coeff = 2.0 * w.cos();
            let (mut s1, mut s2) = (0f32, 0f32);
            for (x, h) in chunk.iter().zip(&window) {
                let s = x * h + coeff * s1 - s2;
                s2 = s1;
                s1 = s;
            }
            let power = s1 * s1 + s2 * s2 - coeff * s1 * s2;
            c[(midi % 12) as usize] += power.max(0.0).sqrt();
        }
        let sum: f32 = c.iter().sum();
        if sum > 1e-6 {
            for i in 0..12 {
                total[i] += c[i] / sum;
            }
        }
    }
    total
}

/// The song's key, from its music (the instruments' part, or the whole song).
pub fn find_key(mono: &[f32], rate: u32) -> Key {
    let c = chroma(mono, rate);
    let mut best = (f32::MIN, Key { root: 0, minor: false });
    for root in 0..12u8 {
        for (minor, profile) in [(false, &MAJOR), (true, &MINOR)] {
            let mut rotated = [0f32; 12];
            for i in 0..12 {
                rotated[(i + root as usize) % 12] = profile[i];
            }
            let r = correlation(&c, &rotated);
            if r > best.0 {
                best = (r, Key { root, minor });
            }
        }
    }
    best.1
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    const RATE: u32 = 44_100;

    /// Chords, a second each: each note a tone with three harmonics, across two octaves (as a piano's comping).
    fn chords(chords: &[&[u8]]) -> Vec<f32> {
        let mut out = Vec::new();
        for notes in chords {
            for i in 0..RATE as usize {
                let t = i as f32 / RATE as f32;
                let mut s = 0.0;
                for &n in *notes {
                    let f = 440.0 * 2f32.powf((n as f32 - 69.0) / 12.0);
                    for h in 1..=3 {
                        s += (TAU * f * h as f32 * t).sin() / (h * h) as f32;
                    }
                }
                out.push(0.1 * s);
            }
        }
        out
    }

    #[test]
    fn synthetic_c_major_cadence_is_c_major() {
        // C – F – G7 – C, the root in the bass
        let x = chords(&[&[48, 60, 64, 67], &[53, 60, 65, 69], &[55, 59, 62, 65, 67], &[48, 60, 64, 67, 72]]);
        assert_eq!(find_key(&x, RATE), Key { root: 0, minor: false });
    }

    #[test]
    fn a_minor_cadence_is_a_minor() {
        // Am – Dm – E – Am (the E chord's G♯: the minor key's leading tone)
        let x = chords(&[&[45, 57, 60, 64], &[50, 57, 62, 65], &[52, 56, 59, 64], &[45, 57, 60, 64, 69]]);
        assert_eq!(find_key(&x, RATE), Key { root: 9, minor: true });
    }

    #[test]
    fn transposed_wraps() {
        assert_eq!(Key { root: 11, minor: false }.transposed(2), Key { root: 1, minor: false });
        assert_eq!(Key { root: 0, minor: true }.transposed(-1), Key { root: 11, minor: true });
        assert_eq!(Key { root: 9, minor: true }.to_string(), "A minor");
    }

    #[test]
    fn notes_of_c_major_and_a_minor() {
        let c = Key { root: 0, minor: false }.notes();
        assert_eq!(c, [true, false, true, false, true, true, false, true, false, true, false, true]);
        let a = Key { root: 9, minor: true }.notes();
        assert!(a[9] && a[11] && a[0] && a[2] && a[4] && a[5] && a[7] && a[8]); // G♯ too
        assert!(!a[1] && !a[3] && !a[6] && !a[10]);
    }
}

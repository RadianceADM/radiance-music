//! Sing's score: how much of the time the guide melody has a note, the singer was on it.

use super::guide::GuideNote;

pub struct Scorer {
    guide: Vec<GuideNote>,
    /// Per note: (frames heard during it, frames on pitch).
    counts: Vec<(u32, u32)>,
}

/// On pitch: within 50 cents of the note, in any octave.
const ON_PITCH: f32 = 0.5;

impl Scorer {
    pub fn new(guide: Vec<GuideNote>) -> Self {
        let counts = vec![(0, 0); guide.len()];
        Scorer { guide, counts }
    }

    /// What the singer sang at song time `t` (seconds; the mic's delay already taken out), MIDI or None.
    pub fn feed(&mut self, t: f64, sung: Option<f32>) {
        // the notes are in order: the one under t, if any
        let i = self.guide.partition_point(|n| n.end <= t);
        let Some(n) = self.guide.get(i).filter(|n| t >= n.start) else { return };
        let c = &mut self.counts[i];
        c.0 += 1;
        if let Some(m) = sung {
            let d = (m - n.midi).rem_euclid(12.0);
            if d.min(12.0 - d) <= ON_PITCH {
                c.1 += 1;
            }
        }
    }

    fn of(&self, keep: impl Fn(&GuideNote) -> bool) -> u8 {
        let (all, on) = self.guide.iter().zip(&self.counts).filter(|(n, _)| keep(n)).fold((0u32, 0u32), |(a, o), (_, c)| (a + c.0, o + c.1));
        if all == 0 {
            return 0;
        }
        ((on as f64 * 100.0 / all as f64).round() as u32).min(100) as u8
    }

    /// The score (0–100) of the notes starting in [start, end): a lyric line's.
    pub fn line(&self, start: f64, end: f64) -> u8 {
        self.of(|n| n.start >= start && n.start < end)
    }

    /// The song's score so far (0–100).
    pub fn total(&self) -> u8 {
        self.of(|_| true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guide() -> Vec<GuideNote> {
        // a phrase: four notes with gaps between
        vec![
            GuideNote { start: 0.0, end: 0.5, midi: 60.0 },
            GuideNote { start: 0.6, end: 1.2, midi: 64.0 },
            GuideNote { start: 1.4, end: 2.0, midi: 67.0 },
            GuideNote { start: 2.5, end: 3.5, midi: 72.0 },
        ]
    }

    /// The guide's own pitch at `t` (None between notes).
    fn at(g: &[GuideNote], t: f64) -> Option<f32> {
        g.iter().find(|n| t >= n.start && t < n.end).map(|n| n.midi)
    }

    fn sing(f: impl Fn(f64, Option<f32>) -> Option<f32>) -> Scorer {
        let g = guide();
        let mut s = Scorer::new(g.clone());
        let mut t = 0.0;
        while t < 4.0 {
            s.feed(t, f(t, at(&g, t)));
            t += 0.01;
        }
        s
    }

    #[test]
    fn guide_against_itself_scores_95_plus() {
        let s = sing(|_, g| g);
        assert!(s.total() >= 95, "{}", s.total());
        assert!(s.line(0.0, 1.3) >= 95);
    }

    #[test]
    fn octave_down_scores_same() {
        let a = sing(|_, g| g).total();
        let b = sing(|_, g| g.map(|m| m - 12.0 + 0.3)).total();
        assert_eq!(a, b);
    }

    #[test]
    fn silence_scores_0() {
        assert_eq!(sing(|_, _| None).total(), 0);
    }

    #[test]
    fn half_off_by_a_semitone_scores_about_half() {
        // the first half of every note a semitone sharp
        let g = guide();
        let s = sing(|t, m| {
            let n = g.iter().find(|n| t >= n.start && t < n.end)?;
            let first_half = t < (n.start + n.end) / 2.0;
            m.map(|m| if first_half { m + 1.0 } else { m })
        });
        assert!((40..=60).contains(&s.total()), "{}", s.total());
    }

    #[test]
    fn a_line_counts_only_its_notes() {
        // the last note sung, the rest not
        let s = sing(|t, g| if t >= 2.5 { g } else { None });
        assert_eq!(s.line(0.0, 2.2), 0);
        assert!(s.line(2.2, 4.0) >= 95);
    }
}

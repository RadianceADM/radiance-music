//! The guide melody: the notes the singer of the song sings, from its vocals part, for the pitch line and the
//! score.

use super::pitch::{hz_to_midi, PitchTracker};

/// One sung note: from, to (seconds into the song) and its pitch (MIDI, fractional).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GuideNote {
    pub start: f64,
    pub end: f64,
    pub midi: f32,
}

/// A note is at least this long (shorter ones are slides and consonants).
const SHORTEST: f64 = 0.080;
/// A frame further than this from the note it follows starts a new one (semitones).
const SAME_NOTE: f32 = 0.5;

/// The vocals part's notes, in order.
pub fn guide_melody(vocals_mono: &[f32], rate: u32) -> Vec<GuideNote> {
    let hop = (rate / 100).max(1) as usize; // 10 ms
    let mut tracker = PitchTracker::new(rate);
    // the estimate after a block is about the middle of its window: a little before the block's end
    let lag = 0.012;
    let mut frames: Vec<(f64, Option<f32>)> = Vec::new();
    for (i, block) in vocals_mono.chunks(hop).enumerate() {
        let t = ((i + 1) * hop) as f64 / rate as f64 - lag;
        let m = tracker.push(block).filter(|p| p.clarity > 0.6).map(|p| hz_to_midi(p.hz));
        frames.push((t.max(0.0), m));
    }
    let step = hop as f64 / rate as f64;
    let mut notes = Vec::new();
    let mut current: Vec<f32> = Vec::new();
    let mut start = 0.0;
    let close = |current: &mut Vec<f32>, start: f64, end: f64, notes: &mut Vec<GuideNote>| {
        if !current.is_empty() && end - start >= SHORTEST {
            let mut sorted = current.clone();
            sorted.sort_by(|a, b| a.total_cmp(b));
            notes.push(GuideNote { start, end, midi: sorted[sorted.len() / 2] });
        }
        current.clear();
    };
    for (t, m) in frames {
        match m {
            Some(m) => {
                let centre = if current.is_empty() {
                    None
                } else {
                    let mut s = current.clone();
                    s.sort_by(|a, b| a.total_cmp(b));
                    Some(s[s.len() / 2])
                };
                if let Some(c) = centre {
                    if (m - c).abs() > SAME_NOTE {
                        close(&mut current, start, t - step / 2.0, &mut notes);
                    }
                }
                if current.is_empty() {
                    start = t - step / 2.0;
                }
                current.push(m);
            }
            None => close(&mut current, start, t - step / 2.0, &mut notes),
        }
    }
    let end = vocals_mono.len() as f64 / rate as f64;
    close(&mut current, start, end, &mut notes);
    notes
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    #[test]
    fn guide_of_three_tones() {
        let rate = 48_000u32;
        let notes = [57.0f32, 59.0, 60.0]; // A3, B3, C4
        let mut x = Vec::new();
        let mut phase = 0f32;
        for m in notes {
            let f = 440.0 * 2f32.powf((m - 69.0) / 12.0);
            for _ in 0..rate / 2 {
                phase = (phase + TAU * f / rate as f32) % TAU;
                x.push(0.4 * (phase.sin() + 0.3 * (2.0 * phase).sin()));
            }
        }
        let got = guide_melody(&x, rate);
        assert_eq!(got.len(), 3, "{got:?}");
        for (i, (n, want)) in got.iter().zip(notes).enumerate() {
            let (start, end) = (i as f64 * 0.5, (i + 1) as f64 * 0.5);
            assert!((n.start - start).abs() <= 0.030, "note {i} starts at {}", n.start);
            assert!((n.end - end).abs() <= 0.030, "note {i} ends at {}", n.end);
            assert!((n.midi - want).abs() <= 0.1, "note {i} is {}", n.midi);
        }
    }
}

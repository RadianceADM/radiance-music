//! What a song's singing shows and says (#1758), pure: the banner's words, the pitch lane and your line
//! in it, the end of a sung song, and a recording's name. The desktop's session (engine) and the web
//! version both go by these.

use std::collections::VecDeque;

use super::guide::GuideNote;
use super::key::Key;

/// Your own voice later than this (ms) through the app is heard as an echo.
pub const LATE_MS: f32 = 20.0;
/// The pitch lane: this much of the song before now and after it (s).
pub const LANE_BEFORE: f64 = 3.0;
pub const LANE_AFTER: f64 = 4.0;

/// What Sing says in its banner, the most pressing first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Say {
    Howl,
    NoMic,
    MicLost,
    /// The voice comes back late: the interface's own monitor is offered.
    Late,
}

impl Say {
    pub fn text(self) -> &'static str {
        match self {
            Say::Howl => "Feedback: move the mic away or turn the speakers down",
            Say::NoMic => "No microphone found. Plug one in, then choose it in Microphone settings.",
            Say::MicLost => "Microphone disconnected. Plug it back in: Sing carries on by itself.",
            Say::Late => "Your voice comes back late through this output. The interface's own monitor has no delay (turn its Direct Monitor on).",
        }
    }
}

/// The Key button's words. `found`: the song's key has been looked for.
pub fn key_text(key: Option<Key>, found: bool, all_notes: bool) -> String {
    match (key, found, all_notes) {
        (Some(k), ..) => format!("Key: {k}"),
        (None, false, false) => "Key: finding…".into(),
        _ => "Key: All Notes".into(),
    }
}

/// The guide's notes between `from` and `to`, as heard (moved by `semis`).
pub fn lane(guide: &[GuideNote], semis: i8, from: f64, to: f64) -> Vec<GuideNote> {
    let up = semis as f32;
    guide.iter().filter(|g| g.end > from && g.start < to).map(|g| GuideNote { midi: g.midi + up, ..*g }).collect()
}

/// Your line in the lane: each pitch in the octave of the guide note it's under (an octave apart is right too).
pub fn line(sung: &VecDeque<(f64, Option<f32>)>, lane: &[GuideNote], from: f64, to: f64) -> Vec<(f64, Option<f32>)> {
    let middle = middle_of(lane);
    sung.iter()
        .filter(|(t, _)| *t >= from && *t <= to)
        .map(|(t, m)| {
            let near = lane.iter().find(|g| *t >= g.start && *t < g.end).map(|g| g.midi).unwrap_or(middle);
            (*t, m.map(|m| folded(m, near)))
        })
        .collect()
}

/// The middle of the notes shown (with none: the middle of a voice).
fn middle_of(lane: &[GuideNote]) -> f32 {
    let (lo, hi) = lane.iter().fold((f32::MAX, f32::MIN), |(lo, hi), g| (lo.min(g.midi), hi.max(g.midi)));
    if lo > hi { 63.5 } else { (lo + hi) / 2.0 }
}

/// The notes the lane shows, lowest and highest: the guide's with room round them, an octave and more at least.
pub fn lane_range(lane: &[GuideNote]) -> (f32, f32) {
    let mid = middle_of(lane);
    let half = lane.iter().fold(6.0f32, |a, g| a.max((g.midi - mid).abs())) + 2.0;
    (mid - half, mid + half)
}

/// `m` in the octave nearest `near`.
fn folded(m: f32, near: f32) -> f32 {
    m + 12.0 * ((near - m) / 12.0).round()
}

/// The song was sung to its end: past (or within 2 s of) its last sung note.
pub fn sung_through(guide: &[GuideNote], last_at: f64) -> bool {
    guide.last().is_some_and(|n| last_at >= n.end - 2.0)
}

/// The same song started over (repeat): it was sung to its end and is at its beginning again.
pub fn started_over(guide: &[GuideNote], at: f64, last_at: f64) -> bool {
    at < 5.0 && at < last_at - 5.0 && sung_through(guide, last_at)
}

/// The most characters of the artist, and of the title, in a recording's name.
const NAME_PART: usize = 80;

/// A recording's name without its extension: "<artist> - <title> <stamp>", safe on every system.
pub fn recording_name(artist: &str, title: &str, stamp: &str) -> String {
    let clean = |t: &str| {
        let mut out = String::new();
        for c in t.chars() {
            if "/\\:*?\"<>|".contains(c) || c.is_control() {
                out.push_str(" - ");
            } else {
                out.push(c);
            }
        }
        let words = out.split_whitespace().collect::<Vec<_>>().join(" ");
        // Windows paths are short, and a name can't end in a dot or a space
        let short: String = words.chars().take(NAME_PART).collect();
        short.trim_end_matches(['.', ' ']).to_string()
    };
    format!("{} - {} {stamp}", clean(artist), clean(title))
}

/// A sample of the recording's mix, kept under full scale: above 0.8 it rounds off, never clips.
pub fn rounded_off(x: f32) -> f32 {
    const KNEE: f32 = 0.8;
    const ROOM: f32 = 0.19;
    let over = x.abs() - KNEE;
    if over <= 0.0 { x } else { x.signum() * (KNEE + ROOM * (over / ROOM).tanh()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lane_shows_an_octave_and_more() {
        let (lo, hi) = lane_range(&[]);
        assert!(hi - lo >= 12.0);
        let wide = [GuideNote { start: 0.0, end: 1.0, midi: 50.0 }, GuideNote { start: 1.0, end: 2.0, midi: 74.0 }];
        assert_eq!(lane_range(&wide), (48.0, 76.0));
    }

    #[test]
    fn a_recording_is_named_for_its_song() {
        assert_eq!(recording_name("AC/DC", "Who? ", "2026-12-30 21.40"), "AC - DC - Who - 2026-12-30 21.40");
    }

    #[test]
    fn the_mix_never_clips() {
        assert_eq!(rounded_off(0.5), 0.5);
        assert!(rounded_off(3.0) < 1.0 && rounded_off(-3.0) > -1.0);
    }
}

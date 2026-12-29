//! Sing in the browser (site/app): the desktop's own rules from `core::karaoke` as the page and its audio
//! thread call them: a song's key and guide, the lane and the score as it's sung, the voice chain's
//! settings, and the take (your voice with the song as you heard it). What runs the mic is the page's.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::VecDeque;

use radiance_core::karaoke::guide::{self, GuideNote};
use radiance_core::karaoke::key::{find_key, Key, Scale};
use radiance_core::karaoke::score::Scorer;
use radiance_core::karaoke::session::{self as core, Say, LANE_BEFORE};
use serde_json::json;

/// The song's key and guide melody from its Music and Vocals parts (mono): `{"guide", "root", "minor"}`.
pub fn prepare(music: &[f32], vocals: &[f32], rate: u32) -> String {
    let notes = guide::guide_melody(vocals, rate);
    let key = find_key(music, rate);
    json!({ "guide": guide::to_json(&notes), "root": key.root, "minor": key.minor }).to_string()
}

/// One song being sung.
#[derive(Default)]
pub struct Sung {
    guide: Vec<GuideNote>,
    own: Option<Key>,
    found: bool,
    pub semis: i8,
    pub all_notes: bool,
    sung: VecDeque<(f64, Option<f32>)>,
    scorer: Option<Scorer>,
    pub sang: bool,
    pub last_at: f64,
}

impl Sung {
    /// The song's key and guide are here. A key picked while they were being found stays.
    pub fn ready(&mut self, guide_json: &str, root: u8, minor: bool) {
        self.guide = guide::from_json(guide_json);
        self.scorer = Some(Scorer::new(self.guide.clone()));
        self.own.get_or_insert(Key { root: root % 12, minor });
        self.found = true;
    }

    /// The key as heard (transposed); None: all notes, or not found yet.
    pub fn key(&self) -> Option<Key> {
        self.own.filter(|_| !self.all_notes).map(|k| k.transposed(self.semis))
    }

    pub fn scale(&self) -> Scale {
        self.key().map(Scale::Key).unwrap_or(Scale::Chromatic)
    }

    pub fn key_text(&self) -> String {
        core::key_text(self.key(), self.found, self.all_notes)
    }

    /// The key picked (as heard; `root` below 0: all notes). Answers the song's own key to keep, if one.
    pub fn pick_key(&mut self, root: i32, minor: bool) -> Option<Key> {
        self.all_notes = root < 0;
        if root < 0 {
            return None;
        }
        let own = Key { root: (root % 12) as u8, minor }.transposed(-self.semis);
        self.own = Some(own);
        Some(own)
    }

    pub fn transpose_by(&mut self, d: i8) -> i8 {
        self.semis = (self.semis + d).clamp(-6, 6);
        self.semis
    }

    /// Your pitch (MIDI; None: nothing clear) at `t` of the song.
    pub fn heard(&mut self, t: f64, midi: Option<f32>) {
        self.sung.push_back((t, midi));
        self.sang |= midi.is_some();
        let semis = self.semis as f32;
        if let Some(s) = self.scorer.as_mut() {
            s.feed(t, midi.map(|m| m - semis));
        }
    }

    /// The song is at `at`: what's out of the lane's reach is let go.
    pub fn tick(&mut self, at: f64) {
        self.last_at = at;
        while self.sung.front().is_some_and(|(t, _)| *t < at - LANE_BEFORE - 1.0 || *t > at + 1.0) {
            self.sung.pop_front();
        }
    }

    pub fn score(&self) -> u8 {
        self.scorer.as_ref().map(|s| s.total()).unwrap_or(0)
    }

    pub fn sung_through(&self) -> bool {
        core::sung_through(&self.guide, self.last_at)
    }

    pub fn started_over(&self, at: f64) -> bool {
        core::started_over(&self.guide, at, self.last_at)
    }

    /// The lane from `from` to `to`: `{"notes": [[start, end, midi]], "line": [[t, midi|null]], "low", "high"}`.
    pub fn lane(&self, from: f64, to: f64) -> String {
        let lane = core::lane(&self.guide, self.semis, from, to);
        let (low, high) = core::lane_range(&lane);
        let notes: Vec<_> = lane.iter().map(|g| json!([g.start, g.end, g.midi])).collect();
        json!({ "notes": notes, "line": core::line(&self.sung, &lane, from, to), "low": low, "high": high }).to_string()
    }
}

/// The banner's words, the most pressing first; "" when there's nothing to say.
pub fn say(howl: bool, no_mic: bool, lost: bool, late: bool) -> &'static str {
    [(howl, Say::Howl), (no_mic, Say::NoMic), (lost, Say::MicLost), (late, Say::Late)].into_iter().find(|(on, _)| *on).map_or("", |(_, s)| s.text())
}

/// The take: the voice for a moment of the song reaches the mic `delay` frames after the song passed, so
/// the song waits that long and the two are written together (the desktop's record.rs, on one clock).
pub struct Take {
    delay: usize,
    /// Voice frames still to skip: they answer a moment before the take.
    skip: usize,
    song: VecDeque<[f32; 2]>,
    out: Vec<i16>,
}

impl Take {
    pub fn new(delay: usize) -> Take {
        Take { delay, skip: delay, song: VecDeque::with_capacity(delay + 4096), out: Vec::new() }
    }

    /// A block of the song (interleaved stereo) and of the voice (mono), of the same moment.
    pub fn push(&mut self, song: &[f32], voice: &[f32]) {
        for (f, &v) in song.chunks_exact(2).zip(voice) {
            self.song.push_back([f[0], f[1]]);
            if self.skip > 0 {
                self.skip -= 1;
            } else if let Some(s) = self.song.pop_front() {
                self.mix(s, v);
            }
        }
    }

    fn mix(&mut self, s: [f32; 2], v: f32) {
        for x in s {
            self.out.push((core::rounded_off(x + v) * 32_767.0) as i16);
        }
    }

    /// What's mixed so far (interleaved stereo); the song still waiting stays.
    pub fn drain(&mut self) -> Vec<i16> {
        std::mem::take(&mut self.out)
    }

    /// The take's end: the song still waiting goes out too.
    pub fn finish(&mut self) -> Vec<i16> {
        while let Some(s) = self.song.pop_front() {
            self.mix(s, 0.0);
        }
        self.skip = self.delay;
        self.drain()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GUIDE: &str = "[[10.0, 12.0, 57.0], [100.0, 104.0, 60.0]]";

    #[test]
    fn the_key_follows_the_transpose_and_the_pick_is_kept() {
        let mut s = Sung::default();
        assert_eq!(s.key_text(), "Key: finding…");
        s.ready(GUIDE, 9, true);
        assert_eq!(s.key_text(), "Key: A minor");
        assert_eq!(s.transpose_by(3), 3);
        assert_eq!(s.key_text(), "Key: C minor");
        assert_eq!(s.pick_key(2, false), Some(Key { root: 11, minor: false }), "kept as the song's own");
        assert_eq!(s.pick_key(-1, false), None);
        assert_eq!((s.scale(), s.key_text().as_str()), (Scale::Chromatic, "Key: All Notes"));
    }

    #[test]
    fn a_sung_note_scores_and_draws_and_the_end_is_known() {
        let mut s = Sung::default();
        s.ready(GUIDE, 9, true);
        let mut t = 10.0;
        while t < 12.0 {
            s.heard(t, Some(45.0));
            t += 0.02;
        }
        s.tick(12.0);
        assert!(s.sang && s.score() > 0);
        assert!(s.lane(9.0, 13.0).contains("57.0"), "an octave down is drawn on the guide");
        assert!(!s.sung_through());
        s.tick(103.0);
        assert!(s.sung_through() && s.started_over(1.0));
    }

    #[test]
    fn the_banner_says_the_most_pressing_thing() {
        assert_eq!(say(false, false, false, false), "");
        assert_eq!(say(true, true, false, true), Say::Howl.text());
        assert_eq!(say(false, false, true, true), Say::MicLost.text());
    }

    #[test]
    fn the_take_lines_the_voice_up_with_the_song() {
        let mut t = Take::new(3);
        // the song's frame 0 is heard back in the voice 3 frames later
        let song: Vec<f32> = (0..8).flat_map(|i| [if i == 0 { 0.25 } else { 0.0 }; 2]).collect();
        let voice: Vec<f32> = (0..8).map(|i| if i == 3 { 0.25 } else { 0.0 }).collect();
        t.push(&song, &voice);
        let mut out = t.drain();
        out.extend(t.finish());
        assert_eq!(out.len(), 16, "as long as the song was");
        assert_eq!(out[0], (0.5f32 * 32_767.0) as i16, "both on the same frame");
        assert!(out[2..].iter().all(|&x| x == 0));
    }

    #[test]
    fn a_song_is_prepared_from_its_parts() {
        let rate = 44_100;
        let tone: Vec<f32> = (0..rate * 2).map(|i| 0.3 * (std::f32::consts::TAU * 440.0 * i as f32 / rate as f32).sin()).collect();
        let v: serde_json::Value = serde_json::from_str(&prepare(&tone, &tone, rate)).unwrap();
        assert!(!guide::from_json(v["guide"].as_str().unwrap()).is_empty());
        assert!(v["root"].as_u64().is_some());
    }
}

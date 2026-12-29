//! One song being sung (#1758), the same for every app: the mic and its news, the song's key and guide, the
//! transpose, your pitch over the last seconds, the score and the recording. The apps show it and hand it the
//! song's place; the player (the guide voice's volume, Sing's output) stays with whoever plays the song.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};

use radiance_core::karaoke::guide::GuideNote;
use radiance_core::karaoke::howl::HowlState;
use radiance_core::karaoke::key::{Key, Scale};
use radiance_core::karaoke::score::Scorer;

use super::mic::{self, Mic, MicSettings, SingEvent};
use super::{record, transpose, SongForSing};
use crate::track::Track;

/// Your own voice later than this (ms) through the app is heard as an echo.
pub const LATE_MS: f32 = 20.0;
/// The pitch lane: this much of the song before now and after it (s).
pub const LANE_BEFORE: f64 = 3.0;
pub const LANE_AFTER: f64 = 4.0;

/// The mic's level now (0–1, as f32 bits), from its thread.
static LEVEL: AtomicU32 = AtomicU32::new(0);
/// Counts every mic start, in any session: only the newest one counts.
static STARTS: AtomicU32 = AtomicU32::new(0);

/// The mic's loudness now, 0 to 1.
pub fn level() -> f32 {
    f32::from_bits(LEVEL.load(Ordering::Relaxed))
}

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

/// A mic started off the window's thread (drivers take their time).
pub struct Started {
    /// Sing's output (mic::pick_output): the song goes there too. None: where it always plays.
    pub output: Option<String>,
    mic: Result<(Mic, Receiver<SingEvent>), String>,
}

/// Starts the mic as `s` says (slow: not on the window's thread).
pub fn start_mic(s: MicSettings) -> Started {
    let output = mic::pick_output(&mic::outputs(), s.output.as_deref()).map(|d| d.id.clone());
    let (tx, rx) = channel();
    let tx = Mutex::new(tx);
    let events: mic::Events = Arc::new(move |e| {
        let _ = tx.lock().unwrap_or_else(|e| e.into_inner()).send(e);
    });
    let tap: mic::Tap = Box::new(|x: &[f32]| {
        let peak = x.iter().fold(0f32, |a, v| a.max(v.abs()));
        LEVEL.store(peak.min(1.0).to_bits(), Ordering::Relaxed);
    });
    Started { output, mic: Mic::start(s, events, Some(tap)).map(|m| (m, rx)) }
}

/// The mic running, with its news, handed from one song's session to the next one's (the voice goes on).
pub struct Carry {
    mic: Mic,
    events: Receiver<SingEvent>,
    start: u32,
    key: MicKey,
    lost: bool,
    howl: HowlState,
    late: bool,
}

/// What a mic runs on: its input, channel and output. A change in any of them starts it again.
pub type MicKey = (Option<String>, u8, Option<String>);

pub fn mic_key(s: &MicSettings) -> MicKey {
    (s.input.clone(), s.channel, s.output.clone())
}

pub struct Session {
    pub song: Track,
    /// Its key and guide, once found (a few seconds the first time).
    pub data: Option<SongForSing>,
    /// The song's transpose (−6…+6).
    pub semis: i8,
    /// "All Notes" picked instead of the song's key.
    pub all_notes: bool,
    /// Your pitch over the last seconds: (song time, MIDI as sung).
    pub sung: VecDeque<(f64, Option<f32>)>,
    /// Your voice was heard in this song (a score is worth showing).
    pub sang: bool,
    /// Its key and guide were looked for (found or not).
    pub prepared: bool,
    /// Where the song was last.
    pub last_at: f64,
    howl: HowlState,
    lost: bool,
    no_mic: bool,
    late: bool,
    scorer: Option<Scorer>,
    mic: Option<Mic>,
    events: Option<Receiver<SingEvent>>,
    /// This session's newest mic start (0: none yet).
    start: u32,
    /// What the mic runs on.
    mic_key: Option<MicKey>,
    recording: bool,
}

impl Session {
    pub fn new(song: Track) -> Session {
        transpose::set_transpose(0);
        Session {
            song,
            data: None,
            semis: 0,
            all_notes: false,
            sung: VecDeque::new(),
            sang: false,
            prepared: false,
            last_at: 0.0,
            howl: HowlState::Quiet,
            lost: false,
            no_mic: false,
            late: false,
            scorer: None,
            mic: None,
            events: None,
            start: 0,
            mic_key: None,
            recording: false,
        }
    }

    /// The song's key and guide are here.
    pub fn ready(&mut self, data: SongForSing) {
        self.scorer = Some(Scorer::new(data.guide.clone()));
        self.data = Some(data);
    }

    // ---- the mic

    /// The mic is about to start (again): the one before stops first (an interface's driver takes one at a
    /// time). The number goes back to `started` with it.
    pub fn starting(&mut self) -> u32 {
        self.mic = None;
        self.events = None;
        self.mic_key = None;
        (self.lost, self.no_mic, self.late, self.howl) = (false, false, false, HowlState::Quiet);
        self.start = STARTS.fetch_add(1, Ordering::Relaxed) + 1;
        self.start
    }

    /// The mic start number `n` is done. False: a newer one is on its way (this one stops again).
    pub fn started(&mut self, n: u32, s: Started, settings: &MicSettings) -> bool {
        if n != self.start {
            return false;
        }
        match s.mic {
            Ok((m, events)) => {
                // what was changed while it started
                m.set_voice(self.voice(settings));
                m.set_hear_myself(settings.hear_myself);
                self.mic = Some(m);
                self.mic_key = Some(mic_key(settings));
                self.events = Some(events);
            }
            Err(e) => {
                crate::log::note(&format!("sing: the mic didn't start: {e}"));
                self.no_mic = true;
            }
        }
        true
    }

    /// The mic and its news, to go on in the next song's session. None: it isn't running.
    pub fn take_mic(&mut self) -> Option<Carry> {
        let (mic, events) = (self.mic.take()?, self.events.take()?);
        // what it said so far, but the pitches: the banner's state goes with it
        for e in events.try_iter().collect::<Vec<_>>() {
            if !matches!(e, SingEvent::Pitch(_)) {
                self.heard(e, 0.0, true);
            }
        }
        let key = self.mic_key.take()?;
        Some(Carry { mic, events, start: self.start, key, lost: self.lost, howl: self.howl, late: self.late })
    }

    /// The running mic of the song before goes on in this one, if it runs on what `s` says (else it's let go and
    /// false: the mic starts again). This song's key isn't known yet: the voice is tuned to nothing till it is.
    pub fn adopt(&mut self, c: Carry, s: &MicSettings) -> bool {
        if c.key != mic_key(s) {
            return false;
        }
        self.start = c.start;
        self.mic_key = Some(c.key);
        self.mic = Some(c.mic);
        self.events = Some(c.events);
        self.changed(s);
        (self.lost, self.howl) = (c.lost, c.howl);
        self.late = self.late || c.late;
        true
    }

    /// The mic was asked for (it's going, starting, or couldn't).
    pub fn mic_asked(&self) -> bool {
        self.start != 0
    }

    pub fn has_mic(&self) -> bool {
        self.mic.is_some()
    }

    /// Microphone settings or the bar changed (not the devices: those start the mic again).
    pub fn changed(&mut self, s: &MicSettings) {
        if let Some(m) = &self.mic {
            m.set_voice(self.voice(s));
            m.set_hear_myself(s.hear_myself);
        }
        self.late = s.hear_myself && self.mic.is_some() && mic::measured_delay_ms().is_some_and(|ms| ms > LATE_MS);
    }

    /// The voice's settings with this song's scale: its key, transposed with the song, or all notes.
    pub fn voice(&self, s: &MicSettings) -> radiance_core::karaoke::voice::VoiceSettings {
        radiance_core::karaoke::voice::VoiceSettings { scale: self.scale(), ..s.voice }
    }

    // ---- the key

    /// The key as heard (transposed); None: all notes, or not found yet.
    pub fn key(&self) -> Option<Key> {
        self.data.as_ref().filter(|_| !self.all_notes).map(|d| d.key.transposed(self.semis))
    }

    pub fn scale(&self) -> Scale {
        self.key().map(Scale::Key).unwrap_or(Scale::Chromatic)
    }

    /// The Key button's words.
    pub fn key_text(&self) -> String {
        match (self.key(), &self.data, self.all_notes) {
            (Some(k), ..) => format!("Key: {k}"),
            (None, None, false) => "Key: finding…".into(),
            _ => "Key: All Notes".into(),
        }
    }

    /// The key picked (as heard, so the song's own is that transposed back), kept for the song; None: all notes.
    pub fn pick_key(&mut self, key: Option<Key>) {
        self.all_notes = key.is_none();
        let Some(k) = key else { return };
        let own = k.transposed(-self.semis);
        crate::db::set_sing_key(&self.song.key(), own.root, own.minor, true);
        match self.data.as_mut() {
            Some(d) => (d.key, d.fixed) = (own, true),
            None => self.data = Some(SongForSing { key: own, fixed: true, guide: Vec::new() }),
        }
    }

    /// The song up or down by `d` semitones (−6…+6 in all); the key and the guide go with it.
    pub fn transpose_by(&mut self, d: i8) {
        self.semis = (self.semis + d).clamp(-6, 6);
        transpose::set_transpose(self.semis);
    }

    // ---- as it plays

    /// The song is at `at`: the mic's news since, into your line and the score.
    pub fn tick(&mut self, at: f64, s: &MicSettings) {
        self.last_at = at;
        let delay = (mic::measured_delay_ms().unwrap_or(0.0) as f64 + s.nudge_ms as f64) / 1000.0;
        let news: Vec<SingEvent> = self.events.as_ref().map(|rx| rx.try_iter().collect()).unwrap_or_default();
        for e in news {
            self.heard(e, at - delay, s.hear_myself);
        }
        while self.sung.front().is_some_and(|(t, _)| *t < at - LANE_BEFORE - 1.0 || *t > at + 1.0) {
            self.sung.pop_front();
        }
    }

    /// The mic's news, for the moment `t` of the song (tick's; and screenshots').
    pub fn heard(&mut self, e: SingEvent, t: f64, hear_myself: bool) {
        match e {
            SingEvent::Pitch(m) => {
                self.sung.push_back((t, m));
                self.sang |= m.is_some();
                if let Some(sc) = self.scorer.as_mut() {
                    sc.feed(t, m.map(|m| m - self.semis as f32));
                }
            }
            SingEvent::Howl(h) => self.howl = h,
            SingEvent::MicLost => self.lost = true,
            SingEvent::MicBack => self.lost = false,
            SingEvent::Delay(ms) => self.late = hear_myself && ms > LATE_MS,
        }
    }

    pub fn say(&self) -> Option<Say> {
        match self.howl {
            HowlState::Notching { .. } | HowlState::Ducking => Some(Say::Howl),
            _ if self.no_mic => Some(Say::NoMic),
            _ if self.lost => Some(Say::MicLost),
            _ if self.late => Some(Say::Late),
            _ => None,
        }
    }

    /// 0 to 100, so far.
    pub fn score(&self) -> u8 {
        self.scorer.as_ref().map(|s| s.total()).unwrap_or(0)
    }

    /// The song was sung to its end: past (or within 2 s of) its last sung note.
    pub fn sung_through(&self) -> bool {
        self.data.as_ref().and_then(|d| d.guide.last()).is_some_and(|n| self.last_at >= n.end - 2.0)
    }

    /// The same song started over (repeat): it was sung to its end and is at its beginning again.
    pub fn started_over(&self, at: f64) -> bool {
        at < 5.0 && at < self.last_at - 5.0 && self.sung_through()
    }

    /// The guide's notes in the lane now, as heard (transposed).
    pub fn lane(&self, from: f64, to: f64) -> Vec<GuideNote> {
        let up = self.semis as f32;
        let notes = self.data.as_ref().map(|d| d.guide.as_slice()).unwrap_or_default();
        notes.iter().filter(|g| g.end > from && g.start < to).map(|g| GuideNote { midi: g.midi + up, ..*g }).collect()
    }

    /// Your line in the lane: each pitch in the octave of the guide note it's under (an octave apart is right too).
    pub fn line(&self, from: f64, to: f64) -> Vec<(f64, Option<f32>)> {
        let lane = self.lane(from, to);
        let middle = middle_of(&lane);
        self.sung
            .iter()
            .filter(|(t, _)| *t >= from && *t <= to)
            .map(|(t, m)| {
                let near = lane.iter().find(|g| *t >= g.start && *t < g.end).map(|g| g.midi).unwrap_or(middle);
                (*t, m.map(|m| folded(m, near)))
            })
            .collect()
    }

    // ---- the recording

    pub fn recording(&self) -> bool {
        self.recording
    }

    pub fn record(&mut self) -> Result<(), String> {
        record::start_recording(&self.song)?;
        self.recording = true;
        Ok(())
    }

    /// The recording's end: kept in the list with the score so far (its file), or why it's broken (not listed).
    pub fn stop_recording(&mut self) -> Option<Result<PathBuf, String>> {
        if !std::mem::take(&mut self.recording) {
            return None;
        }
        let done = record::end_recording()?;
        if let Ok(path) = &done {
            let at = gst::glib::DateTime::now_utc().map(|d| d.to_unix()).unwrap_or(0);
            crate::db::add_sing_recording(&crate::db::SingRecording { file: path.display().to_string(), key: self.song.key(), at, score: self.score() });
        }
        Some(done)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop_recording();
        self.mic = None;
        LEVEL.store(0, Ordering::Relaxed);
        transpose::set_transpose(0);
    }
}

/// The song's score for its card: kept as its best if it is. (the score, the best, it's a new best)
pub fn scored(song_key: &str, total: u8) -> (u8, u8, bool) {
    let new = crate::db::sing_scored(song_key, total);
    (total, crate::db::sing_best(song_key).unwrap_or(total), new)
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

/// Screenshots: a made-up moment (12.2 s) of a song being sung, no mic. `state`: singing, howl, lost or late.
pub fn sample(song: Track, state: &str) -> (Session, Vec<radiance_core::sing::SungLine>) {
    use crate::lyrics::{Line, Word};
    let line = |s: f64, e: f64, text: &str| {
        let words = text.split(' ').enumerate().map(|(i, w)| Word { start: s + i as f64 * 0.45, end: s + i as f64 * 0.45 + 0.4, text: w.into() }).collect();
        Line { start: s, end: e, text: text.into(), words, singer: None }
    };
    let lines = radiance_core::sing::prepare(vec![line(10.0, 13.5, "Sa ilalim ng mga bituin"), line(13.6, 17.0, "Ikaw ang aking hiling"), line(17.2, 20.5, "Kahit malayo ka man")]);
    let note = |start: f64, end: f64, midi: f32| GuideNote { start, end, midi };
    let guide = vec![note(10.0, 10.9, 64.0), note(11.0, 11.8, 67.0), note(11.9, 13.3, 69.0), note(13.6, 14.6, 67.0), note(14.7, 16.8, 64.0)];
    let at = 12.2;
    let mut s = Session::new(song);
    s.ready(SongForSing { key: Key { root: 9, minor: true }, fixed: false, guide: guide.clone() });
    s.last_at = at;
    let mut x = 9.5;
    while x <= at {
        let m = guide.iter().find(|n| x >= n.start && x < n.end).map(|n| n.midi + 0.25 * (x as f32 * 11.0).sin());
        s.heard(SingEvent::Pitch(m), x, true);
        x += 0.02;
    }
    match state {
        "howl" => s.heard(SingEvent::Howl(HowlState::Notching { hz: 1000.0 }), at, true),
        "lost" => s.heard(SingEvent::MicLost, at, true),
        "late" => s.heard(SingEvent::Delay(45.0), at, true),
        _ => {}
    }
    LEVEL.store(0.55f32.to_bits(), Ordering::Relaxed);
    (s, lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song() -> Track {
        Track { source: crate::track::Source::YouTube, id: "session-test".into(), title: "Bituin".into(), artist: "Ana".into(), album: String::new(), seconds: 120, art: String::new(), format: String::new(), file: None, video: false, genres: None }
    }

    /// A session with a guide (an A minor song, two notes), no mic.
    fn sung() -> Session {
        let mut s = Session::new(song());
        s.ready(SongForSing { key: Key { root: 9, minor: true }, fixed: false, guide: vec![GuideNote { start: 10.0, end: 12.0, midi: 57.0 }, GuideNote { start: 100.0, end: 104.0, midi: 60.0 }] });
        s
    }

    #[test]
    fn the_key_and_the_guide_follow_the_transpose() {
        let mut s = sung();
        assert_eq!(s.key_text(), "Key: A minor");
        s.transpose_by(3);
        assert_eq!(s.key(), Some(Key { root: 0, minor: true }));
        assert_eq!(s.lane(9.0, 13.0)[0].midi, 60.0);
        s.transpose_by(9);
        assert_eq!(s.semis, 6, "no further than +6");
        s.pick_key(None);
        assert_eq!((s.scale(), s.key_text().as_str()), (Scale::Chromatic, "Key: All Notes"));
    }

    #[test]
    fn the_key_is_being_found_until_it_is() {
        assert_eq!(Session::new(song()).key_text(), "Key: finding…");
    }

    #[test]
    fn an_octave_down_is_drawn_on_the_guide_and_scores() {
        let mut s = sung();
        let mut t = 10.0;
        while t < 12.0 {
            s.heard(SingEvent::Pitch(Some(45.0)), t, true);
            t += 0.02;
        }
        assert!(s.line(9.0, 13.0).iter().all(|(_, m)| *m == Some(57.0)));
        assert!(s.sang && s.score() > 0);
    }

    #[test]
    fn the_score_takes_the_transpose_out() {
        let (mut up, mut plain) = (sung(), sung());
        up.transpose_by(2);
        let mut t = 10.0;
        while t < 12.0 {
            up.heard(SingEvent::Pitch(Some(59.0)), t, true);
            plain.heard(SingEvent::Pitch(Some(57.0)), t, true);
            t += 0.02;
        }
        assert_eq!(up.score(), plain.score());
    }

    #[test]
    fn a_score_is_for_a_song_sung_to_its_end() {
        let mut s = sung();
        s.last_at = 50.0;
        assert!(!s.sung_through() && !s.started_over(1.0));
        s.last_at = 103.0;
        assert!(s.sung_through() && s.started_over(1.0) && !s.started_over(103.1));
        assert!(!Session::new(song()).sung_through());
    }

    #[test]
    fn feedback_is_said_before_anything_else() {
        let mut s = sung();
        assert_eq!(s.say(), None);
        s.heard(SingEvent::Delay(45.0), 0.0, false);
        assert_eq!(s.say(), None, "not heard through the app: nothing is late");
        s.heard(SingEvent::Delay(45.0), 0.0, true);
        assert_eq!(s.say(), Some(Say::Late));
        s.heard(SingEvent::MicLost, 0.0, true);
        assert_eq!(s.say(), Some(Say::MicLost));
        s.heard(SingEvent::Howl(HowlState::Ducking), 0.0, true);
        assert_eq!(s.say(), Some(Say::Howl));
        s.heard(SingEvent::Howl(HowlState::Quiet), 0.0, true);
        s.heard(SingEvent::MicBack, 0.0, true);
        assert_eq!(s.say(), Some(Say::Late));
    }

    #[test]
    fn only_the_newest_mic_start_counts() {
        let mut s = sung();
        let old = s.starting();
        let new = s.starting();
        let failed = || Started { output: None, mic: Err("none here".into()) };
        assert!(!s.started(old, failed(), &MicSettings::default()));
        assert_eq!(s.say(), None);
        assert!(s.started(new, failed(), &MicSettings::default()));
        assert_eq!(s.say(), Some(Say::NoMic));
    }

    #[test]
    fn a_mic_start_of_the_song_before_never_counts() {
        let old = sung().starting();
        let mut next = sung();
        next.starting();
        assert!(!next.started(old, Started { output: None, mic: Err("none here".into()) }, &MicSettings::default()), "the same song sung again is another session");
    }

    #[test]
    fn the_lane_shows_an_octave_and_more() {
        let (lo, hi) = lane_range(&[]);
        assert!(hi - lo >= 12.0);
        let wide = [GuideNote { start: 0.0, end: 1.0, midi: 50.0 }, GuideNote { start: 1.0, end: 2.0, midi: 74.0 }];
        assert_eq!(lane_range(&wide), (48.0, 76.0));
    }
}

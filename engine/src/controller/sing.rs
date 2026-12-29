//! Sing (#1758) for the native apps, as the Linux app's page (src/ui/sing_page.rs): Headphones or Speakers the first
//! time, a song not split yet split first, the mic with its key, transpose, effects and recording, the guide voice,
//! the song moved to Sing's output, the score card at the end, and everything put back when it closes. What a song's
//! singing is (the pitch, the score, the banner) is the shared session (karaoke/session.rs).

use super::*;
use crate::karaoke::mic::MicSettings;
use crate::karaoke::session::{self, Session, LANE_AFTER, LANE_BEFORE};
use radiance_core::karaoke::guide::GuideNote;
use radiance_core::karaoke::key::{Key, Scale};
use radiance_core::karaoke::voice::VoiceSettings;

/// How often Sing looks at the mic and the song.
const FRAME: Duration = Duration::from_millis(33);
const CANT_SPLIT: &str = "This song can't be split here right now (no internet for the splitter's first download). Try again when you're online.";
const SPLITTING: &str = "Splitting the song… Sing starts by itself when it's ready.";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SingStage {
    #[default]
    Closed,
    /// Headphones or Speakers? (the first time)
    Asking,
    /// The song must be split first.
    Unsplit,
    Splitting,
    Singing,
}

/// A song sung to its end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SingCard {
    pub title: String,
    pub score: u8,
    pub best: u8,
    pub new_best: bool,
}

/// The Sing page.
#[derive(Clone, Debug, Default)]
pub struct SingState {
    pub stage: SingStage,
    pub song: Option<Track>,
    /// A song is being sung now (false: the last one is over, and nothing plays).
    pub live: bool,
    /// Under Split and Sing: it's splitting, or why it can't.
    pub note: String,
    pub key_text: String,
    /// The key as heard (None: all notes, or not found yet).
    pub key: Option<Key>,
    pub semis: i8,
    pub banner: Option<session::Say>,
    pub recording: bool,
    /// The bar's: auto-tune, its strength and humanize, reverb, the mic's level.
    pub voice: VoiceSettings,
    /// The song's own singer, 0 to 1.
    pub guide_voice: f64,
    /// Your voice is heard through the app.
    pub hear_myself: bool,
    /// The last song's score, till it's closed (sing_card_seen).
    pub card: Option<SingCard>,
}

/// Sing's moving parts: the lane, your line, the meter (read as often as the app draws).
#[derive(Clone, Debug, Default)]
pub struct SingFrame {
    /// Where the song is (s).
    pub at: f64,
    pub playing: bool,
    /// The mic, 0 to 1.
    pub level: f32,
    pub score: u8,
    /// The guide's notes from LANE_BEFORE before now to LANE_AFTER after, as heard.
    pub lane: Vec<GuideNote>,
    /// Your voice in it: (song time, pitch).
    pub line: Vec<(f64, Option<f32>)>,
    /// The notes the lane shows, lowest and highest.
    pub low: f32,
    pub high: f32,
}

/// The engine's side of it.
#[derive(Default)]
pub(super) struct Singing {
    stage: Cell<SingStage>,
    session: RefCell<Option<Session>>,
    note: RefCell<String>,
    guide_voice: Cell<f64>,
    card: RefCell<Option<SingCard>>,
    /// The Vocals slider before Sing turned the singer down, and the output the song was moved to.
    vocals_before: Cell<Option<f64>>,
    output: RefCell<Option<String>>,
    /// The song whose stage (Unsplit, Splitting) this is.
    waiting: RefCell<Option<String>>,
    ticking: Cell<bool>,
    /// The mic running from the song that ended to the one that starts (the voice never stops between them).
    carry: RefCell<Option<session::Carry>>,
    said: Cell<Option<session::Say>>,
}

impl Controller {
    pub fn sing(&self) -> SingState {
        self.shared.view(|v| v.sing.clone())
    }

    pub fn sing_frame(&self) -> SingFrame {
        self.shared.view(|v| v.sing_frame.clone())
    }

    /// The bar's Sing button.
    pub fn sing_open(&self) {
        self.post(|e| e.sing_open());
    }

    /// Done Singing, or another page opened: the mic off, the song as it was.
    pub fn sing_close(&self) {
        self.post(|e| e.sing_close());
    }

    /// The first Sing's answer: headphones (true) or speakers.
    pub fn sing_listen_on(&self, headphones: bool) {
        self.post(move |e| e.sing_listen_on(headphones));
    }

    /// Split and Sing.
    pub fn sing_split(&self) {
        self.post(|e| e.sing_split());
    }

    /// The key picker (None: all notes).
    pub fn sing_pick_key(&self, key: Option<Key>) {
        self.post(move |e| e.sing_with(|s| s.pick_key(key)));
    }

    /// Up or down by `d` semitones.
    pub fn sing_transpose(&self, d: i8) {
        self.post(move |e| e.sing_with(|s| s.transpose_by(d)));
    }

    /// The bar's voice controls (the scale is the song's).
    pub fn sing_voice(&self, v: VoiceSettings) {
        self.post(move |e| {
            let mut m = e.settings.borrow().mic.clone();
            m.voice = VoiceSettings { scale: Scale::Chromatic, ..v };
            e.set_mic(m);
        });
    }

    /// The song's own singer, 0 to 1.
    pub fn sing_guide_voice(&self, gain: f64) {
        self.post(move |e| {
            if e.singing.vocals_before.get().is_some() {
                e.singing.guide_voice.set(gain.clamp(0.0, 1.0));
                e.set_part("vocals", gain);
                e.publish_sing();
            }
        });
    }

    /// The bar's Hear Myself.
    pub fn sing_hear_myself(&self, on: bool) {
        self.post(move |e| {
            let mut m = e.settings.borrow().mic.clone();
            m.hear_myself = on;
            e.set_mic(m);
        });
    }

    pub fn sing_record(&self, on: bool) {
        self.post(move |e| e.sing_record(on));
    }

    /// The banner's way out of a late output: the interface's own monitor instead of the app's.
    pub fn sing_use_monitor(&self) {
        self.post(|e| {
            let mut m = e.settings.borrow().mic.clone();
            m.hear_myself = false;
            e.set_mic(m);
            e.toast("Hear Myself is off: turn the interface's Direct Monitor on to hear your voice".into());
        });
    }

    /// The score card was closed.
    pub fn sing_card_seen(&self) {
        self.post(|e| {
            e.singing.card.replace(None);
            e.publish_sing();
        });
    }

    /// Microphone settings as kept (a snapshot: it never waits, and never falls back to the defaults).
    pub fn mic_settings(&self) -> MicSettings {
        self.shared.view(|v| v.mic.clone())
    }

    /// Microphone settings changed: kept, and a running Sing takes them at once.
    pub fn set_mic_settings(&self, m: MicSettings) {
        self.shared.view(|v| v.mic = m.clone());
        self.post(move |e| e.set_mic(m));
    }

    /// Five seconds of your own voice, as Sing would sound (waits for it: not on the window's thread).
    pub fn test_mic(&self) -> Result<(), String> {
        if self.sing().stage != SingStage::Closed {
            return Err("Sing has the mic now: you hear yourself already".into());
        }
        let m = crate::karaoke::mic::Mic::start(self.mic_settings(), Arc::new(|_| {}), None).map_err(|e| format!("The mic didn't start: {e}"))?;
        std::thread::sleep(Duration::from_secs(5));
        drop(m);
        Ok(())
    }

    /// Karaoke Recordings, newest first.
    pub fn sing_recordings(&self) -> Vec<crate::db::SingRecording> {
        crate::db::sing_recordings()
    }

    /// Moves a recording to the Trash (the Recycle Bin).
    pub fn delete_sing_recording(&self, file: &str) -> Result<(), String> {
        use gio::prelude::*;
        if !crate::db::sing_recordings().iter().any(|r| r.file == file) {
            return Err("it isn't one of the recordings".into());
        }
        gio::File::for_path(file).trash(gio::Cancellable::NONE).map_err(|e| e.to_string())?;
        crate::db::forget_sing_recording(file);
        Ok(())
    }
}

impl Engine {
    /// Screenshots (RADIANCE_SHOT_SING): Sing in a state, at a made-up moment.
    fn shot_sing(&self, state: &str) {
        let song = self.current.borrow().clone().unwrap_or_else(|| Track { source: Source::YouTube, id: "shot".into(), title: "Bituin sa Gabi".into(), artist: "Ana Reyes".into(), album: String::new(), seconds: 214, art: String::new(), format: String::new(), file: None, video: false, genres: None });
        self.singing.stage.set(match state {
            "asking" => SingStage::Asking,
            "unsplit" => SingStage::Unsplit,
            "splitting" => SingStage::Splitting,
            _ => SingStage::Singing,
        });
        if state == "splitting" {
            self.singing.note.replace(SPLITTING.into());
        }
        if self.singing.stage.get() == SingStage::Singing {
            let (s, lines) = session::sample(song.clone(), state);
            let at = s.last_at;
            self.singing.session.replace(Some(s));
            self.shared.view(|v| v.lyrics = LyricsState::Lines(lines));
            self.shared.tell(Change::Lyrics);
            self.sing_show(Some(at), false);
        }
        if state == "score" {
            self.singing.card.replace(Some(SingCard { title: song.title, score: 87, best: 87, new_best: true }));
        }
        self.publish_sing();
    }

    fn sing_open(self: &Rc<Self>) {
        if let Ok(state) = std::env::var("RADIANCE_SHOT_SING") {
            self.shot_sing(&state);
            return;
        }
        let Some(t) = self.current.borrow().clone() else {
            self.toast("Play a song first, then tap Sing".into());
            return;
        };
        if self.singing.stage.get() != SingStage::Closed {
            return;
        }
        if t.video {
            self.toast("Sing needs a song: switch this music video to its song first".into());
            return;
        }
        if self.restored.get() {
            self.toggle_play(); // last time's song, shown but not started
        }
        if self.settings.borrow().mic.headphones.is_none() {
            self.singing.stage.set(SingStage::Asking);
            self.publish_sing();
        } else {
            self.sing_begin(&t, true);
        }
        if !self.singing.ticking.replace(true) {
            let me = Rc::downgrade(self);
            glib::timeout_add_local(FRAME, move || {
                let Some(e) = me.upgrade() else { return glib::ControlFlow::Break };
                if e.singing.stage.get() == SingStage::Closed {
                    e.singing.ticking.set(false);
                    return glib::ControlFlow::Break;
                }
                e.sing_tick();
                glib::ControlFlow::Continue
            });
        }
    }

    fn sing_listen_on(self: &Rc<Self>, headphones: bool) {
        if self.singing.stage.get() != SingStage::Asking {
            return;
        }
        {
            let mut s = self.settings.borrow_mut();
            s.mic.headphones = Some(headphones);
            s.mic.hear_myself = headphones;
            settings::save(&s);
        }
        self.share_mic();
        match self.current.borrow().clone() {
            Some(t) => self.sing_begin(&t, true),
            None => self.sing_close(),
        }
    }

    /// Sing for `t`: split first if it must be, else its key and guide, the mic, the guide voice down.
    /// `auto`: a song not split yet is split by itself when it can be (a tap on Sing, or a song that plays);
    /// not for a song passed by while nothing plays.
    fn sing_begin(self: &Rc<Self>, t: &Track, auto: bool) {
        let Some(vocals) = split::ready_part(t, "vocals") else {
            self.singing.carry.replace(None);
            self.singing.waiting.replace(Some(t.key()));
            self.singing.note.replace(String::new());
            let mut busy = self.splitting(t);
            if !busy && auto {
                if self.can_split_two() {
                    self.split_by_hand(&t.key(), true);
                    busy = true;
                } else {
                    self.singing.note.replace(CANT_SPLIT.into());
                }
            }
            if busy {
                self.singing.note.replace(SPLITTING.into());
            }
            self.singing.stage.set(if busy { SingStage::Splitting } else { SingStage::Unsplit });
            self.publish_sing();
            return;
        };
        self.singing.waiting.replace(None);
        self.singing.stage.set(SingStage::Singing);
        let mut now = Session::new(t.clone());
        // the mic of the song before goes on, if its settings are the same (the key of the voice follows when found)
        if let Some(c) = self.singing.carry.take() {
            now.adopt(c, &self.settings.borrow().mic);
        }
        self.singing.session.replace(Some(now));
        // the guide voice starts off (the singer's part is yours); the next songs keep it where it's put
        if self.singing.vocals_before.get().is_none() {
            self.singing.vocals_before.set(Some(self.part_gains.borrow().get("vocals").copied().unwrap_or(1.0)));
            self.singing.guide_voice.set(0.0);
        }
        self.set_part("vocals", self.singing.guide_voice.get());
        self.publish_sing();
        let music = split::ready_part(t, "music").or_else(|| t.file.as_ref().map(std::path::PathBuf::from)).or_else(|| split::ready_part(t, "other"));
        let key = t.key();
        self.bg(
            move || {
                let found = match music {
                    Some(m) => crate::karaoke::prepare(&key, &m, &vocals),
                    None => Err("the song's music part isn't here".into()),
                };
                (key, found)
            },
            |e, (key, found)| {
                {
                    let mut now = e.singing.session.borrow_mut();
                    // (Sing closed, another song, or this one prepared already)
                    let Some(s) = now.as_mut().filter(|s| s.song.key() == key && !s.prepared) else { return };
                    s.prepared = true;
                    match found {
                        Ok(mut data) => {
                            if let Some(d) = s.data.take().filter(|d| d.fixed) {
                                (data.key, data.fixed) = (d.key, true); // picked while it was being found
                            }
                            s.ready(data);
                        }
                        Err(err) => {
                            crate::log::note(&format!("sing: no key or guide: {err}"));
                            if s.data.is_none() {
                                s.pick_key(None);
                            }
                        }
                    }
                }
                // a mic that goes on from the song before takes this song's key now; else it starts
                let going = {
                    let m = e.settings.borrow().mic.clone();
                    let mut now = e.singing.session.borrow_mut();
                    now.as_mut().filter(|s| s.has_mic()).map(|s| s.changed(&m)).is_some()
                };
                e.publish_sing();
                if !going {
                    e.sing_mic();
                }
            },
        );
    }

    /// (Re)starts the mic as Microphone settings say; the song goes over to the same output.
    fn sing_mic(self: &Rc<Self>) {
        let mut m = self.settings.borrow().mic.clone();
        let Some(n) = self.singing.session.borrow_mut().as_mut().map(|s| {
            m.voice = s.voice(&m);
            s.starting()
        }) else {
            return;
        };
        self.bg(
            move || session::start_mic(m),
            move |e, started| {
                let out = started.output.clone();
                let m = e.settings.borrow().mic.clone();
                let ours = e.singing.session.borrow_mut().as_mut().is_some_and(|s| s.started(n, started, &m));
                if ours {
                    e.sing_output(out);
                    e.publish_sing();
                }
            },
        );
    }

    /// The song on `out` (None: where it always plays), from where it is, if it isn't yet.
    fn sing_output(&self, out: Option<String>) {
        if *self.singing.output.borrow() == out {
            return;
        }
        self.singing.output.replace(out.clone());
        crate::player::set_sing_output(out);
        let Some(t) = self.current.borrow().clone() else { return };
        let at = self.player.borrow().as_ref().filter(|p| p.playing() && p.is_stems()).map(|p| p.position().unwrap_or(0.0));
        if let Some(at) = at {
            self.play_parts(&t, at, true);
        }
    }

    /// Something of the song's singing changed by the bar: the mic takes it, the page shows it.
    fn sing_with(&self, f: impl FnOnce(&mut Session)) {
        let m = self.settings.borrow().mic.clone();
        if let Some(s) = self.singing.session.borrow_mut().as_mut() {
            f(s);
            s.changed(&m);
        }
        self.publish_sing();
    }

    /// The apps' snapshot of Microphone settings follows the kept ones.
    fn share_mic(&self) {
        let m = self.settings.borrow().mic.clone();
        self.shared.view(|v| v.mic = m);
    }

    fn set_mic(self: &Rc<Self>, m: MicSettings) {
        let device = {
            let mut s = self.settings.borrow_mut();
            let device = (&s.mic.input, s.mic.channel, &s.mic.output) != (&m.input, m.channel, &m.output);
            s.mic = m;
            settings::save(&s);
            device
        };
        self.share_mic();
        // (a session still finding its key starts its mic when it's found)
        let going = self.singing.session.borrow().as_ref().is_some_and(|s| s.mic_asked());
        if device && going {
            self.sing_mic();
        } else {
            self.sing_with(|_| {});
        }
    }

    fn sing_record(&self, on: bool) {
        let done = self.singing.session.borrow_mut().as_mut().map(|s| match on {
            true if s.recording() => Ok(None),
            true => s.record().map(|()| None),
            false => Ok(s.stop_recording()),
        });
        match done {
            Some(Ok(file)) => self.recording_kept(file),
            Some(Err(e)) => self.toast(format!("Recording couldn't start: {e}")),
            None => {}
        }
        self.publish_sing();
    }

    fn recording_kept(&self, done: Option<Result<std::path::PathBuf, String>>) {
        match done {
            Some(Ok(file)) => {
                if let Some(name) = file.file_name() {
                    self.toast(format!("Recording kept: {}", name.to_string_lossy()));
                }
            }
            Some(Err(e)) => self.toast(format!("The recording failed: {e}")),
            None => {}
        }
    }

    fn sing_split(self: &Rc<Self>) {
        let Some(t) = self.current.borrow().clone().filter(|_| self.singing.stage.get() == SingStage::Unsplit) else { return };
        if self.can_split_two() {
            self.split_by_hand(&t.key(), true);
            self.singing.note.replace(SPLITTING.into());
            self.singing.stage.set(SingStage::Splitting);
        } else {
            self.singing.note.replace(CANT_SPLIT.into());
        }
        self.publish_sing();
    }

    pub(super) fn sing_close(self: &Rc<Self>) {
        self.sing_stop(false);
        self.singing.stage.set(SingStage::Closed);
        self.singing.waiting.replace(None);
        if let Some(vocals) = self.singing.vocals_before.take() {
            self.set_part("vocals", vocals);
            self.sing_output(None);
        }
        self.publish_sing();
    }

    /// Ends this song's singing: a recording stops (and the mic, unless `keep_mic`: the next song's Sing takes
    /// it over); sung to its end, it gets its score card.
    fn sing_stop(&self, keep_mic: bool) {
        let Some(mut s) = self.singing.session.borrow_mut().take() else {
            if !keep_mic {
                self.singing.carry.replace(None);
            }
            return;
        };
        self.recording_kept(s.stop_recording());
        self.singing.carry.replace(if keep_mic { s.take_mic() } else { None });
        if s.sang && s.sung_through() {
            let (score, best, new_best) = session::scored(&s.song.key(), s.score());
            self.singing.card.replace(Some(SingCard { title: s.song.title.clone(), score, best, new_best }));
        }
    }

    /// While Sing is open: the mic's news, the song moving on or ending, a split that's landed.
    fn sing_tick(self: &Rc<Self>) {
        let (playing, at, length) = {
            let p = self.player.borrow();
            p.as_ref().map(|p| (p.playing(), p.position(), p.duration())).unwrap_or_default()
        };
        let cur = self.current.borrow().clone();
        let singing = self.singing.session.borrow().as_ref().map(|s| (s.song.key(), s.last_at, at.is_some_and(|at| s.started_over(at))));
        match (singing, self.singing.stage.get()) {
            (_, SingStage::Closed | SingStage::Asking) => {}
            (Some((key, last, over)), _) => {
                let moved = cur.as_ref().is_some_and(|c| c.key() != key);
                // the end: nothing plays any more (no place, or at its length)
                let ended = !playing && last > 0.0 && at.is_none_or(|at| length.is_some_and(|l| at >= l - 0.5));
                if moved || over || ended || cur.is_none() {
                    let next = cur.filter(|t| !t.video && (moved || over));
                    self.sing_stop(next.is_some());
                    if let Some(t) = next {
                        self.sing_begin(&t, playing);
                    }
                    self.publish_sing();
                } else if let Some(at) = at {
                    let m = self.settings.borrow().mic.clone();
                    if let Some(s) = self.singing.session.borrow_mut().as_mut() {
                        s.tick(at, &m);
                    }
                }
            }
            // the song is over: the next one played is sung
            (None, SingStage::Singing) => {
                if let Some(t) = cur.filter(|t| playing && !t.video) {
                    self.sing_begin(&t, true);
                }
            }
            // not split yet: another song came, or its parts landed
            (None, stage) => {
                let Some(t) = cur.filter(|t| !t.video) else { return };
                let same = self.singing.waiting.borrow().as_deref() == Some(t.key().as_str());
                if !same || split::ready_part(&t, "vocals").is_some() {
                    self.sing_begin(&t, playing);
                } else if stage == SingStage::Splitting && !self.splitting(&t) {
                    self.singing.note.replace("The song couldn't be split. Try again.".into());
                    self.singing.stage.set(SingStage::Unsplit);
                    self.publish_sing();
                }
            }
        }
        self.sing_show(at, playing);
        let say = self.singing.session.borrow().as_ref().and_then(|s| s.say());
        if self.singing.said.replace(say) != say {
            self.publish_sing();
        }
    }

    /// The lane and the meter for the app to draw.
    fn sing_show(&self, at: Option<f64>, playing: bool) {
        let frame = self.singing.session.borrow().as_ref().map(|s| {
            let at = at.unwrap_or(s.last_at);
            let (from, to) = (at - LANE_BEFORE, at + LANE_AFTER);
            let lane = s.lane(from, to);
            let (low, high) = session::lane_range(&lane);
            SingFrame { at, playing, level: session::level(), score: s.score(), line: s.line(from, to), lane, low, high }
        });
        self.shared.view(|v| v.sing_frame = frame.unwrap_or_default());
    }

    fn publish_sing(&self) {
        let s = &self.singing;
        let mut state = SingState {
            stage: s.stage.get(),
            song: self.current.borrow().clone(),
            note: s.note.borrow().clone(),
            voice: self.settings.borrow().mic.voice,
            guide_voice: s.guide_voice.get(),
            hear_myself: self.settings.borrow().mic.hear_myself,
            card: s.card.borrow().clone(),
            ..Default::default()
        };
        if let Some(x) = s.session.borrow().as_ref() {
            state.song = Some(x.song.clone());
            state.live = true;
            state.key_text = x.key_text();
            state.key = x.key();
            state.semis = x.semis;
            state.banner = x.say();
            state.recording = x.recording();
        }
        let closed = state.stage == SingStage::Closed;
        self.shared.view(|v| {
            v.sing = state;
            if closed {
                v.sing_frame = SingFrame::default();
            }
        });
        self.shared.tell(Change::Sing);
    }
}

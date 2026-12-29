//! `site` through wasm-bindgen, plus the split queue and the effects for the page's audio thread.

use radiance_core::fx::{Fx, Sound};
use radiance_core::karaoke::howl::HowlState;
use radiance_core::karaoke::key::{Key, Scale, NOTE_NAMES};
use radiance_core::karaoke::pitch::hz_to_midi;
use radiance_core::karaoke::session::recording_name;
use radiance_core::karaoke::transpose::{Shifter, LATENCY};
use radiance_core::karaoke::voice::{VoiceChain, VoiceSettings};
use radiance_core::split_queue::SplitQueue;
use radiance_core::{mix, queue, track};
use wasm_bindgen::prelude::*;

use crate::site::{self, SiteLibrary, SiteQueue};
use crate::{flac, lyrics, sing};

#[wasm_bindgen(js_name = WebSiteQueue)]
#[derive(Default)]
pub struct WebSiteQueue(SiteQueue);

#[wasm_bindgen(js_class = WebSiteQueue)]
impl WebSiteQueue {
    #[wasm_bindgen(constructor)]
    pub fn new() -> WebSiteQueue {
        WebSiteQueue::default()
    }
    #[wasm_bindgen(js_name = fromJson)]
    pub fn from_json(text: &str, have: Vec<String>) -> WebSiteQueue {
        WebSiteQueue(SiteQueue::from_json(text, &have))
    }
    #[wasm_bindgen(js_name = playList)]
    pub fn play_list(&mut self, ids: Vec<String>, i: usize, counts: &str, seed: f64) {
        self.0.play_list(&ids, i, counts, seed as u64);
    }
    #[wasm_bindgen(js_name = setShuffle)]
    pub fn set_shuffle(&mut self, on: bool, counts: &str, seed: f64) {
        self.0.set_shuffle(on, counts, seed as u64);
    }
    #[wasm_bindgen(js_name = insertNext)]
    pub fn insert_next(&mut self, id: &str) {
        self.0.insert_next(id);
    }
    pub fn push(&mut self, id: &str) {
        self.0.push(id);
    }
    pub fn remove(&mut self, i: usize) -> String {
        self.0.remove(i)
    }
    pub fn forget(&mut self, id: &str) -> String {
        self.0.forget(id)
    }
    #[wasm_bindgen(js_name = moveItem)]
    pub fn move_item(&mut self, from: usize, to: usize, playing: bool) -> bool {
        self.0.move_item(from, to, playing)
    }
    pub fn skip(&mut self, by: i32, at: f64) -> String {
        self.0.skip(by, at).into()
    }
    #[wasm_bindgen(js_name = setIndex)]
    pub fn set_index(&mut self, i: usize) {
        self.0.set_index(i);
    }
    pub fn current(&self) -> Option<String> {
        self.0.current()
    }
    pub fn next(&self) -> Option<String> {
        self.0.next()
    }
    #[wasm_bindgen(js_name = canNext)]
    pub fn can_next(&self) -> bool {
        self.0.can_next()
    }
    pub fn ids(&self) -> Vec<String> {
        self.0.ids()
    }
    pub fn index(&self) -> usize {
        self.0.index()
    }
    pub fn shuffle(&self) -> bool {
        self.0.shuffle()
    }
    pub fn repeat(&self) -> String {
        self.0.repeat().into()
    }
    #[wasm_bindgen(js_name = cycleRepeat)]
    pub fn cycle_repeat(&mut self) -> String {
        self.0.cycle_repeat().into()
    }
    #[wasm_bindgen(js_name = toJson)]
    pub fn to_json(&self) -> String {
        self.0.to_json()
    }
}

#[wasm_bindgen(js_name = WebLibrary)]
#[derive(Default)]
pub struct WebLibrary(SiteLibrary);

#[wasm_bindgen(js_class = WebLibrary)]
impl WebLibrary {
    #[wasm_bindgen(constructor)]
    pub fn new() -> WebLibrary {
        WebLibrary::default()
    }
    pub fn set(&mut self, tracks: &str) -> String {
        self.0.set(tracks)
    }
    pub fn search(&self, ids: Vec<String>, q: &str) -> Vec<String> {
        self.0.search(&ids, q)
    }
    pub fn az(&self, ids: Vec<String>) -> Vec<String> {
        self.0.az(&ids)
    }
    pub fn letters(&self, ids: Vec<String>) -> String {
        self.0.letters(&ids)
    }
    pub fn groups(&self, ids: Vec<String>, kind: &str) -> String {
        self.0.groups(&ids, kind)
    }
    pub fn suggest(&self, liked: Vec<String>, typed: &str) -> Vec<String> {
        self.0.suggest(&liked, typed)
    }
    pub fn menu(&self, id: &str, place: &str, liked: bool, playlists: &str, parts: usize, busy: bool) -> String {
        self.0.menu(id, place, liked, playlists, parts, busy)
    }
}

#[wasm_bindgen(js_name = wordsJson)]
pub fn words_json() -> String {
    site::words_json()
}

#[wasm_bindgen]
pub fn say(name: &str, text: &str, n: f64, m: f64) -> String {
    site::say(name, text, n, m)
}

#[wasm_bindgen(js_name = shuffleIds)]
pub fn shuffle_ids(ids: Vec<String>, counts: &str, seed: f64) -> Vec<String> {
    site::shuffle_ids(&ids, counts, seed as u64)
}

#[wasm_bindgen(js_name = mixIds)]
pub fn mix_ids(liked: Vec<String>, history: Vec<String>, counts: &str) -> Vec<String> {
    site::mix_ids(&liked, &history, counts)
}

#[wasm_bindgen(js_name = isEarlySkip)]
pub fn is_early_skip(at: f64, length: f64) -> bool {
    queue::is_early_skip(at, length)
}

/// A, B … Z or #: the letter a title files under.
#[wasm_bindgen(js_name = letterOf)]
pub fn letter_of(title: &str) -> String {
    track::letter_of(title).to_string()
}

/// The voice the buttons show (core's shown_voice): `[shown, splitting for or ""]`.
#[wasm_bindgen(js_name = shownVoice)]
pub fn shown_voice(wanted: &str, ready: bool, splitting: bool) -> Vec<String> {
    let v = match wanted {
        "novocals" => mix::Voice::NoVocals,
        "vocals" => mix::Voice::VocalsOnly,
        _ => mix::Voice::Song,
    };
    let name = |v: mix::Voice| match v {
        mix::Voice::NoVocals => "novocals",
        mix::Voice::VocalsOnly => "vocals",
        _ => "song",
    };
    let (shown, waiting) = mix::shown_voice(v, ready, splitting);
    vec![name(shown).into(), waiting.map_or(String::new(), |v| v.label().into())]
}

#[wasm_bindgen(js_name = meterValue)]
pub fn meter_value(power: f64) -> f64 {
    mix::meter(power)
}

#[wasm_bindgen(js_name = meterTip)]
pub fn meter_tip(name: &str, power: Option<f64>) -> String {
    mix::meter_tip(name, power)
}

/// Core's split queue over ids: one split at a time, the song asked for now first.
#[wasm_bindgen(js_name = WebSplitQueue)]
#[derive(Default)]
pub struct WebSplitQueue(SplitQueue);

fn song(id: &str) -> track::Track {
    track::Track { source: track::Source::Archive, id: id.into(), title: String::new(), artist: String::new(), album: String::new(), seconds: 0, art: String::new(), format: String::new(), file: None, video: false, genres: None }
}

#[wasm_bindgen(js_class = WebSplitQueue)]
impl WebSplitQueue {
    #[wasm_bindgen(constructor)]
    pub fn new() -> WebSplitQueue {
        WebSplitQueue::default()
    }
    pub fn ask(&mut self, id: &str, first: bool) -> bool {
        self.0.ask(song(id), first)
    }
    #[wasm_bindgen(js_name = takeNext)]
    pub fn take_next(&mut self) -> Option<String> {
        self.0.take_next().map(|t| t.id)
    }
    pub fn finish(&mut self) {
        self.0.finish();
    }
    pub fn place(&self, id: &str) -> Option<usize> {
        self.0.place(&song(id).key())
    }
    pub fn drop(&mut self, id: &str) {
        self.0.drop_key(&song(id).key());
    }
    pub fn now(&self) -> Option<String> {
        self.0.now().map(|t| t.id.clone())
    }
    pub fn waiting(&self) -> Vec<String> {
        self.0.waiting().iter().map(|t| t.id.clone()).collect()
    }
}

/// Low cut, high cut and reverb on stereo blocks the worklet writes at `ptr`.
#[wasm_bindgen(js_name = WebFx)]
pub struct WebFx {
    fx: Fx,
    sound: Sound,
    buf: Vec<f32>,
    /// Sing's transpose: a shifter a channel.
    shifters: [Shifter; 2],
    semis: i8,
}

#[wasm_bindgen(js_class = WebFx)]
impl WebFx {
    #[wasm_bindgen(constructor)]
    pub fn new(rate: u32, block: usize) -> WebFx {
        WebFx { fx: Fx::new(rate, 2), sound: Sound::OFF, buf: vec![0.0; 2 * block], shifters: [Shifter::new(rate), Shifter::new(rate)], semis: 0 }
    }
    pub fn set(&mut self, low_cut: f64, high_cut: f64, reverb: f64) {
        self.sound = Sound { low_cut, high_cut, reverb };
    }
    pub fn ptr(&mut self) -> u32 {
        self.buf.as_mut_ptr() as u32
    }
    /// Sing's transpose, −6…+6 semitones (0: the song as it is).
    pub fn transpose(&mut self, semis: i8) {
        self.semis = semis.clamp(-6, 6);
    }
    pub fn process(&mut self) {
        for (c, shifter) in self.shifters.iter_mut().enumerate() {
            if self.semis == 0 && shifter.semis() == 0 {
                continue;
            }
            let mut x: Vec<f32> = self.buf.iter().skip(c).step_by(2).copied().collect();
            shifter.process(&mut x, self.semis);
            for (o, v) in self.buf.iter_mut().skip(c).step_by(2).zip(x) {
                *o = v;
            }
        }
        self.fx.process(&mut self.buf, self.sound);
    }
}

// --- lyrics ------------------------------------------------------------------------------------

#[wasm_bindgen(js_name = lyricsRows)]
pub fn lyrics_rows(text: &str) -> String {
    lyrics::editor_rows(text)
}

#[wasm_bindgen(js_name = lyricsSave)]
pub fn lyrics_save(rows: &str, track: &str) -> String {
    lyrics::save_rows(rows, track)
}

// --- Sing --------------------------------------------------------------------------------------

/// The key's name, as the key picker and its button say it.
#[wasm_bindgen(js_name = noteNames)]
pub fn note_names() -> Vec<String> {
    NOTE_NAMES.iter().map(|n| n.to_string()).collect()
}

#[wasm_bindgen(js_name = singPrepare)]
pub fn sing_prepare(music: &[f32], vocals: &[f32], rate: u32) -> String {
    sing::prepare(music, vocals, rate)
}

#[wasm_bindgen(js_name = singSay)]
pub fn sing_say(howl: bool, no_mic: bool, lost: bool, late: bool) -> String {
    sing::say(howl, no_mic, lost, late).into()
}

#[wasm_bindgen(js_name = recordingName)]
pub fn name_recording(artist: &str, title: &str, stamp: &str) -> String {
    recording_name(artist, title, stamp)
}

#[wasm_bindgen(js_name = flacEncode)]
pub fn flac_encode(pcm: &[i16], rate: u32) -> Vec<u8> {
    flac::encode(pcm, rate)
}

/// The shifter's delay while the song is transposed (seconds).
#[wasm_bindgen(js_name = transposeDelay)]
pub fn transpose_delay(rate: u32) -> f64 {
    LATENCY as f64 / rate as f64
}

#[wasm_bindgen(js_name = WebSung)]
#[derive(Default)]
pub struct WebSung(sing::Sung);

#[wasm_bindgen(js_class = WebSung)]
impl WebSung {
    #[wasm_bindgen(constructor)]
    pub fn new() -> WebSung {
        WebSung::default()
    }
    pub fn ready(&mut self, guide: &str, root: u8, minor: bool) {
        self.0.ready(guide, root, minor);
    }
    #[wasm_bindgen(js_name = keyText)]
    pub fn key_text(&self) -> String {
        self.0.key_text()
    }
    /// `[root, minor]` as heard, or empty: all notes (or not found yet).
    pub fn key(&self) -> Vec<i32> {
        self.0.key().map_or(vec![], |k| vec![k.root as i32, k.minor as i32])
    }
    /// Answers the song's own key to keep (`[root, minor]`), or empty.
    #[wasm_bindgen(js_name = pickKey)]
    pub fn pick_key(&mut self, root: i32, minor: bool) -> Vec<i32> {
        self.0.pick_key(root, minor).map_or(vec![], |k| vec![k.root as i32, k.minor as i32])
    }
    #[wasm_bindgen(js_name = transposeBy)]
    pub fn transpose_by(&mut self, d: i8) -> i8 {
        self.0.transpose_by(d)
    }
    /// `midi`: NaN when nothing clear.
    pub fn heard(&mut self, t: f64, midi: f32) {
        self.0.heard(t, (!midi.is_nan()).then_some(midi));
    }
    pub fn tick(&mut self, at: f64) {
        self.0.tick(at);
    }
    pub fn score(&self) -> u8 {
        self.0.score()
    }
    pub fn sang(&self) -> bool {
        self.0.sang
    }
    #[wasm_bindgen(js_name = lastAt)]
    pub fn last_at(&self) -> f64 {
        self.0.last_at
    }
    #[wasm_bindgen(js_name = sungThrough)]
    pub fn sung_through(&self) -> bool {
        self.0.sung_through()
    }
    #[wasm_bindgen(js_name = startedOver)]
    pub fn started_over(&self, at: f64) -> bool {
        self.0.started_over(at)
    }
    pub fn lane(&self, from: f64, to: f64) -> String {
        self.0.lane(from, to)
    }
}

/// Sing's voice chain on blocks the worklet writes at `ptr` (mono).
#[wasm_bindgen(js_name = WebVoice)]
pub struct WebVoice {
    chain: VoiceChain,
    settings: VoiceSettings,
    buf: Vec<f32>,
    rate: u32,
}

#[wasm_bindgen(js_class = WebVoice)]
impl WebVoice {
    #[wasm_bindgen(constructor)]
    pub fn new(rate: u32, block: usize) -> WebVoice {
        WebVoice { chain: VoiceChain::new(rate), settings: VoiceSettings::default(), buf: vec![0.0; block], rate }
    }
    /// `root` below 0: all notes.
    #[allow(clippy::too_many_arguments)]
    pub fn set(&mut self, tune_on: bool, strength: f32, humanize: f32, reverb: f32, gain_db: f32, root: i32, minor: bool) {
        let scale = if root < 0 { Scale::Chromatic } else { Scale::Key(Key { root: (root % 12) as u8, minor }) };
        self.settings = VoiceSettings { tune_on, scale, strength, humanize, reverb, gain_db };
    }
    pub fn ptr(&mut self) -> u32 {
        self.buf.as_mut_ptr() as u32
    }
    /// The block, in place; the singer's pitch (MIDI; NaN: nothing clear).
    pub fn process(&mut self) -> f32 {
        self.chain.process(&mut self.buf, &self.settings).map_or(f32::NAN, |p| hz_to_midi(p.hz))
    }
    /// The howl guard is at work.
    pub fn howling(&self) -> bool {
        self.chain.howl() != HowlState::Quiet
    }
    /// The chain's own delay (seconds) with auto-tune on or off.
    pub fn delay(&self) -> f64 {
        if self.settings.tune_on { self.chain.latency_samples() as f64 / self.rate as f64 } else { 0.0 }
    }
}

/// The take, mixed in the audio thread.
#[wasm_bindgen(js_name = WebTake)]
pub struct WebTake(sing::Take);

#[wasm_bindgen(js_class = WebTake)]
impl WebTake {
    #[wasm_bindgen(constructor)]
    pub fn new(delay_frames: usize) -> WebTake {
        WebTake(sing::Take::new(delay_frames))
    }
    pub fn push(&mut self, song: &[f32], voice: &[f32]) {
        self.0.push(song, voice);
    }
    pub fn drain(&mut self) -> Vec<i16> {
        self.0.drain()
    }
    pub fn finish(&mut self) -> Vec<i16> {
        self.0.finish()
    }
}

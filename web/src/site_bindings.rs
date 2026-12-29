//! `site` through wasm-bindgen, plus the split queue and the effects for the page's audio thread.

use radiance_core::fx::{Fx, Sound};
use radiance_core::split_queue::SplitQueue;
use radiance_core::{mix, queue, track};
use wasm_bindgen::prelude::*;

use crate::site::{self, SiteLibrary, SiteQueue};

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
}

#[wasm_bindgen(js_class = WebFx)]
impl WebFx {
    #[wasm_bindgen(constructor)]
    pub fn new(rate: u32, block: usize) -> WebFx {
        WebFx { fx: Fx::new(rate, 2), sound: Sound::OFF, buf: vec![0.0; 2 * block] }
    }
    pub fn set(&mut self, low_cut: f64, high_cut: f64, reverb: f64) {
        self.sound = Sound { low_cut, high_cut, reverb };
    }
    pub fn ptr(&mut self) -> u32 {
        self.buf.as_mut_ptr() as u32
    }
    pub fn process(&mut self) {
        self.fx.process(&mut self.buf, self.sound);
    }
}

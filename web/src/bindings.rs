//! What the page's scripts call: the decoder, mixer, lyrics, queue and sliders, through wasm-bindgen.
//! Only built for the browser (`wasm32`); the logic they wrap is tested natively.

use js_sys::{Array, Float32Array, Float64Array};
use radiance_core::mix::{mix_parts, Sliders, Voice};
use wasm_bindgen::prelude::*;

use crate::decode::{Fill, PartDecoder};
use crate::lyrics::{lyrics_from, LitLyrics};
use crate::mixer::Mixer;
use crate::queue::PageQueue;
use crate::source::{ByteSource, ReadError};

#[wasm_bindgen]
extern "C" {
    /// `{ len(): number, read(at: number, into: Uint8Array): number }`: `read` returns how many
    /// bytes it put in `into`, -1 to retry later (the network is away), -2 when the part is gone.
    pub type JsSource;
    #[wasm_bindgen(method, catch)]
    fn len(this: &JsSource) -> Result<f64, JsValue>;
    #[wasm_bindgen(method, catch)]
    fn read(this: &JsSource, at: f64, into: &mut [u8]) -> Result<f64, JsValue>;
}

struct JsBytes(JsSource);

// symphonia wants `Send + Sync` of a byte source. Without the `atomics` feature, wasm32 has exactly
// one thread, so the JS object can never be touched from another one: this is sound there, and
// the cfg makes any threaded wasm build fail to compile instead of becoming unsound.
#[cfg(all(target_arch = "wasm32", not(target_feature = "atomics")))]
unsafe impl Send for JsBytes {}
#[cfg(all(target_arch = "wasm32", not(target_feature = "atomics")))]
unsafe impl Sync for JsBytes {}

impl ByteSource for JsBytes {
    /// A `len` that throws, or answers with no number, is a part of no bytes.
    fn len(&self) -> u64 {
        match self.0.len() {
            Ok(n) if n.is_finite() && n > 0.0 => n as u64,
            _ => 0,
        }
    }
    fn read_at(&mut self, at: u64, into: &mut [u8]) -> Result<usize, ReadError> {
        // a throw, or anything but a whole number from -2 up to the buffer's size, is "gone":
        // never a silent end of file
        let n = self.0.read(at as f64, into).map_err(|_| ReadError::Gone)?;
        if !n.is_finite() || n.fract() != 0.0 || n < -2.0 || n > into.len() as f64 {
            Err(ReadError::Gone)
        } else if n == -1.0 {
            Err(ReadError::Retry)
        } else if n < 0.0 {
            Err(ReadError::Gone)
        } else {
            Ok(n as usize)
        }
    }
}

fn err(e: String) -> JsError {
    JsError::new(&e)
}

#[wasm_bindgen(js_name = WebDecoder)]
pub struct WebDecoder(PartDecoder);

#[wasm_bindgen(js_class = WebDecoder)]
impl WebDecoder {
    /// `hint` is the part's extension ("flac", "ogg", "m4a"); it defaults to none.
    #[wasm_bindgen(constructor)]
    pub fn new(source: JsSource, hint: Option<String>) -> Result<WebDecoder, JsError> {
        PartDecoder::open(Box::new(JsBytes(source)), hint.as_deref().unwrap_or("")).map(WebDecoder).map_err(err)
    }

    /// A `Float32Array` of interleaved stereo (at most `frames` frames), "end" or "wait".
    pub fn fill(&mut self, frames: usize) -> JsValue {
        let mut out = Vec::new();
        match self.0.fill(&mut out, frames) {
            Fill::Got(_) => Float32Array::from(&out[..]).into(),
            Fill::End => JsValue::from_str("end"),
            Fill::Wait => JsValue::from_str("wait"),
        }
    }

    pub fn seek(&mut self, secs: f64) -> Result<(), JsError> {
        self.0.seek(secs).map_err(err)
    }

    /// The part's own sample rate, before any resampling to 44 100 Hz.
    #[wasm_bindgen(js_name = sourceHz)]
    pub fn source_hz(&self) -> u32 {
        self.0.source_hz()
    }

    /// Seconds, or NaN when the part doesn't say.
    pub fn duration(&self) -> f64 {
        self.0.duration().unwrap_or(f64::NAN)
    }
}

/// The most parts a mix has (six).
const MAX_PARTS: usize = 8;

/// The mixer works in place in wasm memory: JS writes each part's block (interleaved stereo, at
/// `inputPtr(i)`), calls `process(frames)`, and reads the mix at `outPtr()`, through
/// `new Float32Array(memory.buffer, ptr, frames * 2)` (made again if `memory.buffer` changes).
/// Nothing is allocated per block.
#[wasm_bindgen(js_name = WebMixer)]
pub struct WebMixer {
    mixer: Mixer,
    block: usize,
    inputs: Vec<Vec<f32>>,
    out: Vec<f32>,
}

#[wasm_bindgen(js_class = WebMixer)]
impl WebMixer {
    /// `block` is the most frames one `process` takes (128 for an AudioWorklet).
    #[wasm_bindgen(constructor)]
    pub fn new(parts: Vec<String>, rate: u32, block: u32) -> WebMixer {
        let mut parts = parts;
        parts.truncate(MAX_PARTS);
        let block = (block as usize).max(1);
        WebMixer { inputs: vec![vec![0.0; block * 2]; parts.len()], out: vec![0.0; block * 2], block, mixer: Mixer::new(parts, rate) }
    }

    #[wasm_bindgen(js_name = setGains)]
    pub fn set_gains(&mut self, gains: Float64Array) {
        self.mixer.set_gains(&gains.to_vec());
    }

    /// Where part `i`'s block goes in wasm memory.
    #[wasm_bindgen(js_name = inputPtr)]
    pub fn input_ptr(&self, i: usize) -> u32 {
        self.inputs.get(i).map_or(0, |v| v.as_ptr() as u32)
    }

    /// Where the mix comes out.
    #[wasm_bindgen(js_name = outPtr)]
    pub fn out_ptr(&self) -> u32 {
        self.out.as_ptr() as u32
    }

    /// Mixes `frames` frames (at most `block`) of the parts' blocks into the out block.
    pub fn process(&mut self, frames: u32) {
        let n = (frames as usize).min(self.block) * 2;
        let mut views: [&[f32]; MAX_PARTS] = [&[]; MAX_PARTS];
        for (v, input) in views.iter_mut().zip(&self.inputs) {
            *v = &input[..n];
        }
        self.mixer.process(&views[..self.inputs.len()], &mut self.out[..n]);
    }

    pub fn seeked(&mut self) {
        self.mixer.seeked();
    }
}

/// The wasm memory the pointers point into.
#[wasm_bindgen(js_name = wasmMemory)]
pub fn wasm_memory() -> JsValue {
    wasm_bindgen::memory()
}

#[wasm_bindgen(js_name = WebLyrics)]
pub struct WebLyrics(LitLyrics);

#[wasm_bindgen(js_class = WebLyrics)]
impl WebLyrics {
    /// `kind` is "yaml" (a Lyricsfile), "lrc", or "auto".
    #[wasm_bindgen(constructor)]
    pub fn new(text: &str, kind: &str) -> WebLyrics {
        WebLyrics(LitLyrics::new(lyrics_from(text, kind)))
    }

    /// `[[text, start], ...]`
    pub fn lines(&self) -> Array {
        self.0.lines().into_iter().map(|(t, s)| Array::of2(&JsValue::from_str(&t), &JsValue::from_f64(s))).collect()
    }

    /// Who sings each line where the voice changes (else undefined).
    pub fn heads(&self) -> Array {
        self.0.heads().into_iter().map(|h| h.map_or(JsValue::UNDEFINED, |h| JsValue::from_str(&h))).collect()
    }

    /// Plain lyrics (no times), if that is what there is.
    pub fn plain(&self) -> Option<String> {
        self.0.plain().map(str::to_string)
    }

    /// `[[line, characters sung], ...]` at `at` seconds.
    pub fn lit(&self, at: f64) -> Array {
        self.0.lit(at).into_iter().map(|(l, c)| Array::of2(&JsValue::from_f64(l as f64), &JsValue::from_f64(c as f64))).collect()
    }
}

#[wasm_bindgen(js_name = WebQueue)]
pub struct WebQueue(PageQueue);

#[wasm_bindgen(js_class = WebQueue)]
impl WebQueue {
    #[wasm_bindgen(constructor)]
    pub fn new() -> WebQueue {
        WebQueue(PageQueue::new())
    }

    pub fn set(&mut self, list_json: &str, index: usize) {
        self.0.set(list_json, index);
    }

    #[wasm_bindgen(js_name = insertNext)]
    pub fn insert_next(&mut self, song_json: &str) {
        self.0.insert_next(song_json);
    }

    pub fn push(&mut self, song_json: &str) {
        self.0.push(song_json);
    }

    /// `{ play: string | null, stop: boolean }`
    pub fn remove(&mut self, i: usize) -> JsValue {
        let r = self.0.remove(i);
        let o = js_sys::Object::new();
        let play = r.play.map(|p| JsValue::from_str(&p)).unwrap_or(JsValue::NULL);
        let _ = js_sys::Reflect::set(&o, &JsValue::from_str("play"), &play);
        let _ = js_sys::Reflect::set(&o, &JsValue::from_str("stop"), &JsValue::from_bool(r.stop));
        o.into()
    }

    #[wasm_bindgen(js_name = moveItem)]
    pub fn move_item(&mut self, from: usize, to: usize) -> bool {
        self.0.move_item(from, to)
    }

    /// The id to play, or undefined when there is none.
    pub fn skip(&mut self, by: i32, at: f64) -> Option<String> {
        self.0.skip(by, at)
    }

    #[wasm_bindgen(js_name = setShuffle)]
    pub fn set_shuffle(&mut self, on: bool, seed: f64) {
        self.0.set_shuffle(on, seed as u64);
    }

    #[wasm_bindgen(js_name = cycleRepeat)]
    pub fn cycle_repeat(&mut self) -> String {
        self.0.cycle_repeat()
    }

    pub fn ids(&self) -> Vec<String> {
        self.0.ids()
    }

    pub fn index(&self) -> usize {
        self.0.index()
    }

    #[wasm_bindgen(js_name = toJson)]
    pub fn to_json(&self) -> String {
        self.0.to_json()
    }

    #[wasm_bindgen(js_name = fromJson)]
    pub fn from_json(text: &str) -> WebQueue {
        WebQueue(PageQueue::from_json(text))
    }
}

impl Default for WebQueue {
    fn default() -> Self {
        Self::new()
    }
}

#[wasm_bindgen(js_name = WebSliders)]
pub struct WebSliders(Sliders);

#[wasm_bindgen(js_class = WebSliders)]
impl WebSliders {
    #[wasm_bindgen(constructor)]
    pub fn new() -> WebSliders {
        WebSliders(Sliders::new())
    }

    pub fn set(&mut self, part: &str, gain: f64) {
        self.0.set(part, gain);
    }

    /// "song", "novocals" or "vocals".
    #[wasm_bindgen(js_name = setVoice)]
    pub fn set_voice(&mut self, voice: &str) -> Result<(), JsError> {
        let v = match voice {
            "song" => Voice::Song,
            "novocals" => Voice::NoVocals,
            "vocals" => Voice::VocalsOnly,
            other => return Err(JsError::new(&format!("no voice called {other}"))),
        };
        self.0.set_voice(v);
        Ok(())
    }

    pub fn voice(&self) -> String {
        match self.0.voice() {
            Voice::Song => "song",
            Voice::NoVocals => "novocals",
            Voice::VocalsOnly => "vocals",
        }
        .into()
    }

    pub fn reset(&mut self) {
        self.0.reset();
    }

    /// The gains of `parts`, in order.
    #[wasm_bindgen(js_name = gainsFor)]
    pub fn gains_for(&self, parts: Vec<String>) -> Vec<f64> {
        let p: Vec<&str> = parts.iter().map(String::as_str).collect();
        self.0.gains_for(&p)
    }
}

impl Default for WebSliders {
    fn default() -> Self {
        Self::new()
    }
}

/// The parts the mixer plays for a song that has the parts in `has`.
#[wasm_bindgen(js_name = mixParts)]
pub fn mix_parts_js(has: Vec<String>) -> Vec<String> {
    mix_parts(|p| has.iter().any(|h| h == p)).into_iter().map(String::from).collect()
}

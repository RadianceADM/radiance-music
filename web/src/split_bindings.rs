//! The public web version's bindings (site/, card #1816): core's splitter a step at a time (the
//! models run in onnxruntime-web, asynchronously), the parts as bytes, and the file's digest.

use js_sys::{Array, Float32Array, Uint8Array};
use radiance_core::spleeter::{blocks, Splitter};
use sha2::{Digest, Sha256};
use wasm_bindgen::prelude::*;

use crate::pcm::to_bytes;

#[wasm_bindgen(js_name = WebSplitter)]
#[derive(Default)]
pub struct WebSplitter {
    s: Splitter,
    vocals: Vec<f32>,
    music: Vec<f32>,
}

#[wasm_bindgen(js_class = WebSplitter)]
impl WebSplitter {
    #[wasm_bindgen(constructor)]
    pub fn new() -> WebSplitter {
        WebSplitter::default()
    }

    #[wasm_bindgen(js_name = needsMore)]
    pub fn needs_more(&self) -> bool {
        self.s.needs_more()
    }

    /// The song's next piece (interleaved stereo).
    pub fn push(&mut self, piece: &[f32]) {
        self.s.push(piece);
    }

    pub fn end(&mut self) {
        self.s.end();
    }

    /// The next block's loudness for both models ([2, 1, 512, 1024]), or undefined.
    pub fn block(&mut self) -> Result<Option<Float32Array>, JsError> {
        self.s.block().map(|m| m.map(Float32Array::from)).map_err(|e| JsError::new(&e))
    }

    /// The models' answers; `[vocals, music]` now finished, as 16-bit PCM bytes.
    pub fn answer(&mut self, yv: &[f32], ya: &[f32]) -> Result<Array, JsError> {
        self.vocals.clear();
        self.music.clear();
        self.s.answer(yv, ya, &mut self.vocals, &mut self.music).map_err(|e| JsError::new(&e))?;
        Ok(Array::of2(&Uint8Array::from(&to_bytes(&self.vocals)[..]), &Uint8Array::from(&to_bytes(&self.music)[..])))
    }

    pub fn done(&self) -> bool {
        self.s.done()
    }

    pub fn emitted(&self) -> f64 {
        self.s.emitted() as f64
    }

    /// The song's length in samples (each channel), once it ended.
    pub fn length(&self) -> f64 {
        self.s.length() as f64
    }
}

/// How many times each model runs for a song of `samples` samples.
#[wasm_bindgen(js_name = blocksFor)]
pub fn blocks_for(samples: f64) -> u32 {
    blocks(samples as usize) as u32
}

/// SHA-256 of a file read a piece at a time (`crypto.subtle` wants it whole).
#[wasm_bindgen(js_name = WebDigest)]
#[derive(Default)]
pub struct WebDigest(Sha256);

#[wasm_bindgen(js_class = WebDigest)]
impl WebDigest {
    #[wasm_bindgen(constructor)]
    pub fn new() -> WebDigest {
        WebDigest::default()
    }

    pub fn update(&mut self, piece: &[u8]) {
        self.0.update(piece);
    }

    pub fn hex(self) -> String {
        self.0.finalize().iter().map(|b| format!("{b:02x}")).collect()
    }
}

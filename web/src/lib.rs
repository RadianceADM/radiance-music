//! Radiance Music's web player: decodes a song's split parts from any byte source (a file in
//! memory natively, ranged fetches in the browser). The browser bindings (`bindings`) are wasm32 only.

pub mod decode;
pub mod lyrics;
pub mod mixer;
pub mod queue;
pub mod resample;
#[cfg(any(test, feature = "split"))]
pub mod site;
#[cfg(any(test, feature = "split"))]
pub mod flac;
#[cfg(any(test, feature = "split"))]
pub mod sing;
pub mod source;

#[cfg(target_arch = "wasm32")]
pub mod bindings;
#[cfg(all(target_arch = "wasm32", feature = "split"))]
pub mod split_bindings;
#[cfg(all(target_arch = "wasm32", feature = "split"))]
pub mod site_bindings;
pub mod pcm;

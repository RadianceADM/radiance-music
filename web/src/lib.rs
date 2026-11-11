//! Radiance Music's web player: decodes a song's split parts from any byte source (a file in
//! memory natively, ranged fetches in the browser). The browser bindings come in a later task.

pub mod decode;
pub mod lyrics;
pub mod mixer;
pub mod queue;
pub mod resample;
pub mod source;

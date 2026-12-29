//! Karaoke with the mic (radiance-music #1758): the voice's DSP, pure Rust on samples (no GStreamer), so the
//! engine wires it in and the Windows beta and phones can reuse it.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

pub mod guide;
pub mod howl;
pub mod key;
pub mod pitch;
pub mod score;
pub mod session;
pub mod shift;
pub mod transpose;
pub mod tune;
pub mod voice;

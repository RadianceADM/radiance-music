//! Radiance Music's engine: everything that isn't a screen (sources, the player and its parts,
//! effects, lyrics, the library, splitting, servers, updates, …), shared by the GTK app and the
//! Windows app (WinUI 3, through the ffi crate). Issue #45.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

/// The app's id (GApplication, D-Bus, the desktop file, Flatpak).
pub const APP_ID: &str = "io.github.radianceadm.Music";

/// The engine's version: the computer app's.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// ONNX Runtime (the splitter's library, from Microsoft) sends usage reports to mobile.events.data.microsoft.com
/// unless ORT_DISABLE_TELEMETRY is set before the library loads; its own setting in code doesn't stop them on Linux
/// (card #1826). Each program calls this first, while it has one thread, and child processes inherit it.
/// (Safe to call: edition 2021, and nothing else is reading the environment yet.)
pub fn quiet_onnx_runtime() {
    std::env::set_var("ORT_DISABLE_TELEMETRY", "1");
}

pub mod align;
pub mod art;
pub mod comref;
pub mod audio_io;
pub mod beat;
pub mod check;
pub mod controller;
pub mod db;
pub mod effects;
pub mod feedback;
pub mod fx;
pub mod genre;
pub mod history;
pub mod home;
pub mod karaoke;
pub mod library;
pub mod limiter;
pub mod liking;
pub mod log;
pub mod lyrics;
pub mod mix;
pub mod one_copy;
pub mod net;
pub mod online;
#[cfg(feature = "onnx-split")]
pub mod onnx_split;
pub mod player;
pub mod playing;
pub mod relay;
pub mod report;
pub mod servers;
pub mod session;
pub mod settings;
pub mod firewall;
pub mod setup;
pub mod share;
pub mod sources;
pub mod sync;
pub mod spleeter;
pub mod split;
pub mod storage;
pub mod two_part;
pub mod uploads;
/// Songs: the core's (core/src/track.rs).
pub use radiance_core::track;
pub mod update;
pub mod video_probe;
pub mod splitting;
pub mod word_times;
pub mod youtube;

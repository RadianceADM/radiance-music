//! The Mixer's effects done in the player itself (owner 2026-11-02: "no
//! external app needed"): low cut, high cut and reverb, one setting for every
//! speaker (effects.rs), on whatever plays.
//!
//! Every step works sample by sample, in place, as the sound passes (a pad
//! probe, as the limiter): nothing is held back, so the Mixer's sliders stay
//! instant. (v0.5.17-18's reverb was a block filter in the parts' pipeline
//! and made the sliders answer seconds late.) With all three off, the sound
//! isn't touched at all.

use std::sync::Mutex;

use gst::prelude::*;

use crate::effects;
use radiance_core::fx::Fx;

/// The effects on the sound leaving `element` (its src pad: 32-bit float
/// samples), as the Mixer says now; each player has its own state.
pub fn listen(element: &gst::Element) {
    let Some(pad) = element.static_pad("src") else { return };
    let state: Mutex<Option<Fx>> = Mutex::new(None);
    pad.add_probe(gst::PadProbeType::BUFFER, move |pad, info| {
        let now = effects::now();
        let mut fx = state.lock().unwrap();
        if now.is_off() && fx.as_ref().is_none_or(|f| f.is_off()) {
            return gst::PadProbeReturn::Ok; // nothing to do, not even a copy
        }
        let Some(caps) = pad.current_caps() else { return gst::PadProbeReturn::Ok };
        let Some(s) = caps.structure(0) else { return gst::PadProbeReturn::Ok };
        if s.get::<&str>("format").ok() != Some("F32LE") {
            return gst::PadProbeReturn::Ok;
        }
        let (Ok(rate), Ok(channels)) = (s.get::<i32>("rate"), s.get::<i32>("channels")) else { return gst::PadProbeReturn::Ok };
        let (rate, channels) = (rate.max(1) as u32, channels.max(1) as usize);
        if fx.as_ref().is_none_or(|f| !f.fits(rate, channels)) {
            *fx = Some(Fx::new(rate, channels));
        }
        let Some(gst::PadProbeData::Buffer(buffer)) = info.data.as_mut() else { return gst::PadProbeReturn::Ok };
        let buffer = buffer.make_mut();
        let Ok(mut map) = buffer.map_writable() else { return gst::PadProbeReturn::Ok };
        let bytes = map.as_mut_slice();
        let mut samples: Vec<f32> = bytes.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
        if let Some(f) = fx.as_mut() {
            f.process(&mut samples, now);
        }
        for (b, v) in bytes.chunks_exact_mut(4).zip(samples) {
            b.copy_from_slice(&v.to_le_bytes());
        }
        gst::PadProbeReturn::Ok
    });
}

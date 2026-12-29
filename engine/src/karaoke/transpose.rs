//! Transpose in Sing: the song moved up or down by whole semitones (−6…+6), its length and tempo kept.
//! The shifter itself is core's (radiance_core::karaoke::transpose); this is its place in the pipeline.

use std::sync::atomic::{AtomicI8, Ordering};

pub use radiance_core::karaoke::transpose::Shifter;

/// The semitones Sing has the song moved by now (0: as it is).
static SEMIS: AtomicI8 = AtomicI8::new(0);

/// Moves the song up or down by `semis` (−6…+6); 0 leaves it as it is.
pub fn set_transpose(semis: i8) {
    SEMIS.store(semis.clamp(-6, 6), Ordering::Relaxed);
}

pub fn transpose() -> i8 {
    SEMIS.load(Ordering::Relaxed)
}

/// The song's transposer in a parts pipeline: on an interleaved F32 stream, a shifter per channel; a seek
/// starts it afresh.
pub fn listen(element: &gst::Element) {
    use gst::prelude::*;
    use std::sync::Mutex;
    let Some(pad) = element.static_pad("src") else { return };
    let state: Mutex<Vec<Shifter>> = Mutex::new(Vec::new());
    pad.add_probe(gst::PadProbeType::BUFFER | gst::PadProbeType::EVENT_FLUSH, move |pad, info| {
        let semis = transpose();
        let mut shifters = state.lock().unwrap();
        if let Some(gst::PadProbeData::Event(e)) = info.data.as_ref() {
            if e.type_() == gst::EventType::FlushStop {
                shifters.iter_mut().for_each(Shifter::reset);
            }
            return gst::PadProbeReturn::Ok;
        }
        if semis == 0 && shifters.iter().all(|s| s.semis() == 0) {
            return gst::PadProbeReturn::Ok; // nothing to do, not even a copy
        }
        let Some(caps) = pad.current_caps() else { return gst::PadProbeReturn::Ok };
        let Some(st) = caps.structure(0) else { return gst::PadProbeReturn::Ok };
        if st.get::<&str>("format").ok() != Some("F32LE") {
            return gst::PadProbeReturn::Ok;
        }
        let (Ok(rate), Ok(ch)) = (st.get::<i32>("rate"), st.get::<i32>("channels")) else { return gst::PadProbeReturn::Ok };
        let ch = ch.max(1) as usize;
        if shifters.len() != ch || shifters.first().is_some_and(|s| s.rate() as i32 != rate) {
            *shifters = (0..ch).map(|_| Shifter::new(rate.max(1) as u32)).collect();
        }
        let Some(gst::PadProbeData::Buffer(buffer)) = info.data.as_mut() else { return gst::PadProbeReturn::Ok };
        let buffer = buffer.make_mut();
        let Ok(mut map) = buffer.map_writable() else { return gst::PadProbeReturn::Ok };
        let bytes = map.as_mut_slice();
        let frames = bytes.len() / (4 * ch);
        for (c, s) in shifters.iter_mut().enumerate() {
            let mut x: Vec<f32> = (0..frames).map(|i| { let o = 4 * (i * ch + c); f32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]]) }).collect();
            s.process(&mut x, semis);
            for (i, v) in x.into_iter().enumerate() {
                let o = 4 * (i * ch + c);
                bytes[o..o + 4].copy_from_slice(&v.to_le_bytes());
            }
        }
        gst::PadProbeReturn::Ok
    });
}

//! Sing's recording: the voice (as the chain makes it) and the music as heard, lined up and kept as FLAC in
//! `Music/Radiance Music/Karaoke/<artist> - <title> <YYYY-MM-DD HH.MM>.flac`.
//!
//! The voice and the song come from two pipelines (mic.rs), so they're lined up by when they happen: the
//! singer hears a moment of the song `delay` after it passes the song's tap, and their voice for it reaches the
//! mic's tap `delay` later still (the measured in + out delay, plus the "Line up my voice" nudge). The song's
//! blocks wait until the voice for them is in, then both go into the file together.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use gst::prelude::*;

use crate::track::Track;

/// The recording's file for `song`, sung at `when` (local time), in `music`'s Karaoke folder.
pub fn file_for(music: &Path, song: &Track, when: &gst::glib::DateTime) -> PathBuf {
    let clean = |t: &str| {
        let mut out = String::new();
        for c in t.chars() {
            if "/\\:*?\"<>|".contains(c) || c.is_control() {
                out.push_str(" - ");
            } else {
                out.push(c);
            }
        }
        out.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let stamp = when.format("%Y-%m-%d %H.%M").map(|s| s.to_string()).unwrap_or_default();
    music.join("Karaoke").join(format!("{} - {} {stamp}.flac", clean(&song.artist), clean(&song.title)))
}

/// The voice's rate (mic.rs).
const VOICE_RATE: f64 = super::mic::RATE as f64;

/// A recording being made.
pub struct Recording {
    path: PathBuf,
    delay: Duration,
    /// The FLAC writer, made with the song's first block (its rate).
    writer: Option<(gst::Pipeline, gst_app::AppSrc, u32)>,
    written: u64,
    music: VecDeque<(Instant, u32, usize, Vec<f32>)>,
    voice: VecDeque<(Instant, Vec<f32>)>,
    failed: Option<String>,
}

impl Recording {
    /// Starts writing `path`; the voice for a moment of the song arrives `delay` after the song's tap had it.
    pub fn create(path: &Path, delay: Duration) -> Result<Recording, String> {
        gst::init().map_err(|e| e.to_string())?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        Ok(Recording { path: path.to_path_buf(), delay, writer: None, written: 0, music: VecDeque::new(), voice: VecDeque::new(), failed: None })
    }

    /// A block of the song as it passes its tap (`at`: when its first sample did), interleaved.
    pub fn push_music(&mut self, at: Instant, rate: u32, channels: usize, samples: &[f32]) {
        if rate == 0 || channels == 0 || samples.is_empty() {
            return;
        }
        self.music.push_back((at, rate, channels, samples.to_vec()));
        self.drain(false);
    }

    /// A block of the voice (mono, mic::RATE) as it leaves the chain (`at`: when its first sample did).
    pub fn push_voice(&mut self, at: Instant, samples: &[f32]) {
        if samples.is_empty() {
            return;
        }
        self.voice.push_back((at, samples.to_vec()));
        self.drain(false);
    }

    /// Up to when the voice is in.
    fn voice_until(&self) -> Option<Instant> {
        self.voice.back().map(|(at, v)| *at + Duration::from_secs_f64(v.len() as f64 / VOICE_RATE))
    }

    /// The voice at `t` (0 where there's none).
    fn voice_at(&self, t: Instant) -> f32 {
        let i = self.voice.partition_point(|(at, _)| *at <= t);
        if i == 0 {
            return 0.0;
        }
        let (at, v) = &self.voice[i - 1];
        let k = (t.duration_since(*at).as_secs_f64() * VOICE_RATE).round() as usize;
        v.get(k).copied().unwrap_or(0.0)
    }

    /// The song's blocks whose voice is in (all of them at the end), mixed and written.
    fn drain(&mut self, all: bool) {
        while let Some((at, rate, ch, _)) = self.music.front() {
            let (at, rate, ch) = (*at, *rate, *ch);
            let frames = self.music[0].3.len() / ch;
            let end = at + Duration::from_secs_f64(frames as f64 / rate as f64) + self.delay;
            if !all && self.voice_until().is_none_or(|u| u < end) {
                break;
            }
            let (_, _, _, block) = self.music.pop_front().unwrap();
            let mut out = Vec::with_capacity(frames * 2);
            for (i, f) in block.chunks_exact(ch).enumerate() {
                let v = self.voice_at(at + Duration::from_secs_f64(i as f64 / rate as f64) + self.delay);
                let (l, r) = (f[0], if ch > 1 { f[1] } else { f[0] });
                out.push(rounded_off(l + v));
                out.push(rounded_off(r + v));
            }
            self.write(rate, &out);
            // the voice before this block's time isn't needed again
            let keep_from = at + self.delay;
            while self.voice.len() > 1 && self.voice[1].0 <= keep_from {
                self.voice.pop_front();
            }
        }
        // no song for a while (paused): the voice isn't kept for ever
        if self.music.is_empty() {
            if let Some(u) = self.voice_until() {
                while self.voice.front().is_some_and(|(at, _)| u.duration_since(*at) > Duration::from_secs(5)) {
                    self.voice.pop_front();
                }
            }
        }
    }

    fn write(&mut self, rate: u32, stereo: &[f32]) {
        if self.failed.is_some() {
            return;
        }
        if self.writer.is_none() {
            match writer(&self.path, rate) {
                Ok((p, src)) => self.writer = Some((p, src, rate)),
                Err(e) => {
                    self.failed = Some(e);
                    return;
                }
            }
        }
        let Some((_, src, wrate)) = &self.writer else { return };
        let frames = (stereo.len() / 2) as u64;
        let mut buf = gst::Buffer::with_size(stereo.len() * 4).unwrap();
        {
            let b = buf.get_mut().unwrap();
            b.set_pts(gst::ClockTime::from_nseconds(self.written * 1_000_000_000 / *wrate as u64));
            b.set_duration(gst::ClockTime::from_nseconds(frames * 1_000_000_000 / *wrate as u64));
            if let Ok(mut m) = b.map_writable() {
                for (o, v) in m.as_mut_slice().chunks_exact_mut(4).zip(stereo) {
                    o.copy_from_slice(&v.to_le_bytes());
                }
            }
        }
        self.written += frames;
        if src.push_buffer(buf).is_err() {
            self.failed = Some("the recording couldn't be written".into());
        }
    }

    /// Writes what's left and closes the file.
    pub fn finish(mut self) -> Result<PathBuf, String> {
        self.drain(true);
        if let Some(e) = self.failed.take() {
            if let Some((p, _, _)) = &self.writer {
                let _ = p.set_state(gst::State::Null);
            }
            return Err(e);
        }
        let Some((p, src, _)) = self.writer.take() else { return Err("nothing was recorded".into()) };
        let _ = src.end_of_stream();
        if let Some(bus) = p.bus() {
            bus.timed_pop_filtered(gst::ClockTime::from_seconds(10), &[gst::MessageType::Eos, gst::MessageType::Error]);
        }
        let _ = p.set_state(gst::State::Null);
        Ok(self.path)
    }
}

/// appsrc (stereo F32 at `rate`) → FLAC (24-bit) → `path`.
fn writer(path: &Path, rate: u32) -> Result<(gst::Pipeline, gst_app::AppSrc), String> {

    let p = gst::Pipeline::with_name("radiance-sing-recording");
    let caps = gst::Caps::builder("audio/x-raw").field("format", "F32LE").field("rate", rate as i32).field("channels", 2).field("layout", "interleaved").build();
    let src = gst_app::AppSrc::builder().caps(&caps).format(gst::Format::Time).is_live(false).block(false).max_bytes(0).build();
    let make = |f: &str| gst::ElementFactory::make(f).build().map_err(|e| e.to_string());
    let (conv, enc) = (make("audioconvert")?, make("flacenc")?);
    let s24 = gst::ElementFactory::make("capsfilter").property("caps", gst::Caps::builder("audio/x-raw").field("format", "S24LE").build()).build().map_err(|e| e.to_string())?;
    let sink = gst::ElementFactory::make("filesink").property("location", path.to_string_lossy().to_string()).build().map_err(|e| e.to_string())?;
    p.add_many([src.upcast_ref(), &conv, &s24, &enc, &sink]).map_err(|e| e.to_string())?;
    gst::Element::link_many([src.upcast_ref(), &conv, &s24, &enc, &sink]).map_err(|e| e.to_string())?;
    p.set_state(gst::State::Playing).map_err(|e| e.to_string())?;
    Ok((p, src))
}

/// The recording being made (one at a time), and whether there is one (checked on every block, cheaply).
static RECORDING: Mutex<Option<Recording>> = Mutex::new(None);
static ON: AtomicBool = AtomicBool::new(false);

/// The song and a voice together can go over full: the tops are rounded off above 0.8, never cut (a crackle).
fn rounded_off(x: f32) -> f32 {
    const KNEE: f32 = 0.8;
    const ROOM: f32 = 0.19;
    let over = x.abs() - KNEE;
    if over <= 0.0 { x } else { x.signum() * (KNEE + ROOM * (over / ROOM).tanh()) }
}

/// Starts recording Sing (the voice and the song as heard) for `song`; its file. A recording already going is
/// finished first.
pub fn start_recording(song: &Track) -> Result<PathBuf, String> {
    stop_recording();
    let when = gst::glib::DateTime::now_local().map_err(|e| e.to_string())?;
    let path = file_for(&crate::library::music_dir(), song, &when);
    // the voice for a moment of the song: the measured mic → ear delay, and the singer's own nudge
    let nudge = crate::settings::load().mic.nudge_ms as f64;
    let delay_ms = (super::mic::measured_delay_ms().unwrap_or(0.0) as f64 + nudge).max(0.0);
    let r = Recording::create(&path, Duration::from_secs_f64(delay_ms / 1000.0))?;
    *RECORDING.lock().unwrap() = Some(r);
    ON.store(true, Ordering::Relaxed);
    Ok(path)
}

/// Stops the recording; its file, when there was one and it was written.
pub fn stop_recording() -> Option<PathBuf> {
    ON.store(false, Ordering::Relaxed);
    let r = RECORDING.lock().unwrap().take()?;
    r.finish().map_err(|e| crate::log::note(&format!("sing recording: {e}"))).ok()
}

/// A recording is going.
pub fn recording() -> bool {
    ON.load(Ordering::Relaxed)
}

/// The song's tap (player.rs): a block as it passes, interleaved F32.
pub(crate) fn song_block(rate: u32, channels: usize, samples: &[f32]) {
    if !ON.load(Ordering::Relaxed) {
        return;
    }
    if let Some(r) = RECORDING.lock().unwrap().as_mut() {
        r.push_music(Instant::now(), rate, channels, samples);
    }
}

/// The voice's tap (mic.rs): a block as it leaves the chain, just now.
pub(crate) fn voice_block(samples: &[f32]) {
    if !ON.load(Ordering::Relaxed) {
        return;
    }
    let at = Instant::now().checked_sub(Duration::from_secs_f64(samples.len() as f64 / VOICE_RATE)).unwrap_or_else(Instant::now);
    if let Some(r) = RECORDING.lock().unwrap().as_mut() {
        r.push_voice(at, samples);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(f: &Path) -> (u32, Vec<[f32; 2]>) {
        let uri = gst::glib::filename_to_uri(f, None).unwrap();
        let p = gst::parse::launch(&format!("uridecodebin uri=\"{uri}\" ! audioconvert ! audio/x-raw,format=F32LE,channels=2,layout=interleaved ! appsink name=s sync=false")).unwrap().downcast::<gst::Pipeline>().unwrap();
        let sink = p.by_name("s").unwrap().downcast::<gst_app::AppSink>().unwrap();
        p.set_state(gst::State::Playing).unwrap();
        let mut out = Vec::new();
        let mut rate = 0;
        while let Ok(s) = sink.pull_sample() {
            rate = s.caps().and_then(|c| c.structure(0).and_then(|s| s.get::<i32>("rate").ok())).unwrap_or(0) as u32;
            let b = s.buffer().unwrap().map_readable().unwrap();
            out.extend(b.as_slice().chunks_exact(8).map(|f| [f32::from_le_bytes([f[0], f[1], f[2], f[3]]), f32::from_le_bytes([f[4], f[5], f[6], f[7]])]));
        }
        p.set_state(gst::State::Null).unwrap();
        (rate, out)
    }

    #[test]
    fn recording_is_lined_up() {
        gst::init().unwrap();
        let dir = std::env::temp_dir().join(format!("radiance-record-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("lined-up.flac");
        let delay = Duration::from_millis(37);
        let mut r = Recording::create(&f, delay).unwrap();
        let t0 = Instant::now();
        // 2 s of song at 44.1 kHz in 10 ms blocks: a click on the left at 1.000 s
        // 2 s of voice at 48 kHz in 2.5 ms blocks: a click at 1.000 s of the song, arriving `delay` later
        let (mr, vr) = (44_100usize, 48_000usize);
        let mut music = vec![0f32; 2 * 2 * mr];
        music[2 * mr] = 0.9; // left, frame 44100
        let mut voice = vec![0f32; 2 * vr + vr / 10];
        let v_click = vr + (delay.as_secs_f64() * vr as f64).round() as usize;
        voice[v_click] = 0.5;
        // pushed in step, as they'd arrive (the instants say when; nothing waits for real)
        let (mut m, mut v) = (0usize, 0usize);
        while m < music.len() / 2 || v < voice.len() {
            let tm = m as f64 / mr as f64;
            let tv = v as f64 / vr as f64;
            if m < music.len() / 2 && (tm <= tv || v >= voice.len()) {
                let n = (mr / 100).min(music.len() / 2 - m);
                r.push_music(t0 + Duration::from_secs_f64(tm), mr as u32, 2, &music[2 * m..2 * (m + n)]);
                m += n;
            } else {
                let n = (vr / 400).min(voice.len() - v);
                r.push_voice(t0 + Duration::from_secs_f64(tv), &voice[v..v + n]);
                v += n;
            }
        }
        let path = r.finish().unwrap();
        let (rate, out) = decode(&path);
        assert_eq!(rate, 44_100);
        assert!(out.len() > mr * 3 / 2, "{} frames", out.len());
        // the voice is in both sides; the song's click only on the left
        let peak = |f: &dyn Fn(&[f32; 2]) -> f32| out.iter().enumerate().max_by(|a, b| f(a.1).total_cmp(&f(b.1))).map(|(i, _)| i).unwrap();
        let voice_at = peak(&|s| s[1].abs());
        let music_at = peak(&|s| (s[0] - s[1]).abs());
        let apart_ms = (voice_at as f64 - music_at as f64).abs() * 1000.0 / 44_100.0;
        assert!(apart_ms <= 5.0, "voice at {voice_at}, music at {music_at}: {apart_ms} ms apart");
        assert!((music_at as i64 - 44_100).abs() <= 2, "music at {music_at}");
    }

    #[test]
    fn a_loud_voice_on_a_loud_song_is_not_clipped() {
        gst::init().unwrap();
        let dir = std::env::temp_dir().join(format!("radiance-record-loud-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut r = Recording::create(&dir.join("loud.flac"), Duration::ZERO).unwrap();
        let t0 = Instant::now();
        let tone = |hz: f64, i: usize| (0.9 * (std::f64::consts::TAU * hz * i as f64 / 48_000.0).sin()) as f32;
        for b in 0..100 {
            let at = t0 + Duration::from_millis(10 * b as u64);
            let song: Vec<f32> = (0..480).flat_map(|i| [tone(220.0, b * 480 + i); 2]).collect();
            let voice: Vec<f32> = (0..480).map(|i| tone(221.0, b * 480 + i)).collect();
            r.push_voice(at, &voice);
            r.push_music(at, 48_000, 2, &song);
        }
        let (_, out) = decode(&r.finish().unwrap());
        assert!(out.len() > 40_000, "{} frames", out.len());
        let top = out.iter().fold(0f32, |a, s| a.max(s[0].abs()));
        assert!(top > 0.9 && top < 0.999, "peak {top}");
        // rounded off, not cut flat: no run of samples at the very top
        let flat = out.windows(4).filter(|w| w.iter().all(|s| s[0].abs() >= 0.999)).count();
        assert_eq!(flat, 0);
    }

    #[test]
    fn its_file_is_named_for_the_song_and_the_time() {
        let song = Track { source: crate::track::Source::YouTube, id: "x".into(), title: "Bituin: Live".into(), artist: "Ana / Ben".into(), album: String::new(), seconds: 200, art: String::new(), format: String::new(), file: None, video: false, genres: None };
        let when = gst::glib::DateTime::from_local(2026, 12, 17, 21, 5, 0.0).unwrap();
        let f = file_for(Path::new("/m"), &song, &when);
        assert_eq!(f, Path::new("/m/Karaoke/Ana - Ben - Bituin - Live 2026-12-17 21.05.flac"));
    }
}

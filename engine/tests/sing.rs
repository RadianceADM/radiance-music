//! Sing (#1758): the mic's own pipeline beside the song's. No sound: RADIANCE_SILENT, and `test:` inputs
//! (a live test tone) standing in for the mic. One test at a time (GStreamer and the env are shared).

use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex, Once};
use std::time::{Duration, Instant};

use gst::glib;
use gst::prelude::*;
use radiance_engine::karaoke::mic::{Mic, MicSettings, SingEvent};
use radiance_engine::player::Player;

static SETUP: Once = Once::new();
static LOCK: Mutex<()> = Mutex::new(());

fn setup() -> std::sync::MutexGuard<'static, ()> {
    SETUP.call_once(|| {
        std::env::set_var("RADIANCE_SILENT", "1");
        gst::init().unwrap();
    });
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn base() -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("radiance-sing-test-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A test tone standing in for the mic (`buffers`: it ends, as an unplugged mic does).
fn tone_mic(hz: u32, buffers: Option<u32>) -> MicSettings {
    let input = match buffers {
        Some(n) => format!("test:{hz}:{n}"),
        None => format!("test:{hz}"),
    };
    MicSettings { input: Some(input), hear_myself: true, ..MicSettings::default() }
}

type Heard = Arc<Mutex<Vec<f32>>>;

/// What the mic's output got (RADIANCE_RECORD_VOICE), mono f32.
fn sent(f: &std::path::Path) -> Vec<f32> {
    std::fs::read(f).unwrap_or_default().chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()
}

/// A file of its own for what the mic sends out.
fn record_voice(name: &str) -> std::path::PathBuf {
    let f = base().join(name);
    let _ = std::fs::remove_file(&f);
    std::env::set_var("RADIANCE_RECORD_VOICE", &f);
    f
}

/// Starts the mic; what its tap gets (the voice for the recorder) and its events.
fn start(s: MicSettings) -> (Mic, Heard, Receiver<SingEvent>) {
    let heard: Heard = Arc::default();
    let (tx, rx) = channel();
    let tx = Mutex::new(tx);
    let h = heard.clone();
    let mic = Mic::start(s, Arc::new(move |e| { let _ = tx.lock().unwrap().send(e); }), Some(Box::new(move |out: &[f32]| h.lock().unwrap().extend_from_slice(out)))).unwrap();
    (mic, heard, rx)
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

/// Runs the GLib loop (the song's pipeline answers on it) for `secs`.
fn spin(ctx: &glib::MainContext, secs: f64) {
    let until = Instant::now() + Duration::from_secs_f64(secs);
    while Instant::now() < until {
        ctx.iteration(false);
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A 6 s song (one part, as a split song's "music") made with a test tone; its uri.
fn song() -> String {
    let f = base().join("song.flac");
    if !f.exists() {
        let desc = "audiotestsrc num-buffers=60 samplesperbuffer=4410 volume=0.1 freq=330 ! audio/x-raw,format=S16LE,rate=44100,channels=2 ! flacenc ! filesink name=out";
        let p = gst::parse::launch(desc).unwrap();
        // (the path set here, not in the text: there, Windows' backslashes would be escapes)
        p.downcast_ref::<gst::Bin>().unwrap().by_name("out").unwrap().set_property("location", f.to_str().unwrap());
        p.set_state(gst::State::Playing).unwrap();
        let bus = p.bus().unwrap();
        let done = bus.timed_pop_filtered(gst::ClockTime::from_seconds(30), &[gst::MessageType::Eos, gst::MessageType::Error]);
        p.set_state(gst::State::Null).unwrap();
        assert_eq!(done.map(|m| m.type_()), Some(gst::MessageType::Eos), "the test song wasn't made");
    }
    glib::filename_to_uri(&f, None).unwrap().to_string()
}

/// Plays the song into RADIANCE_RECORD=`out` for `secs` (seeking at the times given); the bytes recorded.
fn play_song(out: &std::path::Path, secs: f64, seeks: &[(f64, f64)]) -> Vec<u8> {
    std::env::set_var("RADIANCE_RECORD", out);
    // a main context of this thread's own (each test runs on a thread of its own)
    let ctx = glib::MainContext::new();
    let _own = ctx.acquire().unwrap();
    ctx.with_thread_default(|| played(&ctx, out, secs, seeks)).unwrap()
}

fn played(ctx: &glib::MainContext, out: &std::path::Path, secs: f64, seeks: &[(f64, f64)]) -> Vec<u8> {
    let player = Player::new(|_| {}).unwrap();
    let gains = std::collections::HashMap::from([("music".to_string(), 1.0)]);
    player.load_parts(None, &[("music".into(), song())], 0.0, &gains, Some(44_100), false).unwrap();
    let start = Instant::now();
    let mut seeks = seeks.to_vec();
    while start.elapsed().as_secs_f64() < secs {
        spin(ctx, 0.05);
        if let Some(&(at, to)) = seeks.first() {
            if start.elapsed().as_secs_f64() >= at {
                player.seek(to);
                seeks.remove(0);
            }
        }
    }
    player.stop();
    spin(ctx, 0.2);
    std::env::remove_var("RADIANCE_RECORD");
    std::fs::read(out).unwrap()
}

#[test]
fn sing_off_is_identical() {
    let _g = setup();
    let before = play_song(&base().join("off-before.raw"), 1.5, &[]);
    // Sing on and off again in between
    let (mic, _, _) = start(tone_mic(220, None));
    std::thread::sleep(Duration::from_millis(300));
    drop(mic);
    let after = play_song(&base().join("off-after.raw"), 1.5, &[]);
    let n = before.len().min(after.len());
    assert!(n > 44_100 * 8 / 2, "{n} bytes recorded");
    assert!(before[..n] == after[..n], "the song sounds different after Sing");
}

#[test]
fn voice_reaches_output() {
    let _g = setup();
    let out = record_voice("reaches.raw");
    let (mic, _, rx) = start(tone_mic(220, None));
    std::thread::sleep(Duration::from_millis(1500));
    drop(mic);
    let heard = sent(&out);
    assert!(heard.len() > 48_000, "{} samples", heard.len());
    assert!(rms(&heard[24_000..]) > 0.01, "rms {}", rms(&heard[24_000..]));
    let events: Vec<SingEvent> = rx.try_iter().collect();
    let pitches: Vec<f32> = events.iter().filter_map(|e| if let SingEvent::Pitch(Some(m)) = e { Some(*m) } else { None }).collect();
    assert!(!pitches.is_empty(), "no pitch: {events:?}");
    // 220 Hz is A3, MIDI 57
    assert!(pitches.iter().rev().take(10).all(|m| (m - 57.0).abs() < 0.2), "{pitches:?}");
    assert!(events.iter().any(|e| matches!(e, SingEvent::Delay(_))), "{events:?}");
}

#[test]
fn hear_myself_off_sends_silence_but_still_listens() {
    let _g = setup();
    let out = record_voice("not-heard.raw");
    let (mic, tapped, rx) = start(MicSettings { hear_myself: false, ..tone_mic(220, None) });
    std::thread::sleep(Duration::from_millis(1000));
    drop(mic);
    let heard = sent(&out);
    assert!(heard.len() > 24_000, "{} samples", heard.len());
    assert!(rms(&heard) < 1e-6);
    // the recorder still gets the voice
    assert!(rms(&tapped.lock().unwrap()[12_000..]) > 0.01);
    assert!(rx.try_iter().any(|e| matches!(e, SingEvent::Pitch(Some(_)))));
}

#[test]
fn mic_lost_keeps_song_playing() {
    let _g = setup();
    // the mic ends after ~0.2 s (20 buffers of 10 ms), as when it's unplugged
    let (mic, _, rx) = start(tone_mic(220, Some(20)));
    let song = play_song(&base().join("lost.raw"), 3.0, &[]);
    let events: Vec<SingEvent> = rx.try_iter().collect();
    drop(mic);
    // the song played on: ~3 s of it recorded (44.1 kHz stereo f32)
    assert!(song.len() > 44_100 * 8 * 2, "{} bytes", song.len());
    let lost = events.iter().position(|e| *e == SingEvent::MicLost);
    assert!(lost.is_some(), "{events:?}");
    // and it tried again (it comes back, here to end once more)
    assert!(events[lost.unwrap()..].contains(&SingEvent::MicBack), "{events:?}");
}

#[test]
fn seek_keeps_voice_flowing() {
    let _g = setup();
    let out = record_voice("seek-voice.raw");
    let (mic, _, _) = start(tone_mic(220, None));
    std::thread::sleep(Duration::from_millis(300));
    let from = sent(&out).len();
    play_song(&base().join("seek.raw"), 2.5, &[(0.6, 4.0), (1.2, 1.0), (1.8, 3.0)]);
    drop(mic);
    let heard = sent(&out)[from..].to_vec();
    // ~2.7 s of voice; no quiet run longer than 10 ms (480 samples) in a steady tone
    assert!(heard.len() > 48_000 * 2, "{} samples", heard.len());
    let (mut run, mut longest) = (0usize, 0usize);
    for v in &heard[4_800..] {
        run = if v.abs() < 1e-4 { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    assert!(longest <= 480, "a gap of {longest} samples");
}

#[test]
fn transpose_moves_the_playing_song() {
    let _g = setup();
    radiance_engine::karaoke::transpose::set_transpose(3);
    let bytes = play_song(&base().join("transposed.raw"), 2.0, &[]);
    radiance_engine::karaoke::transpose::set_transpose(0);
    // left channel, past the start
    let left: Vec<f32> = bytes.chunks_exact(8).map(|f| f32::from_le_bytes([f[0], f[1], f[2], f[3]])).skip(22_050).collect();
    assert!(left.len() > 30_000, "{} frames", left.len());
    let ups: Vec<f32> = left.windows(2).enumerate().filter(|(_, w)| w[0] < 0.0 && w[1] >= 0.0).map(|(i, w)| i as f32 + w[0] / (w[0] - w[1])).collect();
    let hz = (ups.len() - 1) as f32 * 44_100.0 / (ups[ups.len() - 1] - ups[0]);
    // the song's 330 Hz up 3 semitones: 392.4 Hz
    let cents = 1200.0 * (hz / (330.0 * 2f32.powf(0.25))).log2();
    assert!(cents.abs() <= 5.0, "{hz} Hz, {cents} cents");
}

#[test]
fn a_recording_keeps_the_song_and_the_voice() {
    let _g = setup();
    let music = base().join("music");
    std::fs::create_dir_all(&music).unwrap();
    radiance_engine::library::set_music_dir(Some(music.clone()));
    let _ = std::env::remove_var("RADIANCE_RECORD_VOICE");
    let (mic, _, _) = start(tone_mic(220, None));
    let song = radiance_engine::track::Track { source: radiance_engine::track::Source::YouTube, id: "rec".into(), title: "Bituin".into(), artist: "Ana".into(), album: String::new(), seconds: 6, art: String::new(), format: String::new(), file: None, video: false, genres: None };
    let path = radiance_engine::karaoke::record::start_recording(&song).unwrap();
    play_song(&base().join("rec-song.raw"), 2.0, &[]);
    drop(mic);
    assert_eq!(radiance_engine::karaoke::record::stop_recording().as_deref(), Some(path.as_path()));
    assert!(path.starts_with(music.join("Karaoke")), "{path:?}");
    assert!(path.file_name().unwrap().to_string_lossy().starts_with("Ana - Bituin 20"), "{path:?}");
    // a FLAC with ~2 s of sound in it
    let len = std::fs::metadata(&path).unwrap().len();
    assert!(len > 20_000, "{len} bytes");
    assert_eq!(radiance_engine::karaoke::record::stop_recording(), None);
}

fn a_song(id: &str) -> radiance_engine::track::Track {
    radiance_engine::track::Track { source: radiance_engine::track::Source::YouTube, id: id.into(), title: id.into(), artist: "Ana".into(), album: String::new(), seconds: 120, art: String::new(), format: String::new(), file: None, video: false, genres: None }
}

#[test]
fn the_mic_goes_on_from_one_song_to_the_next() {
    use radiance_engine::karaoke::session::{start_mic, Session};
    let _g = setup();
    let s = tone_mic(220, None);
    let mut a = Session::new(a_song("carry-a"));
    let n = a.starting();
    assert!(a.started(n, start_mic(s.clone()), &s));
    assert!(a.has_mic());
    std::thread::sleep(Duration::from_millis(300));
    let carry = a.take_mic().expect("a running mic is handed on");
    assert!(!a.has_mic());
    drop(a); // the song before ends: its session goes
    let mut b = Session::new(a_song("carry-b"));
    assert!(b.adopt(carry, &s));
    assert!(b.has_mic() && b.mic_asked());
    // still the old song's key isn't used: nothing is tuned to it
    assert_eq!(b.voice(&s).scale, radiance_core::karaoke::key::Scale::Chromatic);
    // the voice keeps coming, into the new song's line
    std::thread::sleep(Duration::from_millis(700));
    b.tick(1.0, &s);
    assert!(b.sung.iter().any(|(_, m)| m.is_some()), "{:?}", b.sung.len());
    // the old song's pitches aren't in the new one (they're before its time): only what came since
    assert!(b.take_mic().is_some());
}

#[test]
fn a_mic_on_other_devices_isnt_carried() {
    use radiance_engine::karaoke::session::{start_mic, Session};
    let _g = setup();
    let s = tone_mic(220, None);
    let mut a = Session::new(a_song("carry-c"));
    let n = a.starting();
    assert!(a.started(n, start_mic(s.clone()), &s));
    let carry = a.take_mic().unwrap();
    let other = MicSettings { channel: 1, ..s.clone() };
    let mut b = Session::new(a_song("carry-d"));
    assert!(!b.adopt(carry, &other), "another channel: the mic starts again");
    assert!(!b.has_mic() && !b.mic_asked());
}

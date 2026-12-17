//! The mic's own pipeline, beside the song's (the spec's "two pipelines"): the mic → the voice chain
//! (radiance_core::karaoke::voice) → the chosen output, in small blocks, at the lowest delay the driver gives.
//! The song's pipeline is never touched by it, so seeking, the next song or a crossfade can't interrupt the
//! voice, and with Sing off the app sounds exactly as before.
//!
//! The mic's pipeline lives on a thread of its own: it watches the pipeline's messages, and when the mic goes
//! (unplugged, the driver lost) it says so and tries again every second until it's back.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use gst::prelude::*;
use radiance_core::karaoke::howl::HowlState;
use radiance_core::karaoke::key::Scale;
use radiance_core::karaoke::pitch::hz_to_midi;
use radiance_core::karaoke::voice::{VoiceChain, VoiceSettings};
use serde_json::{json, Value};

/// Sing's settings (Settings › Microphone, and the Sing bar's own).
#[derive(Clone, Debug, PartialEq)]
pub struct MicSettings {
    /// The input device's id (`AudioDevice::id`); None: the system's own. (`test:<hz>[:<buffers>]`: a live
    /// test tone standing in for a mic, for tests.)
    pub input: Option<String>,
    /// Which of the input's channels the mic is on (0: the first).
    pub channel: u8,
    /// The output device's id; None: the AIR when it's there, else the system's own.
    pub output: Option<String>,
    /// The voice is heard through the app (off: the interface's own direct monitor is used, and the
    /// voice chain goes only to the recording).
    pub hear_myself: bool,
    /// Asked on the first Sing: headphones (true) or speakers (false).
    pub headphones: Option<bool>,
    /// "Line up my voice" (± 100 ms), for the score and the recording.
    pub nudge_ms: i32,
    /// Auto-tune, Humanize, Reverb, mic level (the scale comes from the song: kept per song, not here).
    pub voice: VoiceSettings,
}

impl Default for MicSettings {
    fn default() -> Self {
        MicSettings { input: None, channel: 0, output: None, hear_myself: true, headphones: None, nudge_ms: 0, voice: VoiceSettings::default() }
    }
}

impl MicSettings {
    pub fn from_json(v: &Value) -> MicSettings {
        let d = MicSettings::default();
        let text = |k: &str| v[k].as_str().filter(|s| !s.is_empty()).map(String::from);
        let num = |k: &str, d: f32, lo: f32, hi: f32| v["voice"][k].as_f64().map(|x| (x as f32).clamp(lo, hi)).unwrap_or(d);
        MicSettings {
            input: text("input"),
            channel: v["channel"].as_u64().map(|c| c.min(31) as u8).unwrap_or(0),
            output: text("output"),
            hear_myself: v["hear_myself"].as_bool().unwrap_or(true),
            headphones: v["headphones"].as_bool(),
            nudge_ms: v["nudge_ms"].as_i64().map(|n| n.clamp(-100, 100) as i32).unwrap_or(0),
            voice: VoiceSettings {
                tune_on: v["voice"]["tune_on"].as_bool().unwrap_or(d.voice.tune_on),
                scale: Scale::Chromatic,
                strength: num("strength", d.voice.strength, 0.0, 1.0),
                humanize: num("humanize", d.voice.humanize, 0.0, 1.0),
                reverb: num("reverb", d.voice.reverb, 0.0, 1.0),
                gain_db: num("gain_db", d.voice.gain_db, -24.0, 24.0),
            },
        }
    }

    pub fn to_json(&self) -> Value {
        let v = &self.voice;
        json!({
            "input": self.input, "channel": self.channel, "output": self.output, "hear_myself": self.hear_myself,
            "headphones": self.headphones, "nudge_ms": self.nudge_ms,
            "voice": { "tune_on": v.tune_on, "strength": v.strength, "humanize": v.humanize, "reverb": v.reverb, "gain_db": v.gain_db },
        })
    }
}

/// What Sing hears from the mic.
#[derive(Clone, Debug, PartialEq)]
pub enum SingEvent {
    /// The singer's pitch now (MIDI, fractional; None: nothing clear), about every 20 ms.
    Pitch(Option<f32>),
    Howl(HowlState),
    MicLost,
    MicBack,
    /// The measured delay, mic in → ear (ms), once the mic is going.
    Delay(f32),
}

pub type Events = Arc<dyn Fn(SingEvent) + Send + Sync>;
/// Gets the voice as it leaves the chain (mono, 48 kHz), whether or not it's heard: the recorder.
pub type Tap = Box<dyn FnMut(&[f32]) + Send>;

/// A sound device as GStreamer's device monitor sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioDevice {
    /// "<api>:<name>", e.g. "asio:M-Audio AIR", "pulse:Built-in Audio Analog Stereo".
    pub id: String,
    pub name: String,
    pub asio: bool,
    pub channels: u8,
}

/// The rate the voice runs at.
pub const RATE: u32 = 48_000;
/// A block: 2.5 ms (120 samples) — under the spec's 128.
const BLOCK_US: i64 = 2_500;

pub fn inputs() -> Vec<AudioDevice> {
    devices("Audio/Source").into_iter().map(|(d, _)| d).collect()
}

pub fn outputs() -> Vec<AudioDevice> {
    devices("Audio/Sink").into_iter().map(|(d, _)| d).collect()
}

fn devices(class: &str) -> Vec<(AudioDevice, gst::Device)> {
    if gst::init().is_err() {
        return Vec::new();
    }
    let monitor = gst::DeviceMonitor::new();
    monitor.add_filter(Some(class), None);
    if monitor.start().is_err() {
        return Vec::new();
    }
    let found = monitor
        .devices()
        .into_iter()
        .map(|d| {
            let props = d.properties();
            let api = props.as_ref().and_then(|p| p.get::<String>("device.api").ok()).unwrap_or_else(|| "audio".into());
            let name = d.display_name().to_string();
            let channels = d.caps().and_then(|c| c.structure(0).and_then(|s| s.get::<i32>("channels").ok())).unwrap_or(2).clamp(1, 64) as u8;
            (AudioDevice { id: format!("{api}:{name}"), asio: api == "asio", name, channels }, d)
        })
        .collect();
    monitor.stop();
    found
}

/// The M-Audio AIR (or any AIR interface): the default output whenever it's there.
fn is_air(d: &AudioDevice) -> bool {
    let n = d.name.to_lowercase();
    n.contains("m-audio") || n.split(|c: char| !c.is_alphanumeric()).any(|w| w == "air")
}

/// The output Sing uses: the one chosen if it's there, else the AIR (its ASIO driver first), else the system's.
pub fn pick_output<'a>(outputs: &'a [AudioDevice], chosen: Option<&str>) -> Option<&'a AudioDevice> {
    if let Some(d) = chosen.and_then(|c| outputs.iter().find(|d| d.id == c)) {
        return Some(d);
    }
    outputs.iter().filter(|d| is_air(d)).max_by_key(|d| d.asio)
}

/// How the voice goes: ASIO in and out when the input and output are the same ASIO device, else shared
/// (WASAPI low-latency / PulseAudio / PipeWire).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Route {
    Asio,
    Shared,
}

pub fn route(input: Option<&AudioDevice>, output: Option<&AudioDevice>) -> Route {
    match (input, output) {
        (Some(i), Some(o)) if i.asio && o.asio && i.name == o.name => Route::Asio,
        _ => Route::Shared,
    }
}

/// The last delay measured (ms; 0: none yet).
static DELAY_MS: AtomicU32 = AtomicU32::new(0);

/// The mic → ear delay last measured: the driver's in + out latency plus the voice chain's own.
pub fn measured_delay_ms() -> Option<f32> {
    let bits = DELAY_MS.load(Ordering::Relaxed);
    (bits != 0).then(|| f32::from_bits(bits))
}

/// Sing's mic, running. Dropping it stops it.
pub struct Mic {
    stop: Arc<AtomicBool>,
    voice: Arc<Mutex<VoiceSettings>>,
    hear: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

/// What the mic's thread works with.
struct Shared {
    settings: MicSettings,
    events: Events,
    tap: Mutex<Option<Tap>>,
    voice: Arc<Mutex<VoiceSettings>>,
    hear: Arc<AtomicBool>,
}

impl Mic {
    /// Starts the mic as `s` says; an error if it can't start at all (it's said, and nothing runs).
    pub fn start(s: MicSettings, events: Events, tap: Option<Tap>) -> Result<Mic, String> {
        gst::init().map_err(|e| e.to_string())?;
        let stop = Arc::new(AtomicBool::new(false));
        let voice = Arc::new(Mutex::new(s.voice));
        let hear = Arc::new(AtomicBool::new(s.hear_myself));
        let shared = Arc::new(Shared { settings: s, events, tap: Mutex::new(tap), voice: voice.clone(), hear: hear.clone() });
        let first = build(&shared)?;
        let st = stop.clone();
        let thread = std::thread::Builder::new().name("radiance-mic".into()).spawn(move || watch(shared, first, st)).map_err(|e| e.to_string())?;
        Ok(Mic { stop, voice, hear, thread: Some(thread) })
    }

    /// The voice's settings now (they take effect at the next block).
    pub fn set_voice(&self, v: VoiceSettings) {
        *self.voice.lock().unwrap() = v;
    }

    pub fn set_hear_myself(&self, on: bool) {
        self.hear.store(on, Ordering::Relaxed);
    }
}

impl Drop for Mic {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Sets `name` on `e` when it has it (the sources and sinks differ by platform).
fn set_if<V: Into<gst::glib::Value>>(e: &gst::Element, name: &str, v: V) {
    if e.find_property(name).is_some() {
        e.set_property_from_value(name, &v.into());
    }
}

/// The mic's source: the device chosen, the system's own, or a test tone.
fn source(s: &MicSettings, found: &[(AudioDevice, gst::Device)]) -> Result<gst::Element, String> {
    if let Some(test) = s.input.as_deref().and_then(|i| i.strip_prefix("test:")) {
        let mut it = test.split(':');
        let hz: f64 = it.next().and_then(|h| h.parse().ok()).unwrap_or(220.0);
        // a sawtooth: a tone with a voice's harmonics (a pure sine held dead still is what a howl looks like)
        let e = gst::ElementFactory::make("audiotestsrc").property("is-live", true).property_from_str("wave", "saw").property("freq", hz).property("volume", 0.3).property("samplesperbuffer", (RATE / 100) as i32).build().map_err(|e| e.to_string())?;
        if let Some(n) = it.next().and_then(|n| n.parse::<i32>().ok()) {
            e.set_property("num-buffers", n);
        }
        return Ok(e);
    }
    let e = match s.input.as_deref().and_then(|id| found.iter().find(|(d, _)| d.id == id)) {
        Some((_, dev)) => dev.create_element(Some("mic")).map_err(|e| e.to_string())?,
        None => gst::ElementFactory::make(if cfg!(windows) { "wasapisrc" } else { "pulsesrc" }).build().map_err(|e| e.to_string())?,
    };
    // small blocks: the lowest delay the driver gives
    set_if(&e, "low-latency", true);
    set_if(&e, "latency-time", BLOCK_US);
    set_if(&e, "buffer-time", 4 * BLOCK_US);
    set_if(&e, "buffer-size", 128u32);
    Ok(e)
}

fn sink(out: Option<&gst::Device>) -> Result<gst::Element, String> {
    if std::env::var_os("RADIANCE_SILENT").is_some() || std::env::var_os("RADIANCE_RECORD_VOICE").is_some() {
        return gst::ElementFactory::make("fakesink").property("sync", true).build().map_err(|e| e.to_string());
    }
    let e = match out {
        Some(dev) => dev.create_element(Some("voiceout")).map_err(|e| e.to_string())?,
        None => gst::ElementFactory::make(if cfg!(windows) { "wasapisink" } else { "pulsesink" }).build().map_err(|e| e.to_string())?,
    };
    set_if(&e, "low-latency", true);
    set_if(&e, "latency-time", BLOCK_US);
    set_if(&e, "buffer-time", 4 * BLOCK_US);
    set_if(&e, "buffer-size", 128u32);
    if e.find_property("stream-properties").is_some() {
        let props = gst::Structure::builder("props").field("media.role", "production").field("application.name", "Radiance Music").build();
        e.set_property("stream-properties", &props);
    }
    Ok(e)
}

/// The mic's pipeline, playing: src → F32 48 kHz → the voice chain (in place) → the output.
fn build(shared: &Arc<Shared>) -> Result<gst::Pipeline, String> {
    let s = &shared.settings;
    let testing = s.input.as_deref().is_some_and(|i| i.starts_with("test:"));
    let ins = if testing { Vec::new() } else { devices("Audio/Source") };
    let outs = if std::env::var_os("RADIANCE_SILENT").is_some() { Vec::new() } else { devices("Audio/Sink") };
    let out_list: Vec<AudioDevice> = outs.iter().map(|(d, _)| d.clone()).collect();
    let out = pick_output(&out_list, s.output.as_deref()).cloned();
    let input = s.input.as_deref().and_then(|id| ins.iter().find(|(d, _)| d.id == id)).map(|(d, _)| d.clone());
    // ASIO both ways when it's one ASIO device; if it can't start (busy, gone), shared, with its delay said
    let mut tries = vec![route(input.as_ref(), out.as_ref())];
    if tries[0] == Route::Asio {
        tries.push(Route::Shared);
    }
    let mut last = String::new();
    for r in tries {
        let out_dev = match (&out, r) {
            (Some(o), Route::Asio) => outs.iter().find(|(d, _)| d.id == o.id).map(|(_, g)| g.clone()),
            // shared: the same device by its shared driver
            (Some(o), Route::Shared) => outs.iter().find(|(d, _)| !d.asio && d.name == o.name).or_else(|| outs.iter().find(|(d, _)| d.id == o.id && !d.asio)).map(|(_, g)| g.clone()),
            (None, _) => None,
        };
        let mut s2 = s.clone();
        if r == Route::Shared && input.as_ref().is_some_and(|i| i.asio) {
            // the same input by its shared driver
            s2.input = ins.iter().find(|(d, _)| !d.asio && Some(&d.name) == input.as_ref().map(|i| &i.name)).map(|(d, _)| d.id.clone());
        }
        match assemble(shared, &s2, &ins, out_dev.as_ref()) {
            Ok(p) => return Ok(p),
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn assemble(shared: &Arc<Shared>, s: &MicSettings, ins: &[(AudioDevice, gst::Device)], out: Option<&gst::Device>) -> Result<gst::Pipeline, String> {
    let pipeline = gst::Pipeline::with_name("radiance-mic");
    let src = source(s, ins)?;
    let make = |f: &str| gst::ElementFactory::make(f).build().map_err(|e| e.to_string());
    let (conv, res, conv2) = (make("audioconvert")?, make("audioresample")?, make("audioconvert")?);
    let caps = gst::ElementFactory::make("capsfilter").property("caps", gst::Caps::builder("audio/x-raw").field("format", "F32LE").field("rate", RATE as i32).field("layout", "interleaved").build()).build().map_err(|e| e.to_string())?;
    let voice = gst::ElementFactory::make("identity").name("voice").build().map_err(|e| e.to_string())?;
    let out = sink(out)?;
    let recording = std::env::var_os("RADIANCE_RECORD_VOICE").is_some();
    let out_caps = gst::ElementFactory::make("capsfilter").build().map_err(|e| e.to_string())?;
    if recording {
        out_caps.set_property("caps", gst::Caps::builder("audio/x-raw").field("format", "F32LE").field("channels", 1).build());
    }
    pipeline.add_many([&src, &conv, &res, &caps, &voice, &conv2, &out_caps, &out]).map_err(|e| e.to_string())?;
    gst::Element::link_many([&src, &conv, &res, &caps, &voice, &conv2, &out_caps, &out]).map_err(|e| e.to_string())?;
    listen(&voice, shared.clone());
    // RADIANCE_RECORD_VOICE=file: what the output gets is added to the file (raw 32-bit float; tests)
    if let (Some(f), Some(pad)) = (std::env::var_os("RADIANCE_RECORD_VOICE"), out.static_pad("sink")) {
        if let Ok(file) = std::fs::OpenOptions::new().create(true).append(true).open(f) {
            let file = Mutex::new(file);
            pad.add_probe(gst::PadProbeType::BUFFER, move |_, info| {
                if let Some(gst::PadProbeData::Buffer(b)) = info.data.as_ref() {
                    if let Ok(map) = b.map_readable() {
                        use std::io::Write;
                        let _ = file.lock().unwrap().write_all(map.as_slice());
                    }
                }
                gst::PadProbeReturn::Ok
            });
        }
    }
    if let Err(e) = pipeline.set_state(gst::State::Playing) {
        let _ = pipeline.set_state(gst::State::Null);
        return Err(e.to_string());
    }
    Ok(pipeline)
}

/// The voice chain on the mic's blocks, in place; the tap, the events.
fn listen(voice: &gst::Element, shared: Arc<Shared>) {
    let Some(pad) = voice.static_pad("src") else { return };
    let chain: Mutex<Option<VoiceChain>> = Mutex::new(None);
    let last_pitch = Mutex::new(Instant::now() - Duration::from_secs(1));
    let last_howl = Mutex::new(HowlState::Quiet);
    pad.add_probe(gst::PadProbeType::BUFFER, move |pad, info| {
        let Some(caps) = pad.current_caps() else { return gst::PadProbeReturn::Ok };
        let Some(st) = caps.structure(0) else { return gst::PadProbeReturn::Ok };
        let channels = st.get::<i32>("channels").unwrap_or(1).max(1) as usize;
        let Some(gst::PadProbeData::Buffer(buffer)) = info.data.as_mut() else { return gst::PadProbeReturn::Ok };
        let buffer = buffer.make_mut();
        let Ok(mut map) = buffer.map_writable() else { return gst::PadProbeReturn::Ok };
        let bytes = map.as_mut_slice();
        let pick = (shared.settings.channel as usize).min(channels - 1);
        // the mic's channel, mono
        let mut mono: Vec<f32> = bytes.chunks_exact(4 * channels).map(|f| f32::from_le_bytes([f[4 * pick], f[4 * pick + 1], f[4 * pick + 2], f[4 * pick + 3]])).collect();
        let settings = *shared.voice.lock().unwrap();
        let mut c = chain.lock().unwrap();
        let chain = c.get_or_insert_with(|| VoiceChain::new(RATE));
        let pitch = chain.process(&mut mono, &settings);
        let howl = chain.howl();
        if let Some(tap) = shared.tap.lock().unwrap().as_mut() {
            tap(&mono);
        }
        super::record::voice_block(&mono);
        let heard = shared.hear.load(Ordering::Relaxed);
        // every channel gets the voice (or quiet when it isn't heard through the app)
        for (frame, v) in bytes.chunks_exact_mut(4 * channels).zip(&mono) {
            let v = if heard { *v } else { 0.0 };
            for c in frame.chunks_exact_mut(4) {
                c.copy_from_slice(&v.to_le_bytes());
            }
        }
        let mut lp = last_pitch.lock().unwrap();
        if lp.elapsed() >= Duration::from_millis(20) {
            *lp = Instant::now();
            (shared.events)(SingEvent::Pitch(pitch.map(|p| hz_to_midi(p.hz))));
        }
        let mut lh = last_howl.lock().unwrap();
        if *lh != howl {
            *lh = howl;
            (shared.events)(SingEvent::Howl(howl));
        }
        gst::PadProbeReturn::Ok
    });
}

/// The mic pipeline's delay: its latency (the driver's in and out) plus the chain's own.
fn delay_ms(p: &gst::Pipeline) -> Option<f32> {
    let mut q = gst::query::Latency::new();
    if !p.query(&mut q) {
        return None;
    }
    let (_, min, _) = q.result();
    let chain = VoiceChain::new(RATE).latency_samples() as f32 * 1000.0 / RATE as f32;
    Some(min.nseconds() as f32 / 1e6 + chain)
}

/// The mic's thread: its messages; when it's lost, again every second until it's back.
fn watch(shared: Arc<Shared>, first: gst::Pipeline, stop: Arc<AtomicBool>) {
    let mut now = Some(first);
    let mut told_delay = false;
    let mut since = Instant::now();
    let mut retry_at: Option<Instant> = None;
    while !stop.load(Ordering::Relaxed) {
        match &now {
            Some(p) => {
                let Some(bus) = p.bus() else { break };
                if !told_delay && since.elapsed() > Duration::from_millis(200) {
                    if let Some(ms) = delay_ms(p) {
                        DELAY_MS.store(ms.to_bits(), Ordering::Relaxed);
                        (shared.events)(SingEvent::Delay(ms));
                        told_delay = true;
                    }
                }
                let msg = bus.timed_pop_filtered(gst::ClockTime::from_mseconds(50), &[gst::MessageType::Eos, gst::MessageType::Error]);
                if msg.is_some() {
                    let _ = p.set_state(gst::State::Null);
                    now = None;
                    retry_at = Some(Instant::now() + Duration::from_secs(1));
                    (shared.events)(SingEvent::MicLost);
                }
            }
            None => {
                std::thread::sleep(Duration::from_millis(50));
                if retry_at.is_some_and(|t| Instant::now() >= t) {
                    match build(&shared) {
                        Ok(p) => {
                            now = Some(p);
                            since = Instant::now();
                            told_delay = false;
                            (shared.events)(SingEvent::MicBack);
                        }
                        Err(_) => retry_at = Some(Instant::now() + Duration::from_secs(1)),
                    }
                }
            }
        }
    }
    if let Some(p) = now {
        let _ = p.set_state(gst::State::Null);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(id: &str, asio: bool) -> AudioDevice {
        let name = id.split_once(':').map(|(_, n)| n).unwrap_or(id).to_string();
        AudioDevice { id: id.into(), name, asio, channels: 2 }
    }

    #[test]
    fn the_air_is_the_default_output_and_its_asio_first() {
        let outs = [dev("wasapi:Speakers (Realtek)", false), dev("wasapi:M-Audio AIR 192 4", false), dev("asio:M-Audio AIR 192 4", true)];
        assert_eq!(pick_output(&outs, None).unwrap().id, "asio:M-Audio AIR 192 4");
        assert_eq!(pick_output(&outs, Some("wasapi:Speakers (Realtek)")).unwrap().id, "wasapi:Speakers (Realtek)");
        // the one chosen isn't there: the AIR
        assert_eq!(pick_output(&outs, Some("wasapi:Gone")).unwrap().id, "asio:M-Audio AIR 192 4");
        assert_eq!(pick_output(&outs[..1], None), None);
    }

    #[test]
    fn one_asio_device_both_ways_is_asio() {
        let air = dev("asio:M-Audio AIR 192 4", true);
        let shared = dev("wasapi:M-Audio AIR 192 4", false);
        assert_eq!(route(Some(&air), Some(&air)), Route::Asio);
        assert_eq!(route(Some(&shared), Some(&air)), Route::Shared);
        assert_eq!(route(None, Some(&air)), Route::Shared);
    }

    #[test]
    fn settings_round_trip_and_keep_their_ranges() {
        let s = MicSettings { input: Some("asio:M-Audio AIR 192 4".into()), channel: 1, hear_myself: false, headphones: Some(true), nudge_ms: 40, ..MicSettings::default() };
        assert_eq!(MicSettings::from_json(&s.to_json()), s);
        let wild = MicSettings::from_json(&json!({ "nudge_ms": 900, "voice": { "strength": 7.0 } }));
        assert_eq!((wild.nudge_ms, wild.voice.strength), (100, 1.0));
        assert_eq!(MicSettings::from_json(&Value::Null), MicSettings::default());
    }
}

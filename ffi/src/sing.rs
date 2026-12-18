//! Sing (#1758) for the Windows app: the page, its moving parts, Microphone settings and Karaoke Recordings.

use radiance_core::karaoke::key::{Key, NOTE_NAMES};
use radiance_core::karaoke::voice::VoiceSettings;
use radiance_engine::controller::{SingFrame, SingStage, SingState};
use radiance_engine::karaoke::mic::{self, AudioDevice, MicSettings};
use radiance_engine::karaoke::session::Say;

use super::{EngineError, MusicEngine, SongView};

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SingStageView {
    Closed,
    /// Headphones or Speakers? (the first time)
    Asking,
    /// The song must be split first.
    Unsplit,
    Splitting,
    Singing,
}

/// The Sing page.
#[derive(Clone, Debug, uniffi::Record)]
pub struct SingView {
    pub stage: SingStageView,
    pub song: Option<SongView>,
    /// A song is being sung now (false: the last one is over, and nothing plays).
    pub live: bool,
    /// Under Split and Sing ("": nothing to say).
    pub note: String,
    /// "Key: A minor".
    pub key_text: String,
    /// The picker's key: 0 to 11 the major ones from C, 12 to 23 the minor ones, -1 none (all notes, or not found yet).
    pub key: i32,
    /// "Transpose +2".
    pub transpose_text: String,
    pub can_lower: bool,
    pub can_raise: bool,
    /// The banner ("": none), and whether the interface's own monitor is offered in it.
    pub banner: String,
    pub offer_monitor: bool,
    pub recording: bool,
    pub voice: SingVoiceView,
    pub guide_voice: f64,
    /// Your voice is heard through the app.
    pub hear_myself: bool,
    pub card: Option<SingCardView>,
}

/// The bar's voice controls: 0 to 1 each, the mic's level in dB.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct SingVoiceView {
    pub tune_on: bool,
    pub strength: f64,
    pub humanize: f64,
    pub reverb: f64,
    pub gain_db: f64,
}

/// "You sang “X”", the score, and the line under it.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SingCardView {
    pub title: String,
    pub score: u32,
    pub line: String,
}

/// Sing's moving parts, read as often as the page draws.
#[derive(Clone, Debug, uniffi::Record)]
pub struct SingFrameView {
    pub at: f64,
    pub playing: bool,
    pub level: f64,
    pub score: u32,
    pub notes: Vec<LaneNoteView>,
    pub line: Vec<LanePointView>,
    /// The notes the lane shows, lowest and highest (MIDI).
    pub low: f64,
    pub high: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct LaneNoteView {
    pub start: f64,
    pub end: f64,
    pub midi: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct LanePointView {
    pub at: f64,
    /// Nothing clear was sung then: the line breaks.
    pub silent: bool,
    pub midi: f64,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct MicView {
    /// "": the system's own.
    pub input: String,
    /// From 1.
    pub channel: u32,
    /// "": automatic (the AIR when it's connected).
    pub output: String,
    pub hear_myself: bool,
    /// None: ask.
    pub headphones: Option<bool>,
    pub nudge_ms: i32,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct MicDeviceView {
    pub id: String,
    pub name: String,
    pub channels: u32,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct MicDevicesView {
    pub inputs: Vec<MicDeviceView>,
    pub outputs: Vec<MicDeviceView>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct SingRecordingView {
    pub file: String,
    pub name: String,
    pub score: u32,
    /// Unix seconds.
    pub at: i64,
}

fn key_index(k: Option<Key>) -> i32 {
    k.map(|k| k.root as i32 + if k.minor { 12 } else { 0 }).unwrap_or(-1)
}

fn key_at(i: i32) -> Option<Key> {
    (0..24).contains(&i).then(|| Key { root: (i % 12) as u8, minor: i >= 12 })
}

fn voice_view(v: &VoiceSettings) -> SingVoiceView {
    SingVoiceView { tune_on: v.tune_on, strength: v.strength as f64, humanize: v.humanize as f64, reverb: v.reverb as f64, gain_db: v.gain_db as f64 }
}

fn sing_view(s: SingState) -> SingView {
    SingView {
        stage: match s.stage {
            SingStage::Closed => SingStageView::Closed,
            SingStage::Asking => SingStageView::Asking,
            SingStage::Unsplit => SingStageView::Unsplit,
            SingStage::Splitting => SingStageView::Splitting,
            SingStage::Singing => SingStageView::Singing,
        },
        song: s.song.as_ref().map(SongView::from),
        live: s.live,
        note: s.note,
        key: key_index(s.key),
        key_text: if s.key_text.is_empty() { "Key".into() } else { s.key_text },
        transpose_text: format!("Transpose {}{}", if s.semis > 0 { "+" } else { "" }, s.semis),
        can_lower: s.semis > -6,
        can_raise: s.semis < 6,
        offer_monitor: s.banner == Some(Say::Late),
        banner: s.banner.map(|b| b.text().to_string()).unwrap_or_default(),
        recording: s.recording,
        voice: voice_view(&s.voice),
        guide_voice: s.guide_voice,
        hear_myself: s.hear_myself,
        card: s.card.map(|c| SingCardView {
            title: format!("You sang “{}”", c.title),
            score: c.score as u32,
            line: if c.new_best { "Your best for this song!".into() } else { format!("Your best for this song: {}", c.best) },
        }),
    }
}

fn frame_view(f: SingFrame) -> SingFrameView {
    SingFrameView {
        at: f.at,
        playing: f.playing,
        level: f.level as f64,
        score: f.score as u32,
        notes: f.lane.iter().map(|n| LaneNoteView { start: n.start, end: n.end, midi: n.midi as f64 }).collect(),
        line: f.line.iter().map(|(at, m)| LanePointView { at: *at, silent: m.is_none(), midi: m.unwrap_or(0.0) as f64 }).collect(),
        low: f.low as f64,
        high: f.high as f64,
    }
}

fn mic_view(m: &MicSettings) -> MicView {
    MicView { input: m.input.clone().unwrap_or_default(), channel: m.channel as u32 + 1, output: m.output.clone().unwrap_or_default(), hear_myself: m.hear_myself, headphones: m.headphones, nudge_ms: m.nudge_ms }
}

/// `v` over the settings kept (the voice's own stay).
fn mic_settings(v: MicView, kept: MicSettings) -> MicSettings {
    let some = |s: String| (!s.is_empty()).then_some(s);
    MicSettings { input: some(v.input), channel: v.channel.clamp(1, 32) as u8 - 1, output: some(v.output), hear_myself: v.hear_myself, headphones: v.headphones, nudge_ms: v.nudge_ms.clamp(-100, 100), ..kept }
}

fn device_view(d: AudioDevice) -> MicDeviceView {
    MicDeviceView { name: if d.asio { format!("{} (ASIO)", d.name) } else { d.name }, id: d.id, channels: d.channels.max(1) as u32 }
}

#[uniffi::export]
impl MusicEngine {
    pub fn sing(&self) -> SingView {
        sing_view(self.inner.sing())
    }
    pub fn sing_frame(&self) -> SingFrameView {
        frame_view(self.inner.sing_frame())
    }
    pub fn sing_open(&self) {
        self.inner.sing_open();
    }
    pub fn sing_close(&self) {
        self.inner.sing_close();
    }
    pub fn sing_listen_on(&self, headphones: bool) {
        self.inner.sing_listen_on(headphones);
    }
    pub fn sing_split(&self) {
        self.inner.sing_split();
    }
    /// The key picker, as SingView::key (-1: all notes).
    pub fn sing_pick_key(&self, key: i32) {
        self.inner.sing_pick_key(key_at(key));
    }
    /// Up (1) or down (-1) a semitone.
    pub fn sing_transpose(&self, by: i8) {
        self.inner.sing_transpose(by);
    }
    pub fn sing_voice(&self, v: SingVoiceView) {
        let part = |x: f64| x.clamp(0.0, 1.0) as f32;
        self.inner.sing_voice(VoiceSettings { tune_on: v.tune_on, strength: part(v.strength), humanize: part(v.humanize), reverb: part(v.reverb), gain_db: v.gain_db.clamp(-24.0, 24.0) as f32, ..Default::default() });
    }
    pub fn sing_guide_voice(&self, gain: f64) {
        self.inner.sing_guide_voice(gain);
    }
    pub fn sing_record(&self, on: bool) {
        self.inner.sing_record(on);
    }
    pub fn sing_hear_myself(&self, on: bool) {
        self.inner.sing_hear_myself(on);
    }
    pub fn sing_use_monitor(&self) {
        self.inner.sing_use_monitor();
    }
    pub fn sing_card_seen(&self) {
        self.inner.sing_card_seen();
    }

    pub fn mic_settings(&self) -> MicView {
        mic_view(&self.inner.mic_settings())
    }
    pub fn set_mic_settings(&self, v: MicView) {
        let kept = self.inner.mic_settings();
        self.inner.set_mic_settings(mic_settings(v, kept));
    }
    /// The inputs and outputs there are (asks the drivers: not on the window's thread).
    pub fn mic_devices(&self) -> MicDevicesView {
        let s = self.inner.mic_settings();
        MicDevicesView {
            inputs: mic::with_chosen(mic::inputs(), s.input.as_deref()).into_iter().map(device_view).collect(),
            outputs: mic::with_chosen(mic::outputs(), s.output.as_deref()).into_iter().map(device_view).collect(),
        }
    }
    /// "12 ms, mic to ear", or when it's measured.
    pub fn mic_delay(&self) -> String {
        match mic::measured_delay_ms() {
            Some(ms) if ms > 20.0 => format!("{ms:.0} ms, mic to ear (try the AIR's ASIO driver, or Hear Myself off)"),
            Some(ms) => format!("{ms:.0} ms, mic to ear"),
            None => "Measured when you sing or test".into(),
        }
    }
    /// Hear yourself for 5 seconds (waits for it: not on the window's thread).
    pub fn test_mic(&self) -> Result<(), EngineError> {
        self.inner.test_mic().map_err(EngineError::Failed)
    }

    pub fn sing_recordings(&self) -> Vec<SingRecordingView> {
        self.inner
            .sing_recordings()
            .into_iter()
            .map(|r| SingRecordingView { name: std::path::Path::new(&r.file).file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(), file: r.file, score: r.score as u32, at: r.at })
            .collect()
    }
    /// To the Recycle Bin.
    pub fn delete_sing_recording(&self, file: String) -> Result<(), EngineError> {
        self.inner.delete_sing_recording(&file).map_err(EngineError::Failed)
    }
}

/// The key picker's notes, C to B.
#[uniffi::export]
pub fn sing_note_names() -> Vec<String> {
    NOTE_NAMES.iter().map(|n| n.to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pickers_keys_go_there_and_back() {
        for i in 0..24 {
            assert_eq!(key_index(key_at(i)), i);
        }
        assert_eq!((key_at(-1), key_at(24), key_index(None)), (None, None, -1));
        assert_eq!(key_at(21), Some(Key { root: 9, minor: true }));
    }

    #[test]
    fn microphone_settings_keep_the_voices_own() {
        let mut kept = MicSettings::default();
        kept.voice.reverb = 0.7;
        kept.input = Some("asio:AIR".into());
        let v = mic_view(&kept);
        assert_eq!((v.input.as_str(), v.channel, v.output.as_str()), ("asio:AIR", 1, ""));
        let back = mic_settings(MicView { channel: 2, input: String::new(), nudge_ms: 900, ..v }, kept);
        assert_eq!((back.input, back.channel, back.nudge_ms, back.voice.reverb), (None, 1, 100, 0.7));
    }

    #[test]
    fn the_page_says_its_words() {
        let v = sing_view(SingState { semis: 2, banner: Some(Say::Late), card: Some(radiance_engine::controller::SingCard { title: "Bituin".into(), score: 80, best: 90, new_best: false }), ..Default::default() });
        assert_eq!((v.transpose_text.as_str(), v.offer_monitor, v.key, v.key_text.as_str()), ("Transpose +2", true, -1, "Key"));
        assert_eq!(v.card.unwrap().line, "Your best for this song: 90");
    }
}

# Real karaoke with the mic (computer app) — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** On the Linux/Windows app, tap Sing and sing into the mic: hear yourself tuned to the song's key with reverb and no audible delay, with transpose, a pitch line, a score and a recording.

**Architecture:** All DSP is pure Rust in `core/src/karaoke/` (no GStreamer, unit-tested on samples; the Windows beta and phones can reuse it later). `engine/src/karaoke/` wires it into the existing parts pipeline (`engine/src/player.rs` `parts_pipe`): in Sing mode a live mic source joins that pipeline, so music and voice share one output and one clock; the voice chain runs in a pad probe the way `fx::listen` already processes the music. Key and guide melody are worked out once per song and kept beside its parts.

**Tech Stack:** Rust, GStreamer (`asiosrc`/`asiosink` on Windows when the chosen device has ASIO, `wasapisrc low-latency=true` otherwise; `pulsesrc` on Linux), GTK4/libadwaita. No new GStreamer plugins unless Task 6's measurement picks `soundtouch`. Builds/tests on ribs02; ribs03 checks under its GUI rules.

**Repo:** `RadianceADM/radiance-music`, branch `feat/mic-karaoke` from `origin/main`. Board #1758.

**Spec:** `docs/superpowers/specs/2026-12-17-mic-karaoke-design.md` (incl. "Calls made after the builder check" and "Owner's answers on listening").

## Global Constraints

- Run `graphify query "<question>"` before grepping; `nice -n 19 graphify update .` after code changes.
- Sound path mic → ear on ASIO: target ≤ 10 ms, never > 20 ms. Voice DSP algorithmic delay ≤ 8 ms at 48 kHz for voices ≥ 80 Hz. The audio is never held back waiting for a pitch estimate.
- Nothing in the mic path touches the network. Sing off = the app sounds exactly as before (byte-identical `RADIANCE_RECORD` output).
- Transpose range −6…+6 semitones; key picker 12 roots × major/minor + "All notes"; correction kept per song.
- Score: on pitch = within 50 cents octave-folded; 0–100 per line and per song; best per song kept.
- Recording: FLAC, `Music/Radiance Music/Karaoke/<artist> - <title> <YYYY-MM-DD HH.MM>.flac`, voice lined up with the music.
- Every control has a leading icon; copy in English and Filipino; reduced motion respected for the pitch line's movement.
- CPU: Sing with all effects ≤ 10 % of one core above plain playback (ribs03 and the laptop).

## Review Focus

1. Mic unplugged mid-song → song keeps playing, Sing says "Microphone disconnected", reconnect resumes (Task 5).
2. Chosen ASIO device busy/absent → falls back to WASAPI with its delay shown, never a silent failure (Task 5).
3. Song not split yet → first Sing tap splits it, then starts by itself (Task 8).
4. Speakers + mic → howl guard notches within ~100 ms and ducks if it keeps growing (Task 4).
5. Seek / next song / crossfade in Sing → voice keeps flowing, no click, key and guide switch to the new song (Task 5).

---

### Task 1: Pitch detection (core)

**Files:** Create `core/src/karaoke/mod.rs`, `core/src/karaoke/pitch.rs`; add `pub mod karaoke;` in `core/src/lib.rs`.

**Interfaces (produces):**
```rust
pub struct PitchTracker { /* YIN or MPM, streaming */ }
impl PitchTracker {
    pub fn new(rate: u32) -> Self;
    pub fn push(&mut self, mono: &[f32]) -> Option<Pitch>;   // latest estimate after this block
}
pub struct Pitch { pub hz: f32, pub clarity: f32 /* 0..1 */ }
pub fn hz_to_midi(hz: f32) -> f32; pub fn midi_to_hz(m: f32) -> f32;
```
- [ ] Tests: `sine_220_within_10_cents`, `sung_clip_within_10_cents` (add a short CC0 sung clip under `core/tests/data/`, or a synthetic glottal-pulse train 80–800 Hz), `silence_gives_none`, `octave_errors_under_2_percent` on the pulse train sweep.
- [ ] `cargo test -p radiance-core karaoke::pitch` FAIL → implement → PASS → commit `core: live pitch tracking for karaoke`.

### Task 2: Key finding and guide melody (core)

**Files:** Create `core/src/karaoke/key.rs`, `core/src/karaoke/guide.rs`.

**Interfaces:**
```rust
pub struct Key { pub root: u8 /* 0=C */, pub minor: bool }   // Display: "A minor"
pub enum Scale { Key(Key), Chromatic }
pub fn find_key(mono: &[f32], rate: u32) -> Key;             // chroma + Krumhansl–Schmuckler profiles
impl Key { pub fn transposed(self, semis: i8) -> Key; pub fn notes(self) -> [bool; 12]; }
pub struct GuideNote { pub start: f64, pub end: f64, pub midi: f32 }
pub fn guide_melody(vocals_mono: &[f32], rate: u32) -> Vec<GuideNote>;  // pitch track, voiced frames, merge ≥ 80 ms notes
```
- [ ] Tests: `synthetic_c_major_cadence_is_c_major`, `a_minor_cadence_is_a_minor`, `transposed_wraps` (`Key{root:11}` +2 → root 1), `guide_of_three_tones` (three 0.5 s tones → three notes ±30 ms, ±10 cents).
- [ ] Real-song check (not a unit test): `examples/key_check.rs` runs `find_key` on 10 songs with known keys from the owner's library on ribs02 → ≥ 8 right (the rest relative/fifth); paste the table in the PR.
- [ ] Commit `core: song key and guide melody`.

### Task 3: Auto-tune voice chain (core)

**Files:** Create `core/src/karaoke/shift.rs`, `core/src/karaoke/tune.rs`, `core/src/karaoke/voice.rs` (reuse `engine/src/fx.rs`'s `Room` reverb and `Cut` filters by moving their pure parts to `core/src/karaoke/` or `core` — keep `fx.rs` behaviour byte-identical).

**Interfaces:**
```rust
pub struct VoiceSettings { pub tune_on: bool, pub scale: Scale, pub strength: f32 /* 0 gentle..1 hard */, pub humanize: f32 /* 0..1 */, pub reverb: f32 /* 0..1 */, pub gain_db: f32 }
pub struct VoiceChain;
impl VoiceChain {
    pub fn new(rate: u32) -> Self;
    pub fn process(&mut self, mono: &mut [f32], s: &VoiceSettings) -> Option<Pitch>;  // in place; returns live pitch for the UI/score
    pub fn latency_samples(&self) -> usize;
}
pub fn target_midi(sung: f32, scale: &Scale) -> f32;   // nearest allowed note
```
Chain order: gate → low cut (100 Hz) → pitch track → pitch-synchronous shifter → reverb → gain. Strength = retune time (hard 0 ms … gentle 120 ms glide to target). Humanize: vibrato (4–8 Hz, ≤ 100 cents) is kept by tuning the note's slow-moving centre, not each sample, and notes held > 300 ms get proportionally less correction.
- [ ] Tests: `sliding_tone_lands_on_scale_notes` (glide C4→E4 in C major, strength 1 → output pitch within 15 cents of C/D/E), `strength_0_leaves_pitch`, `humanize_keeps_vibrato` (6 Hz ±50 cent vibrato around A4 → output vibrato depth ≥ 35 cents at humanize 1), `latency_under_8ms` (`latency_samples() ≤ 384` at 48 kHz), `chromatic_snaps_to_semitones`, `processing_cost` (1 s of audio in < 30 ms on ribs02, release build).
- [ ] Commit `core: auto-tune voice chain with humanize and reverb`.

### Task 4: Howl guard (core)

**Files:** Create `core/src/karaoke/howl.rs`; called first in `VoiceChain::process`.

**Interfaces:** `pub struct HowlGuard; impl HowlGuard { pub fn new(rate: u32) -> Self; pub fn process(&mut self, mono: &mut [f32]) -> HowlState }`, `pub enum HowlState { Quiet, Notching { hz: f32 }, Ducking }`.
- [ ] Tests: `feedback_loop_is_caught` (simulate output fed back to input with gain 1.2 and 10 ms delay: without guard grows > +20 dB in 1 s; with guard stays < +3 dB and reports `Notching` within 100 ms), `singing_is_not_notched` (sung clip: no notch engaged).
- [ ] Commit `core: howl guard against feedback`.

### Task 5: Mic in the parts pipeline (engine)

**Files:** Create `engine/src/karaoke/mod.rs`, `engine/src/karaoke/mic.rs`; modify `engine/src/player.rs` `parts_pipe` (~line 940) and its `SOUND_OUT` use, `engine/src/settings.rs` (`pub mic: MicSettings`), `engine/src/controller.rs` (Sing on/off, song changes).

**Interfaces:**
```rust
pub struct MicSettings { pub input: Option<String> /* device id */, pub channel: u8, pub output: Option<String>, pub hear_myself: bool, pub headphones: Option<bool>, pub nudge_ms: i32, pub voice: VoiceSettings }
pub fn inputs() -> Vec<AudioDevice>; pub fn outputs() -> Vec<AudioDevice>;   // gst::DeviceMonitor "Audio/Source"/"Audio/Sink"; ASIO devices marked
pub struct AudioDevice { pub id: String, pub name: String, pub asio: bool, pub channels: u8 }
pub fn measured_delay_ms() -> Option<f32>;   // driver in+out latency (pipeline latency query) + chain latency
pub enum SingEvent { Pitch(Option<f32>), Howl(HowlState), MicLost, MicBack, Delay(f32) }
```
Sing on: `parts_pipe` gets a second `audiomixer name=sing` after `master`, a mic branch `<src> ! audioconvert ! audio/x-raw,format=F32LE,channels=1 ! identity name=voice ! audioconvert ! sing.`, and the sink = the chosen output (`asiosink` when input and output are the same ASIO device, else `wasapisink`/`pulsesink`), low latency (ASIO buffer ≤ 128 frames; WASAPI `low-latency=true`). AIR is the default output whenever present. "Hear myself" off → the voice branch goes only to the recorder (Task 7), not to `sing`. No AIR via ASIO and delay > 20 ms → `SingEvent::Delay` and the UI offers "Use the interface's monitor".
- [ ] Tests (`engine/tests/sing.rs`, `RADIANCE_SILENT` + `audiotestsrc` standing in for the mic): `sing_off_is_identical` (RADIANCE_RECORD bytes same as before), `voice_reaches_output`, `mic_lost_keeps_song_playing`, `seek_keeps_voice_flowing` (no gap > 10 ms in the recorded voice).
- [ ] Commit `engine: the mic joins the song in Sing`.

### Task 6: Transpose (measure, then build)

**Files:** `core/src/karaoke/transpose.rs` (phase vocoder) **or** `soundtouch`'s `pitch` element added to the Windows bundle list `packaging/windows/ribs03/gst-plugins.txt` and the Linux/Flatpak/Snap packaging.
- [ ] Measure both on 3 songs at ±3 and ±6 semitones on ribs02: CPU and a listening clip each to the owner's Downloads (`Karaoke transpose compare/`). Pick the cleaner at equal CPU; write the numbers in the PR.
- [ ] Interface either way: `fn set_transpose(semis: i8)` on the Sing pipeline, applied to the music after `master`, before `sing`; key display and `Scale` follow `Key::transposed`; the guide line shifts too.
- [ ] Tests: `transpose_keeps_length` (±0.1 %), `transpose_plus_3_raises_440_to_523` (±5 cents).
- [ ] Commit `karaoke: transpose the song`.

### Task 7: Score and recording

**Files:** Create `core/src/karaoke/score.rs`, `engine/src/karaoke/record.rs`; DB: `engine/src/db.rs` tables `sing_keys (key TEXT PRIMARY KEY, root INTEGER, minor INTEGER, fixed INTEGER)`, `sing_best (key TEXT PRIMARY KEY, score INTEGER, at INTEGER)`, `sing_recordings (file TEXT PRIMARY KEY, key TEXT, at INTEGER, score INTEGER)`; guide notes kept as `guide.json` beside the song's parts (`two_part::dir()` layout).

**Interfaces:**
```rust
pub struct Scorer; impl Scorer { pub fn new(guide: Vec<GuideNote>) -> Self; pub fn feed(&mut self, t: f64, sung: Option<f32>); pub fn line(&self, start: f64, end: f64) -> u8; pub fn total(&self) -> u8; }
pub fn start_recording(song: &Track) -> Result<PathBuf, String>; pub fn stop_recording() -> Option<PathBuf>;
```
Timing: `t` = song position − `measured_delay_ms` − `nudge_ms`. Recording branch: `sing` → `tee` → `audioconvert ! flacenc ! filesink`; with Hear myself off, the voice is mixed in a recorder-only `audiomixer`.
- [ ] Tests: `guide_against_itself_scores_95_plus`, `octave_down_scores_same`, `silence_scores_0`, `half_off_by_a_semitone_scores_about_half` (40–60), `recording_is_lined_up` (`audiotestsrc` click on mic + click in music at the same song time → ≤ 5 ms apart in the FLAC).
- [ ] Commit `karaoke: score and recording`.

### Task 8: Sing view and Microphone settings (GTK)

**Files:** Create `src/ui/sing.rs` (Sing view), `src/ui/mic.rs` (`adw::PreferencesDialog` "Microphone": input, channel, output, Hear myself, measured delay, Line up my voice ±100 ms, Test 5 s), `src/ui/karaoke_recordings.rs` (list: play, open folder, delete → Trash); modify `src/ui.rs` (Sing button with `audio-input-microphone-symbolic` beside Lyrics at ~1017; side tab / full-window Sing view), `core/src/menu.rs` (Microphone…, Karaoke recordings).

Sing view: big lit lyrics (`core/src/sing.rs`), pitch lane under them (guide bars + live pitch line), mic meter, bar: Key (shows "Key: A minor", picker), Transpose (− / value / +), Auto-tune (on/off, Strength, Humanize), Reverb, Guide voice (off → full), Mic level, Record. First Sing asks Headphones / Speakers once. End of song: score card with best. Not split → the first tap splits, ring shows progress, then starts.
- [ ] `RADIANCE_SHOT` shots: Sing view (singing, howl warning, mic lost, not split yet, score card), Microphone dialog, recordings list — at laptop, small window and full screen. Look at each.
- [ ] Commit `app: Sing view, Microphone settings, Karaoke recordings`.

### Finish

- [ ] Linux check on the laptop (light GUI, nice 19, one at a time) with any mic: shots + a 30 s recording.
- [ ] ribs03 (ask in a dialog first; idle ≥ 5 min, no game, HOLD/GUILOCK): Windows build from the ribs02 VM pipeline, AIR on ASIO, measured delay screenshot, a recording played back, CPU numbers.
- [ ] FEATURES.md rows (Sing with the mic, auto-tune in the song's key, transpose, pitch line, score, recordings), CHANGELOG, How to Use It entry; regular PR; Board #1758 comment.
- [ ] The owner sings a song on ribs03 and approves the sound: that is "done". Release only through `app-release`'s dialog.

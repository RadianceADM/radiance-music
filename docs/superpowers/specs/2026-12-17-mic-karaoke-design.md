# Real karaoke: sing into your mic, auto-tuned to the song's key

Owner, 2026-12-17: "gumawa ng karaoke mode talaga na pede magamit ang mic ko. may interface ako sa ribs03
m audio air and mic. dapat ma aayos yung key ng auto tune." Dialog the same day:
- **Where first:** the computer app (Linux + Windows, one Rust/GStreamer engine). It runs on ribs03 today.
- **Auto-tune key:** found by the app from the song (follows a transpose), with a key picker to correct it,
  **plus Humanize and Reverb** on the voice.
- **Extras (all four):** transpose the song, record your singing, a pitch line under the lyrics, a score.

## Why

Today "karaoke" only takes the vocals out (`core/src/mix.rs` `Voice::NoVocals`). No app listens to a mic.
The owner has an M-Audio AIR interface and a mic on ribs03 and wants to actually sing: hear himself through the
app with auto-tune that lands on the right notes for the song, see how close he is, and keep a recording.
Success: on ribs03, pick the AIR's input once, open a song, tap Sing, and sing with a tuned, reverbed voice
that feels immediate (no echo-like delay), the right key shown, a score at the end, a recording saved.

## What exists today (found 2026-12-17)

- Player: `engine/src/player.rs`, GStreamer `audiomixer` of the song's parts → `identity name=fx` (song
  effects: low cut, high cut, reverb in `engine/src/fx.rs`/`effects.rs`) → `wasapisink` (Windows) /
  `pulsesink` (Linux).
- Parts: every song can be split (4 parts with Demucs, or 2: `music` + `vocals`); liked songs split by
  themselves. The **Vocals part is the guide melody** for the pitch line and the score.
- Word-timed lyrics (MMS) and the lit-line logic in `core/src/sing.rs`.
- ribs03's GStreamer bundle (`packaging/windows/ribs03/gst-plugins.txt`) has `asio`, `wasapi`,
  `directsoundsrc`, `audiomixer`, `level`, `spectrum`, `wavenc`, `flac`, `opus`; **no `soundtouch`**
  (no ready pitch shifter), no `wasapi2`.
- The Windows beta (WinUI) uses the same engine through `ffi`, so DSP written in the engine reaches it later.

## Goals

1. **Mic in:** choose input device and channel (the AIR's input 1 or 2, mono) and input level, saved.
   Windows: ASIO first (the AIR's own driver, lowest delay), WASAPI if no ASIO driver. Linux: PipeWire.
2. **Hear yourself through the app** with the voice chain below, mic-to-ear delay ≤ 20 ms on ASIO (shown in
   Settings as measured). A "Hear myself" switch off = the interface's own direct monitor is used and the
   effects go only into the recording.
3. **Voice chain:** gate (quiet when not singing) → low cut → **auto-tune** → **reverb** → level.
4. **Auto-tune:** pitch found live, pulled to the nearest note of the song's scale. Controls:
   - **Key:** found from the song (shown "Key: A minor"), follows the transpose; a picker (12 roots ×
     major/minor, plus "All notes") to correct it; a correction is kept for that song.
   - **Strength / speed:** gentle (natural) to hard (robotic snap).
   - **Humanize:** keeps the singer's vibrato and slides on long notes, so it doesn't sound like a machine.
   - Off switch.
5. **Voice reverb:** its own amount (separate from the song's Reverb setting).
6. **Transpose the song:** −6 to +6 semitones on the music (and guide), and the key/auto-tune follow.
7. **Pitch line:** under the lyrics, the guide melody as bars (from the Vocals part, worked out once per song
   and kept) and your live pitch as a moving line; octave doesn't matter (a man singing a woman's song an
   octave down counts as on pitch).
8. **Score:** each line and the whole song, 0–100: on pitch (within ~50 cents, octave-folded) and singing
   when the guide sings. Shown at the end, with your best for that song.
9. **Record:** a Record button; saves your processed voice mixed with the music (FLAC) to
   `Music/Radiance Music/Karaoke/<artist> - <title> <date>.flac`, the voice lined up with the music (input
   delay taken out); a Karaoke recordings list to play, open the folder, delete (to the Trash).
10. Sing needs the song split; if it isn't, the first tap splits it (as the phone's karaoke button does).

## Non-goals (now)

- Phone, iPhone, Windows beta (later, from the same engine code).
- Two singers / duets, video recording, uploading recordings, online leaderboards.

## Anti-goals

- Crackles, dropouts or a growing delay in the mic path, or the song stuttering because of it.
- Feedback squeal: with speakers (not headphones) the app warns once and starts with Hear myself off.
- The voice leaving the computer (no network use at all for the mic).
- Changing how the app sounds when Sing is off.

## Approaches considered

| Approach | Trade-off | Pick |
|---|---|---|
| **A. Own Rust DSP in the engine** (pitch detection YIN/MPM, voice pitch shift by PSOLA, key finding from a chroma profile), fed by GStreamer `appsink`/`appsrc` or a small Rust GStreamer element | full control of latency and sound; reused by the beta/phone later; no new licences | **picked** |
| B. GStreamer/LADSPA plugins (e.g. an autotune LV2 plugin, `soundtouch`) | less code, but not in the Windows bundle, uneven quality, can't follow the song's key | rejected |
| C. Leave the mic to a separate app (e.g. the interface's software) | no work, but no key, no score, no recording | doesn't do what he asked |

**Transpose of the music** needs a polyphonic pitch shifter: either add `soundtouch` (LGPL) to the Windows
bundle and Linux packages, or a Rust phase vocoder in the engine. Builder measures both on a real song and
picks the cleaner one at equal CPU; the voice uses PSOLA either way (best for one voice).

## Design notes

- **Two pipelines:** the song's (unchanged until transposed) and a live mic pipeline
  (`asiosrc`/`wasapisrc low-latency`/`pulsesrc` → voice chain → output). On Windows the mic output goes to the
  same device as the song; ASIO in and out when the AIR is the output device.
- **Clock:** voice processing works on small blocks (≤ 128 samples at 48 kHz on ASIO); pitch detection may
  look ahead ≤ 5 ms. Never resync the voice by jumping.
- **Key finding:** chroma of the music part (or the whole song if not split), Krumhansl–Schmuckler key
  profiles; computed once per song and kept with the song's parts; transpose shifts it.
- **Guide melody:** pitch track of the Vocals part (YIN with voicing), notes merged, kept as a small file
  beside the parts.
- **Score timing:** the measured input delay is taken out before comparing.
- **Screen:** "Sing" (leading mic icon) on Now Playing beside Lyrics opens Sing view: big lyrics, the pitch
  line, a mic meter, and a bar with Key, Transpose, Auto-tune (strength, Humanize), Reverb, Mic level,
  Record. Every control has a leading icon, rounded, the app's own look. Settings › Microphone: input
  device, channel, Hear myself, measured delay, Test (hear yourself for 5 s).
- Window sizes: laptop, small window, full screen (TV/projector).

## Checks

- Engine unit tests on ribs02: pitch detection on synthetic tones and a sung clip (±10 cents); auto-tune on a
  sliding tone lands on scale notes; key finding on 10 songs with known keys (≥ 8 right, the others a relative
  or fifth); transpose keeps duration and pitch within ±5 cents; score of the Vocals part against itself ≥ 95.
- CPU: Sing on with all effects ≤ 10 % of one core more than playing alone (ribs03 and the laptop).
- ribs03, with the owner's AIR and mic (GUI rules: idle ≥ 5 min, no game, HOLD/GUILOCK, ask before each GUI
  batch): measured delay on ASIO, a recording made and played back, screenshots of Sing view at three sizes.
- The owner sings a song and judges the sound: that is the "done" check.

## Calls made after the builder check (mine, 2026-12-17; the owner can overrule)

- **Delay:** the 20 ms is the sound path (mic in → ear) on ASIO and is firm. The pitch estimate may trail the
  sound (the shifter uses the last estimate), so correction reacts within ~20–30 ms on low voices; the
  audio itself is never held back for it. WASAPI and PipeWire: as low as the driver allows, shown in Settings.
- **The guide voice:** Sing starts with the vocals off and a Guide voice slider (off → full), like the phone's
  press-and-slide. The recording = your voice + the music as heard (the guide at its level, transposed if so).
- **Delay used for score and recording:** from the driver's reported in + out latency, plus a "Line up my
  voice" nudge (± 100 ms) in Settings › Microphone; no loopback cable needed.
- **Linux:** in scope and checked on the laptop with any mic (light GUI test); ribs03 is the done-check.
- **ASIO missing or unusable:** WASAPI only for the first version, with the delay it gets, said in Settings.
- **Speakers vs headphones:** asked once on the first Sing ("Headphones" / "Speakers"); Speakers starts with
  Hear myself off.

## Owner's answers on listening (dialog 2026-12-17)

"3 pero dapat maiwasan ang feedback noise tsaka dapat wala latency":
- **Output is chosen in Settings › Microphone**; the AIR is the default whenever it's connected. In Sing the
  song and the voice go out together on the chosen output (ASIO when it's the AIR).
- **No feedback noise, whatever the output:** besides the first-Sing Headphones/Speakers question, the voice
  chain gets a **howl guard**: it watches for a steady growing tone (feedback building), notches that
  frequency within ~100 ms and, if it keeps growing, ducks the voice and says "Feedback: move the mic away
  or turn the speakers down". Checked with a test that feeds the output back into the input.
- **No latency the singer can hear:** on the AIR via ASIO the sound path stays ≤ 10 ms target (20 ms the
  most). When the chosen output can't get there (PC speakers over WASAPI), Sing says so and offers
  **Use the interface's monitor**: the AIR's direct monitor gives the dry voice with zero delay and the
  auto-tune/reverb go into the recording only.

## Left to the builder

Block sizes, the DSP algorithms' details within the targets above, the score's weights, file layout of the
kept key/guide data, exact copy (English + Filipino), the transpose shifter choice (by measurement).

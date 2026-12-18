//! Sing (#1758): the mic, its voice chain (radiance_core::karaoke) and what goes with it.

pub mod mic;
pub mod record;
pub mod session;
pub mod transpose;

use std::path::{Path, PathBuf};

use radiance_core::karaoke::guide::{self, GuideNote};
use radiance_core::karaoke::key::Key;

/// What Sing needs of a song: its key (as found, or as the singer fixed it) and its guide melody.
#[derive(Clone, Debug, PartialEq)]
pub struct SongForSing {
    pub key: Key,
    /// The singer chose the key with the key picker.
    pub fixed: bool,
    pub guide: Vec<GuideNote>,
}

/// The folder Sing keeps its songs' guide melodies in (the app's data folder; never the music folder).
fn sing_dir() -> PathBuf {
    gst::glib::user_data_dir().join("radiance-music").join("sing")
}

/// A song's guide file in `dir` (its key made safe for a file name).
fn guide_in(dir: &Path, song_key: &str) -> PathBuf {
    let safe: String = song_key.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    dir.join(format!("{safe}.guide.json"))
}

/// Where a song's guide melody is kept.
pub fn guide_file(song_key: &str) -> PathBuf {
    guide_in(&sing_dir(), song_key)
}

/// The song's key and guide, found from its Music and Vocals parts the first time (a few seconds) and kept.
pub fn prepare(song_key: &str, music: &Path, vocals: &Path) -> Result<SongForSing, String> {
    let s = prepare_in(&sing_dir(), crate::db::sing_key(song_key), song_key, music, vocals)?;
    if crate::db::sing_key(song_key).is_none() {
        crate::db::set_sing_key(song_key, s.key.root, s.key.minor, false);
    }
    Ok(s)
}

/// prepare, keeping the guide in `dir`, with the key kept for the song so far (root, minor, fixed).
fn prepare_in(dir: &Path, kept: Option<(u8, bool, bool)>, song_key: &str, music: &Path, vocals: &Path) -> Result<SongForSing, String> {
    let file = guide_in(dir, song_key);
    let mono = |p: &Path| -> Result<Vec<f32>, String> { Ok(crate::audio_io::decode(p)?.chunks_exact(2).map(|f| (f[0] + f[1]) * 0.5).collect()) };
    let guide = match std::fs::read_to_string(&file) {
        Ok(text) => guide::from_json(&text),
        Err(_) => {
            let notes = guide::guide_melody(&mono(vocals)?, crate::audio_io::RATE as u32);
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            std::fs::write(&file, guide::to_json(&notes)).map_err(|e| e.to_string())?;
            notes
        }
    };
    let (key, fixed) = match kept {
        Some((root, minor, fixed)) => (Key { root, minor }, fixed),
        None => (radiance_core::karaoke::key::find_key(&mono(music)?, crate::audio_io::RATE as u32), false),
    };
    Ok(SongForSing { key, fixed, guide })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    const RATE: u32 = 44_100;

    fn wav(path: &Path, mono: &[f32]) {
        let mut b = Vec::new();
        let data = (mono.len() * 2) as u32;
        b.extend(b"RIFF");
        b.extend((36 + data).to_le_bytes());
        b.extend(b"WAVEfmt ");
        b.extend(16u32.to_le_bytes());
        b.extend(1u16.to_le_bytes());
        b.extend(1u16.to_le_bytes());
        b.extend(RATE.to_le_bytes());
        b.extend((RATE * 2).to_le_bytes());
        b.extend(2u16.to_le_bytes());
        b.extend(16u16.to_le_bytes());
        b.extend(b"data");
        b.extend(data.to_le_bytes());
        for v in mono {
            b.extend(((v.clamp(-1.0, 1.0) * 32_000.0) as i16).to_le_bytes());
        }
        std::fs::write(path, b).unwrap();
    }

    fn tones(midis: &[&[f32]], each: f32) -> Vec<f32> {
        let n = (each * RATE as f32) as usize;
        midis
            .iter()
            .flat_map(|chord| {
                (0..n).map(move |i| {
                    let t = i as f32 / RATE as f32;
                    chord.iter().map(|m| {
                        let f = 440.0 * 2f32.powf((m - 69.0) / 12.0);
                        (1..5).map(|h| (TAU * f * h as f32 * t).sin() / h as f32).sum::<f32>()
                    }).sum::<f32>() * 0.08
                })
            })
            .collect()
    }

    #[test]
    fn a_song_is_prepared_once_and_kept() {
        let dir = std::env::temp_dir().join(format!("radiance-prepare-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let keep = dir.join("sing");
        let (music, vocals) = (dir.join("song.music.wav"), dir.join("song.vocals.wav"));
        // C – F – G7 – C, and a voice singing E, G, C over it
        wav(&music, &tones(&[&[48.0, 60.0, 64.0, 67.0], &[53.0, 60.0, 65.0, 69.0], &[55.0, 59.0, 62.0, 65.0, 67.0], &[48.0, 60.0, 64.0, 67.0, 72.0]], 1.0));
        wav(&vocals, &tones(&[&[64.0], &[67.0], &[72.0]], 0.8));
        let s = prepare_in(&keep, None, "yt:prep", &music, &vocals).unwrap();
        assert_eq!((s.key, s.fixed), (Key { root: 0, minor: false }, false));
        assert_eq!(s.guide.iter().map(|n| n.midi.round() as i32).collect::<Vec<_>>(), [64, 67, 72]);
        assert!(guide_in(&keep, "yt:prep").exists());
        // kept: the parts aren't read again (they're gone now), the key as kept for the song
        std::fs::remove_file(&music).unwrap();
        std::fs::remove_file(&vocals).unwrap();
        assert_eq!(prepare_in(&keep, Some((0, false, false)), "yt:prep", &music, &vocals).unwrap(), s);
        // the singer's own key
        let fixed = prepare_in(&keep, Some((9, true, true)), "yt:prep", &music, &vocals).unwrap();
        assert_eq!((fixed.key, fixed.fixed), (Key { root: 9, minor: true }, true));
    }
}

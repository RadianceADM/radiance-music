//! The fast two-part split (#43, owner 2026-11-05: Split asks "Music + Vocals (fast)" or "Four
//! parts"): Spleeter's two-part model (Deezer's 2 stems, as ONNX), the one the phone runs since
//! 0.5.17, inside the app: no Python. As Spleeter does it (ribs02 split-bench/spleeter_ort.py):
//! the song's spectrum (4096-sample frames, 1024 apart, a Hann window); the two models see its
//! loudness in the lower 1024 bins, 512 frames at a time, and each says how much of every bin is
//! the voice and how much the rest; the shares (squared, so they add up to 1) shape the song's own
//! spectrum into Vocals and Music, the higher bins taking each frame's average share. Vocals and
//! Music add up to the song. Block by block from reading to writing: a song is never held whole
//! (a mix can be an hour; the app plays music meanwhile). The signal processing is core's
//! (radiance_core::spleeter), shared with the web player.

use std::path::Path;
use std::sync::Mutex;

use ort::environment::Environment;
use ort::session::{builder::GraphOptimizationLevel, Session};
use ort::value::Tensor;

pub use radiance_core::spleeter::{frames, separate, shares, Emit, Feed, Run, F, H, N, T};

use crate::audio_io::{OggWriter, Reader, RATE};

/// The two models' files (in two_part.rs' folder).
pub const VOCALS: &str = "vocals.fp16.onnx";
pub const MUSIC: &str = "accompaniment.fp16.onnx";

/// ONNX Runtime allows one environment per program: made at the first split that works, kept.
static ENV: Mutex<Option<&'static Environment>> = Mutex::new(None);

fn environment(runtime: &Path) -> Result<&'static Environment, String> {
    let mut env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(e) = *env {
        return Ok(e);
    }
    #[cfg(windows)]
    load_c_runtime(runtime.parent().unwrap_or(Path::new(".")))?;
    let made = ort::init_from(runtime).map_err(|e| format!("ONNX Runtime: {e}"))?.build().map_err(|e| format!("ONNX Runtime: {e}"))?;
    let made: &'static Environment = Box::leak(Box::new(made));
    *env = Some(made);
    Ok(made)
}

/// Windows: the Visual C++ runtime ONNX Runtime needs, from its folder (two_part.rs fetched it),
/// before ONNX Runtime: a DLL's needs are found by name among what's loaded already, so a PC
/// without the Visual C++ runtime installed works too.
#[cfg(windows)]
fn load_c_runtime(dir: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::LibraryLoader::{LoadLibraryExW, LOAD_WITH_ALTERED_SEARCH_PATH};
    for name in crate::two_part::C_RUNTIME {
        let path: Vec<u16> = dir.join(name).as_os_str().encode_wide().chain([0]).collect();
        // kept loaded for the program's life (ONNX Runtime uses it from now on)
        let module = unsafe { LoadLibraryExW(path.as_ptr(), std::ptr::null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH) };
        if module.is_null() {
            return Err(format!("the Visual C++ runtime ({name}) couldn't be loaded: {}", std::io::Error::last_os_error()));
        }
    }
    Ok(())
}

fn session(env: &Environment, model: &Path, threads: usize) -> Result<Session, String> {
    let name = model.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let fail = |e: String| format!("the model {name}: {e}");
    // (no spinning: while one model runs, the other's threads sleep)
    let mut b = Session::builder(env)
        .map_err(|e| fail(e.to_string()))?
        .with_optimization_level(GraphOptimizationLevel::Level3)
        .map_err(|e| fail(e.to_string()))?
        .with_intra_threads(threads)
        .map_err(|e| fail(e.to_string()))?
        .with_inter_threads(1)
        .map_err(|e| fail(e.to_string()))?
        .with_intra_op_spinning(false)
        .map_err(|e| fail(e.to_string()))?
        .with_memory_pattern(false)
        .map_err(|e| fail(e.to_string()))?;
    b.commit_from_file(model).map_err(|e| fail(e.to_string()))
}

/// One model's answer for a block: its output, as the loudness it was given is shaped.
fn answer(session: &mut Session, mag: &[f32]) -> Result<Vec<f32>, String> {
    let input = Tensor::from_array(([2usize, 1, T, F], mag.to_vec())).map_err(|e| e.to_string())?;
    let outputs = session.run(ort::inputs![input]).map_err(|e| e.to_string())?;
    let (_, y) = outputs[0].try_extract_tensor::<f32>().map_err(|e| e.to_string())?;
    Ok(y.to_vec())
}

/// Splits `song` into `out` (made if missing) as vocals.ogg and music.ogg; their names.
/// `runtime`: ONNX Runtime's library; `models`: the folder with [VOCALS] and [MUSIC]. When ONNX
/// Runtime or a model won't load, its files are checked again (two_part::check_again): a damaged
/// one goes, and comes again before the next split.
pub fn split(runtime: &Path, models: &Path, song: &Path, out: &Path, threads: usize, report: &dyn Fn(f64)) -> Result<Vec<String>, String> {
    let loaded = environment(runtime).and_then(|env| Ok((session(env, &models.join(VOCALS), threads)?, session(env, &models.join(MUSIC), threads)?)));
    let (mut voice, mut rest) = loaded.inspect_err(|_| crate::two_part::check_again())?;
    report(0.02);
    let mut reader = Reader::open(song)?;
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let mut vocals = OggWriter::create(&out.join("vocals.ogg"))?;
    let mut music = OggWriter::create(&out.join("music.ogg"))?;
    let samples = {
        let length = std::cell::Cell::new(None::<f64>);
        let mut feed = || {
            let piece = reader.next();
            if length.get().is_none() {
                length.set(reader.seconds().map(|s| s * RATE as f64));
            }
            piece
        };
        let mut run = |mag: &[f32]| Ok((answer(&mut voice, mag)?, answer(&mut rest, mag)?));
        let mut emit = |v: &[f32], m: &[f32]| {
            vocals.push(v)?;
            music.push(m)
        };
        separate(&mut feed, &mut run, &mut emit, &|done| {
            if let Some(all) = length.get().filter(|a| *a > 0.0) {
                report(0.02 + 0.95 * (done as f64 / all).min(1.0));
            }
        })?
    };
    if samples < RATE {
        return Err("the song is shorter than a second".into());
    }
    vocals.finish()?;
    music.finish()?;
    report(1.0);
    Ok(vec!["vocals.ogg".into(), "music.ogg".into()])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio_io::RATE;

    /// How close `b` is to `a`, in dB (higher is closer).
    fn closeness(a: &[f32], b: &[f32]) -> f64 {
        let s: f64 = a.iter().map(|v| (*v as f64).powi(2)).sum();
        let e: f64 = a.iter().zip(b).map(|(x, y)| (*x as f64 - *y as f64).powi(2)).sum();
        10.0 * (s / e.max(1e-30)).log10()
    }

    /// Some music-like sound: a few tones and a little noise.
    fn song(n: usize, seed: u32) -> Vec<f32> {
        let mut r = seed;
        (0..n)
            .map(|i| {
                r = r.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let t = i as f32 / RATE as f32;
                0.3 * (2.0 * std::f32::consts::PI * 220.0 * t).sin() + 0.2 * (2.0 * std::f32::consts::PI * 1310.0 * t).sin() + 0.05 * ((r >> 8) as f32 / (1u32 << 24) as f32 - 0.5)
            })
            .collect()
    }

    /// The song fed `chunk` frames at a time; the parts as they came (each channel), how many
    /// times they came, and how much of the song had been read when they first came.
    struct Got {
        vocals: [Vec<f32>; 2],
        music: [Vec<f32>; 2],
        emits: usize,
        read_at_first: usize,
    }

    fn split_fed(l: &[f32], r: &[f32], chunk: usize, run: &mut Run) -> Result<Got, String> {
        let x: Vec<f32> = l.iter().zip(r).flat_map(|(a, b)| [*a, *b]).collect();
        let read = std::cell::Cell::new(0usize);
        let mut feed = || -> Result<Vec<f32>, String> {
            let at = read.get();
            let end = (at + 2 * chunk).min(x.len());
            read.set(end);
            Ok(x[at..end].to_vec())
        };
        let mut got = Got { vocals: [vec![], vec![]], music: [vec![], vec![]], emits: 0, read_at_first: 0 };
        let mut emit = |v: &[f32], m: &[f32]| -> Result<(), String> {
            assert_eq!(v.len(), m.len());
            if got.emits == 0 {
                got.read_at_first = read.get() / 2;
            }
            got.emits += 1;
            for (i, s) in v.iter().enumerate() {
                got.vocals[i % 2].push(*s);
            }
            for (i, s) in m.iter().enumerate() {
                got.music[i % 2].push(*s);
            }
            Ok(())
        };
        let n = separate(&mut feed, run, &mut emit, &|_| {})?;
        assert_eq!(n, l.len());
        Ok(got)
    }

    /// A "model" that hears the voice in the low bins and the rest above.
    fn low_is_voice(mag: &[f32]) -> Result<(Vec<f32>, Vec<f32>), String> {
        let v = mag.iter().enumerate().map(|(i, m)| if i % F < 100 { *m } else { 0.1 * m }).collect();
        let a = mag.iter().enumerate().map(|(i, m)| if i % F < 100 { 0.2 * m } else { *m }).collect();
        Ok((v, a))
    }

    #[test]
    fn the_shares_add_up_to_one() {
        let (v, a) = shares(&[0.0, 1.0, 3.0, 0.2], &[0.0, 1.0, 1.0, 5.0]);
        for (x, y) in v.iter().zip(&a) {
            assert!((x + y - 1.0).abs() < 1e-6, "{x} + {y}");
        }
        assert!((v[1] - 0.5).abs() < 1e-6);
        assert!((v[2] - 0.9).abs() < 1e-6, "3² / (3² + 1²)");
    }

    #[test]
    fn vocals_and_music_add_up_to_the_song() {
        let n = RATE * 7 / 2; // more than one block of 512 frames
        let (l, r) = (song(n, 1), song(n, 2));
        // whatever pieces the song comes in
        for chunk in [4096, 777, 100_000] {
            let got = split_fed(&l, &r, chunk, &mut low_is_voice).unwrap();
            for ch in 0..2 {
                assert_eq!(got.vocals[ch].len(), n);
                let sum: Vec<f32> = got.vocals[ch].iter().zip(&got.music[ch]).map(|(a, b)| a + b).collect();
                let x = if ch == 0 { &l } else { &r };
                let db = closeness(x, &sum);
                assert!(db > 60.0, "chunk {chunk}, channel {ch}: the parts are {db:.1} dB from the song");
            }
            // and they're really split: the 220 Hz tone (low bins) is mostly in Vocals
            let power = |v: &[f32]| v.iter().map(|s| (*s as f64).powi(2)).sum::<f64>();
            assert!(power(&got.vocals[0]) > power(&got.music[0]), "the low tone went to the voice");
        }
    }

    /// A long song is never held whole (owner's 14 GB laptop; a mix can be an hour): the parts
    /// come out block by block while the song is still being read.
    #[test]
    fn the_parts_come_out_while_the_song_is_still_being_read() {
        let n = RATE * 40;
        let (l, r) = (song(n, 6), song(n, 7));
        let got = split_fed(&l, &r, 8192, &mut low_is_voice).unwrap();
        assert!(got.emits >= 3, "came {} times", got.emits);
        assert!(got.read_at_first < n / 2, "the first parts came after {} of {n} samples were read", got.read_at_first);
    }

    #[test]
    fn all_voice_gives_the_song_back_as_vocals() {
        let x = song(RATE, 3);
        let mut run = |mag: &[f32]| -> Result<(Vec<f32>, Vec<f32>), String> { Ok((mag.to_vec(), vec![0.0; mag.len()])) };
        let got = split_fed(&x, &x, 5000, &mut run).unwrap();
        assert!(closeness(&x, &got.vocals[1]) > 60.0);
        assert!(got.music[1].iter().all(|s| s.abs() < 1e-3));
    }

    #[test]
    fn a_wrong_answer_from_the_model_is_an_error() {
        let x = vec![0.0; RATE];
        let mut run = |_: &[f32]| -> Result<(Vec<f32>, Vec<f32>), String> { Ok((vec![0.0; 3], vec![0.0; 3])) };
        assert!(split_fed(&x, &x, 4096, &mut run).is_err());
    }

    /// A whole song through the real split (reading, both models, both Ogg files), for measuring
    /// it: RADIANCE_SPLEETER_CHECK=DIR as below and RADIANCE_SPLEETER_SONG=FILE.
    #[test]
    #[ignore]
    fn the_real_split_of_a_whole_song() {
        let (Some(dir), Some(song)) = (std::env::var_os("RADIANCE_SPLEETER_CHECK"), std::env::var_os("RADIANCE_SPLEETER_SONG")) else { return };
        let dir = std::path::PathBuf::from(dir);
        let runtime = ["libonnxruntime.so", "onnxruntime.dll"].iter().map(|n| dir.join(n)).find(|p| p.exists()).expect("the runtime");
        let out = std::env::temp_dir().join(format!("radiance-spleeter-song-{}", std::process::id()));
        let started = std::time::Instant::now();
        let names = split(&runtime, &dir, std::path::Path::new(&song), &out, 4, &|_| {}).unwrap();
        assert_eq!(names, ["vocals.ogg", "music.ogg"]);
        for n in &names {
            assert!(std::fs::metadata(out.join(n)).unwrap().len() > 10_000);
        }
        eprintln!("split in {:.1} s", started.elapsed().as_secs_f64());
        let _ = std::fs::remove_dir_all(&out);
    }

    /// The real models: run with RADIANCE_SPLEETER_CHECK=DIR holding libonnxruntime.so (or
    /// onnxruntime.dll) and the two models (two_part.rs' folder will do). The parts must add up to
    /// the song; with clip.wav (44.1 kHz stereo) and the Python reference's vocals.f32 / music.f32
    /// (ribs02 split-bench/spleeter_ort.py, interleaved) there too, they must match it.
    #[test]
    #[ignore]
    fn the_real_models_split_a_song() {
        let Some(dir) = std::env::var_os("RADIANCE_SPLEETER_CHECK").map(std::path::PathBuf::from) else { return };
        let runtime = ["libonnxruntime.so", "onnxruntime.dll"].iter().map(|n| dir.join(n)).find(|p| p.exists()).expect("the runtime");
        let env = environment(&runtime).unwrap();
        let (mut voice, mut rest) = (session(env, &dir.join(VOCALS), 4).unwrap(), session(env, &dir.join(MUSIC), 4).unwrap());
        let (l, r): (Vec<f32>, Vec<f32>) = if dir.join("clip.wav").exists() {
            crate::audio_io::decode(&dir.join("clip.wav")).unwrap().chunks_exact(2).map(|f| (f[0], f[1])).unzip()
        } else {
            (song(RATE * 20, 4), song(RATE * 20, 5))
        };
        let started = std::time::Instant::now();
        let mut run = |mag: &[f32]| Ok((answer(&mut voice, mag)?, answer(&mut rest, mag)?));
        let got = split_fed(&l, &r, 4096, &mut run).unwrap();
        let took = started.elapsed().as_secs_f64();
        let both = |p: &[Vec<f32>; 2]| -> Vec<f32> { p[0].iter().zip(&p[1]).flat_map(|(a, b)| [*a, *b]).collect() };
        let (v, m) = (both(&got.vocals), both(&got.music));
        let x: Vec<f32> = l.iter().zip(&r).flat_map(|(a, b)| [*a, *b]).collect();
        let whole = closeness(&x, &v.iter().zip(&m).map(|(a, b)| a + b).collect::<Vec<f32>>());
        eprintln!("{took:.1} s for {:.0} s; parts vs song {whole:.1} dB", l.len() as f64 / RATE as f64);
        assert!(whole > 40.0);
        // Windows: ONNX Runtime runs on the Visual C++ runtime from its own folder, not the PC's
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW};
            for name in crate::two_part::C_RUNTIME {
                let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
                let module = unsafe { GetModuleHandleW(wide.as_ptr()) };
                assert!(!module.is_null(), "{name} is loaded");
                let mut buf = [0u16; 1024];
                let n = unsafe { GetModuleFileNameW(module, buf.as_mut_ptr(), buf.len() as u32) } as usize;
                let file = String::from_utf16_lossy(&buf[..n]).to_lowercase();
                eprintln!("{name}: {file}");
                assert!(file.starts_with(&dir.to_string_lossy().to_lowercase()), "{name} from {file}");
            }
        }
        if dir.join("vocals.f32").exists() {
            let read = |name: &str| -> Vec<f32> { std::fs::read(dir.join(name)).unwrap().chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect() };
            let (rv, rm) = (read("vocals.f32"), read("music.f32"));
            assert_eq!(v.len(), rv.len(), "as long as the reference");
            let (dv, dm) = (closeness(&rv, &v), closeness(&rm, &m));
            eprintln!("vocals {dv:.1} dB, music {dm:.1} dB from the reference");
            assert!(dv > 30.0 && dm > 30.0, "vocals {dv:.1} dB, music {dm:.1} dB");
        }
    }

    /// The desktop's parts of a song, raw, for the web player's comparison (card #1816):
    /// RADIANCE_SPLEETER_CHECK=DIR as above, RADIANCE_SPLEETER_SONG=FILE and
    /// RADIANCE_SPLEETER_DUMP=OUTDIR get vocals.f32 and music.f32 (interleaved stereo).
    #[test]
    #[ignore]
    fn the_real_split_dumped() {
        let var = |n: &str| std::env::var_os(n).map(std::path::PathBuf::from);
        let (Some(dir), Some(file), Some(out)) = (var("RADIANCE_SPLEETER_CHECK"), var("RADIANCE_SPLEETER_SONG"), var("RADIANCE_SPLEETER_DUMP")) else { return };
        let runtime = ["libonnxruntime.so", "onnxruntime.dll"].iter().map(|n| dir.join(n)).find(|p| p.exists()).expect("the runtime");
        let env = environment(&runtime).unwrap();
        let (mut voice, mut rest) = (session(env, &dir.join(VOCALS), 4).unwrap(), session(env, &dir.join(MUSIC), 4).unwrap());
        let mut reader = Reader::open(&file).unwrap();
        let (mut v, mut m) = (Vec::new(), Vec::new());
        let mut run = |mag: &[f32]| Ok((answer(&mut voice, mag)?, answer(&mut rest, mag)?));
        let mut emit = |a: &[f32], b: &[f32]| {
            v.extend(a.iter().flat_map(|s| s.to_le_bytes()));
            m.extend(b.iter().flat_map(|s| s.to_le_bytes()));
            Ok(())
        };
        separate(&mut || reader.next(), &mut run, &mut emit, &|_| {}).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join("vocals.f32"), v).unwrap();
        std::fs::write(out.join("music.f32"), m).unwrap();
    }
}

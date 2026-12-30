//! ONNX Runtime sends no usage reports (card #1826): the variable is set before anything can load it, and a split
//! under `strace` reaches nothing on the network.
//!
//! The network half runs with RADIANCE_SPLEETER_CHECK=DIR (libonnxruntime.so and the two models):
//! `cargo test -p radiance-engine --test onnx_quiet -- --ignored`. It needs `strace`, and keeps the process open
//! for a minute after the split, as a short run only queues its reports. RADIANCE_QUIET_CONTROL=1 leaves the variable
//! unset, to see that the recorder catches what the library then does (run that one without a network: `unshare -rn`).

use std::process::Command;
use std::time::Duration;

/// The first statement of the function that begins with `head`.
fn first_of<'a>(source: &'a str, head: &str) -> &'a str {
    let from = source.find(head).unwrap_or_else(|| panic!("no {head}"));
    source[from..].lines().skip(1).map(str::trim).find(|l| !l.is_empty() && !l.starts_with("//")).unwrap_or_default()
}

#[test]
fn the_variable_is_set_before_the_runtime_can_load() {
    radiance_engine::quiet_onnx_runtime();
    assert_eq!(std::env::var("ORT_DISABLE_TELEMETRY").as_deref(), Ok("1"));
    // each program says so before it does anything else
    let call = "radiance_engine::quiet_onnx_runtime();";
    let (app, ffi, server) = (include_str!("../../src/main.rs"), include_str!("../../ffi/src/lib.rs"), include_str!("../../rms/src/main.rs"));
    assert!(first_of(app, "fn main() -> glib::ExitCode").starts_with(call));
    for start in ["pub fn start(listener:", "pub fn start_native(listener:"] {
        assert!(first_of(ffi, start).starts_with(call), "{start}");
    }
    assert!(first_of(server, "fn main()").starts_with("std::env::set_var(\"ORT_DISABLE_TELEMETRY\", \"1\");"));
    assert!(include_str!("../../rms/Dockerfile").contains("ENV ORT_DISABLE_TELEMETRY=1"));
    assert!(include_str!("../../rms/install.sh").contains("echo \"ORT_DISABLE_TELEMETRY=1\""));
}

/// 8 s of two tones as a WAV file.
fn song(path: &std::path::Path) {
    let frames = 44_100u32 * 8;
    let mut w = Vec::new();
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + frames * 4).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    for v in [16u32, 0x0002_0001, 44_100, 176_400, 0x0010_0004] {
        w.extend_from_slice(&v.to_le_bytes());
    }
    w.extend_from_slice(b"data");
    w.extend_from_slice(&(frames * 4).to_le_bytes());
    for i in 0..frames {
        let t = i as f32 / 44_100.0;
        for hz in [220.0f32, 330.0] {
            w.extend_from_slice(&(((t * hz * std::f32::consts::TAU).sin() * 8000.0) as i16).to_le_bytes());
        }
    }
    std::fs::write(path, w).unwrap();
}

#[test]
#[ignore]
fn a_split_talks_to_no_one() {
    let Some(dir) = std::env::var_os("RADIANCE_SPLEETER_CHECK").map(std::path::PathBuf::from) else { return };
    let work = std::env::temp_dir().join(format!("radiance-onnx-quiet-{}", std::process::id()));
    std::fs::create_dir_all(&work).unwrap();
    if std::env::var_os("RADIANCE_QUIET_CHILD").is_some() {
        if std::env::var_os("RADIANCE_QUIET_CONTROL").is_none() {
            radiance_engine::quiet_onnx_runtime();
        }
        let wav = work.join("song.wav");
        song(&wav);
        radiance_engine::spleeter::split(&dir.join("libonnxruntime.so"), &dir, &wav, &work.join("out"), 2, &|_| {}).expect("a split");
        std::thread::sleep(Duration::from_secs(60));
        let _ = std::fs::remove_dir_all(&work);
        return;
    }
    let log = work.join("network.log");
    let ran = Command::new("strace")
        .args(["-f", "-e", "trace=network", "-o"])
        .arg(&log)
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", "a_split_talks_to_no_one", "--ignored"])
        .env_remove("ORT_DISABLE_TELEMETRY")
        .env("RADIANCE_QUIET_CHILD", "1")
        .status()
        .expect("strace");
    assert!(ran.success(), "the split ran");
    // any internet address, or asking the system's resolver for one
    let reached: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().filter(|l| ["AF_INET", "resolve", "nscd"].iter().any(|w| l.contains(w))).map(String::from).collect();
    let _ = std::fs::remove_dir_all(&work);
    assert!(reached.is_empty(), "the split reached out:\n{}", reached.iter().take(12).cloned().collect::<Vec<_>>().join("\n"));
}

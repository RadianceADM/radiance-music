//! How many copies are open (card #1815): the kind of install, the version and a
//! random code that changes every day, sent to the admin when the app has opened.
//! The admin answers 204 (send again in 5 minutes) or a live line on the hub
//! (hub.radianceph.com, Server-Sent Events), held open while the app runs, the
//! tray and minimised too; nothing on it is acted on. Nothing about the person,
//! the computer or the music. A copy built from source or run from elsewhere,
//! and test and screenshot runs, send nothing. Quiet and on its own thread:
//! nothing waits for it, and quitting closes the line with the process.

use std::fs;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};
use ureq::http::Uri;

use crate::net;
use crate::update::{self, Install};

/// A send's whole time: connecting, sending and the answer (opening a line too).
const LIMIT: Duration = Duration::from_secs(8);
/// How long it waits, and how long a line may say nothing (the hub writes a
/// comment line about every 15 seconds): no bytes for that long is a dead line.
#[derive(Clone, Copy)]
struct Turns {
    /// Between sends.
    every: Duration,
    /// Added at random, at most, after a line that didn't open or broke early
    /// (so a hub restart isn't hit by every app at once).
    spread: Duration,
    /// After the server ended a line whose ticket ran out: at random between these.
    again: (Duration, Duration),
    idle: Duration,
}

const TURNS: Turns = Turns {
    every: Duration::from_secs(5 * 60),
    spread: Duration::from_secs(60),
    again: (Duration::from_secs(1), Duration::from_secs(10)),
    idle: Duration::from_secs(60),
};
/// Manila is UTC+8 all year: the code's day, whatever the computer's time zone.
const MANILA: u64 = 8 * 3600;

/// Developer, test and screenshot runs set one of these.
const TEST_RUNS: [&str; 12] = [
    "RADIANCE_SHOT",
    "RADIANCE_SHOT_UPDATE",
    "RADIANCE_SILENT",
    "RADIANCE_DEV_ACTS",
    "RADIANCE_SETUP",
    "RADIANCE_SETUP_TEST",
    "RADIANCE_TEST_STALL",
    "RADIANCE_TEST_STUCK",
    "RADIANCE_UPDATE_FEED",
    "RADIANCE_UPDATE_AFTER_MS",
    "RADIANCE_PROFILE",
    "RADIANCE_RECORD",
];

/// The admin (RADIANCE_ONLINE_URL for tests: a fake server).
fn base() -> String {
    std::env::var("RADIANCE_ONLINE_URL").ok().filter(|s| !s.is_empty()).map(|s| s.trim_end_matches('/').to_string()).unwrap_or_else(|| "https://admin.radianceph.com".into())
}

/// Starts the sending, once in a process (both apps call it when they've opened).
pub fn start() {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    // never joined: quitting doesn't wait for it, and its sleep doesn't wake a sleeping computer
    let _ = std::thread::Builder::new().name("online-count".into()).spawn(|| {
        let Some(platform) = platform(&Install::here(), test_run(std::env::args().skip(1), |v| std::env::var_os(v).is_some())) else { return };
        run(&base(), platform, &version(&update::version_here()), &glib::user_data_dir().join("radiance-music/online.json"), TURNS);
    });
}

/// How a turn ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    /// Sent (204), or not sent: the normal turn.
    Turn,
    /// A line that didn't open, or broke early.
    Broke,
    /// The server ended the line: its ticket ran out.
    Expired,
}

fn run(base: &str, platform: &str, version: &str, file: &Path, turns: Turns) {
    let mut kept = load(file);
    let mut noted = false;
    let test_host = std::env::var_os("RADIANCE_ONLINE_URL").is_some().then_some(base);
    loop {
        let mut next = Next::Turn;
        let mut failed = false;
        // no secure random source: nothing is sent, the next turn tries again
        if let Some(code) = code(&mut kept, now(), file) {
            match send(base, &body(platform, version, &code)) {
                Ok(None) => {}
                Ok(Some(stream)) => {
                    next = if allowed(&stream, test_host) { listen(&stream, turns.idle) } else { Next::Broke };
                    failed = next == Next::Broke;
                }
                Err(()) => failed = true,
            }
        }
        if failed && !noted {
            noted = true;
            crate::log::note("online count: not counted just now (the next turn tries again)");
        }
        std::thread::sleep(wait(next, turns, random()));
    }
}

/// How long until the next send. `roll`: 0 to 1, at random.
fn wait(next: Next, t: Turns, roll: f64) -> Duration {
    match next {
        Next::Turn => t.every,
        Next::Broke => t.every + t.spread.mul_f64(roll),
        Next::Expired => t.again.0 + (t.again.1 - t.again.0).mul_f64(roll),
    }
}

fn random() -> f64 {
    let mut b = [0u8; 4];
    let _ = getrandom::fill(&mut b);
    u32::from_le_bytes(b) as f64 / u32::MAX as f64
}

/// A line's address the app follows: https on radianceph.com (or, in tests, the
/// stand-in's own host).
fn allowed(address: &str, test_base: Option<&str>) -> bool {
    let Ok(uri) = address.parse::<Uri>() else { return false };
    let Some(host) = uri.host().map(str::to_ascii_lowercase) else { return false };
    let ours = uri.scheme_str() == Some("https") && (host == "radianceph.com" || host.ends_with(".radianceph.com"));
    ours || test_base.and_then(|b| b.parse::<Uri>().ok()).is_some_and(|b| b.host().is_some_and(|h| h.eq_ignore_ascii_case(&host)))
}

/// Holds the line open, reading and dropping what comes, until it ends.
fn listen(address: &str, idle: Duration) -> Next {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .ip_family(ureq::config::IpFamily::Ipv4Only)
        .user_agent(net::USER_AGENT)
        .max_redirects(0) // never off the address that was checked
        .max_idle_connections(0)
        .input_buffer_size(8 * 1024)
        .output_buffer_size(2 * 1024)
        .timeout_connect(Some(LIMIT))
        .timeout_recv_response(Some(LIMIT))
        .timeout_per_read(Some(idle)) // a dead line (after sleep, say)
        .build()
        .into();
    let Ok(res) = agent.get(address).header("Accept", "text/event-stream").call() else { return Next::Broke };
    if res.status() != 200 {
        return Next::Broke;
    }
    let mut line = res.into_body().into_reader();
    let mut buf = [0u8; 256];
    loop {
        match line.read(&mut buf) {
            Ok(0) => break,
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return Next::Broke,
        }
    }
    // ended by the server: at the ticket's end, or before it (a restart, say)
    if expiry(address).is_some_and(|e| now() + 30 >= e) { Next::Expired } else { Next::Broke }
}

/// When the line's ticket runs out (unix seconds): "e" in the JSON before its
/// signature (radiance-hub's tickets: base64url JSON "." HMAC).
fn expiry(address: &str) -> Option<u64> {
    let ticket = address.split_once('?')?.1.split('&').find_map(|q| q.strip_prefix("t="))?;
    let (mut bytes, mut bits, mut have) = (Vec::new(), 0u32, 0);
    for c in ticket.split('.').next()?.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'-' => 62,
            b'_' => 63,
            _ => return None,
        };
        bits = (bits << 6 | v as u32) & 0xffff;
        have += 6;
        if have >= 8 {
            have -= 8;
            bytes.push((bits >> have) as u8);
        }
    }
    serde_json::from_slice::<Value>(&bytes).ok()?["e"].as_u64()
}

/// A developer, test or screenshot run: a switch like --shot (every one of the
/// apps' developer switches starts with "--"; a link doesn't), or a test variable.
fn test_run(args: impl IntoIterator<Item = String>, set: impl Fn(&str) -> bool) -> bool {
    args.into_iter().any(|a| a.starts_with("--") && a != "--gapplication-service") || TEST_RUNS.iter().any(|v| set(v))
}

/// The platform to send, None: this copy sends nothing.
fn platform(install: &Install, test_run: bool) -> Option<&'static str> {
    match install {
        Install::Other => None,
        _ if test_run => None,
        i => Some(i.platform()),
    }
}

/// The app's version as the admin takes it (2 to 4 numbers); one with a suffix
/// ("0.8.0-beta.11") is sent as the engine's plain version.
fn version(here: &str) -> String {
    let parts: Vec<&str> = here.split('.').collect();
    let plain = (2..=4).contains(&parts.len()) && parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    if plain { here.to_string() } else { update::current().to_string() }
}

/// The Manila day, counted from 1970.
fn day(now: u64) -> u64 {
    (now + MANILA) / 86_400
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

/// The code kept from before: (its day, the code).
fn load(file: &Path) -> Option<(u64, String)> {
    let v: Value = serde_json::from_str(&fs::read_to_string(file).ok()?).ok()?;
    let code = v["code"].as_str()?;
    let hex = code.len() == 32 && code.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    hex.then(|| Some((v["day"].as_u64()?, code.to_string())))?
}

/// Today's code: the one kept for today, else 16 new random bytes in hex, kept
/// over the old day's.
fn code(kept: &mut Option<(u64, String)>, now: u64, file: &Path) -> Option<String> {
    let today = day(now);
    if let Some((d, code)) = kept {
        if *d == today {
            return Some(code.clone());
        }
    }
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).ok()?;
    let code: String = b.iter().map(|x| format!("{x:02x}")).collect();
    if let Some(dir) = file.parent() {
        let _ = fs::create_dir_all(dir);
    }
    let _ = fs::write(file, json!({"day": today, "code": code}).to_string());
    *kept = Some((today, code.clone()));
    Some(code)
}

fn body(platform: &str, version: &str, code: &str) -> Value {
    json!({"platform": platform, "version": version, "code": code})
}

/// Ok: sent; with the line to hold open, if the admin gave one.
fn send(base: &str, body: &Value) -> Result<Option<String>, ()> {
    let mut res = net::agent().post(format!("{base}/api/music/online")).config().timeout_global(Some(LIMIT)).build().send_json(body).map_err(|_| ())?;
    if res.status() != 200 {
        return Ok(None);
    }
    let answer: Option<Value> = res.body_mut().with_config().limit(4096).read_json().ok();
    Ok(answer.and_then(|v| v["stream"].as_str().map(String::from)))
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::path::PathBuf;
    use std::sync::mpsc;
    use std::time::Instant;

    use super::*;

    fn file(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("radiance-online-{}-{name}/online.json", std::process::id()));
        let _ = fs::remove_file(&p);
        p
    }

    /// 2026-12-29 00:00:00 in Manila (16:00 UTC the day before).
    const MIDNIGHT: u64 = 1_798_473_600;

    #[test]
    fn a_new_code_at_manila_midnight_and_only_then() {
        assert_eq!(MIDNIGHT % 86_400, 16 * 3600);
        let file = file("day");
        let mut kept = None;
        let first = code(&mut kept, MIDNIGHT, &file).unwrap();
        assert!(first.len() == 32 && first.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')), "{first}");
        // all of that Manila day, the UTC midnight in it too
        for later in [1, 8 * 3600, 86_399] {
            assert_eq!(code(&mut kept, MIDNIGHT + later, &file).unwrap(), first);
        }
        let next = code(&mut kept, MIDNIGHT + 86_400, &file).unwrap();
        assert_ne!(next, first);
        assert_eq!(load(&file), Some((day(MIDNIGHT) + 1, next)), "the old day's is overwritten");
        assert_eq!(day(MIDNIGHT - 1), day(MIDNIGHT) - 1);
    }

    #[test]
    fn the_code_survives_a_restart() {
        let file = file("restart");
        let first = code(&mut load(&file), MIDNIGHT, &file).unwrap();
        assert_eq!(code(&mut load(&file), MIDNIGHT + 3600, &file).unwrap(), first);
        // a spoiled file: a new code
        fs::write(&file, r#"{"day": 1, "code": "me@example.com"}"#).unwrap();
        assert_eq!(load(&file), None);
    }

    #[test]
    fn the_platform_and_version_as_the_admin_takes_them() {
        let at = PathBuf::from("x");
        assert_eq!(platform(&Install::Windows(at.clone()), false), Some("windows"));
        assert_eq!(platform(&Install::Beta(at), false), Some("windows"));
        assert_eq!(platform(&Install::Tarball, false), Some("linux"));
        assert_eq!(platform(&Install::Flatpak, false), Some("flatpak"));
        assert_eq!(platform(&Install::Snap, false), Some("snap"));
        assert_eq!(version("0.7.26"), "0.7.26");
        assert_eq!(version("1.2.3.4"), "1.2.3.4");
        for odd in ["0.8.0-beta.11", "7", "1.2.3.4.5", "1..2", ""] {
            assert_eq!(version(odd), update::current(), "{odd}");
        }
    }

    #[test]
    fn built_from_source_and_test_runs_send_nothing() {
        assert_eq!(platform(&Install::Other, false), None);
        assert_eq!(platform(&Install::Tarball, true), None);
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let none = |_: &str| false;
        assert!(!test_run(args(&[]), none));
        assert!(!test_run(args(&["radiancemusic://join/abc"]), none));
        assert!(!test_run(args(&["--gapplication-service"]), none));
        for switch in ["--shot", "--play-test", "--behind", "--self-check", "--warm-up", "--probe-start", "--update-shot"] {
            assert!(test_run(args(&[switch, "x"]), none), "{switch}");
        }
        for var in TEST_RUNS {
            assert!(test_run(args(&[]), |v| v == var), "{var}");
        }
        // what a person's own run may carry: just updated, or looking into a problem
        assert!(!test_run(args(&[]), |v| v == update::AFTER_UPDATE || v == "RADIANCE_DEBUG" || v == "RADIANCE_NO_TRAY"));
    }

    const FAST: Turns = Turns { every: Duration::from_millis(400), spread: Duration::ZERO, again: (Duration::from_millis(50), Duration::from_millis(60)), idle: Duration::from_millis(500) };

    /// What the stand-in does with a request.
    enum Answer {
        Count,
        /// 200 with a stream address of its own, its ticket ending `0` seconds from now.
        Line(i64),
        /// The line: 200, a comment, then ended (`true`) or left silent.
        Open(bool),
        Refuse(u16),
    }

    /// A stand-in admin and hub: each request's text comes out, with when; the
    /// client's end of a silent line closing comes out as "closed".
    fn stand_in(answers: Vec<Answer>) -> (String, mpsc::Receiver<(String, Instant)>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let (tx, rx) = mpsc::channel();
        let me = address.clone();
        std::thread::spawn(move || {
            let mut answers = answers.into_iter();
            while let Ok((mut s, _)) = listener.accept() {
                let mut got = Vec::new();
                let mut buf = [0u8; 4096];
                loop {
                    let n = s.read(&mut buf).unwrap_or(0);
                    got.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&got);
                    // a GET has no body; a POST's is one flat JSON object
                    if n == 0 || text.split_once("\r\n\r\n").is_some_and(|(_, b)| text.starts_with("GET") || b.ends_with('}')) {
                        break;
                    }
                }
                let _ = tx.send((String::from_utf8_lossy(&got).to_string(), Instant::now()));
                let answer = answers.next().unwrap_or(Answer::Count);
                let head = |status: &str, more: &str| format!("HTTP/1.1 {status}\r\nConnection: close\r\n{more}\r\n");
                match answer {
                    Answer::Count => {
                        let _ = s.write_all(head("204 No Content", "").as_bytes());
                    }
                    Answer::Refuse(code) => {
                        let _ = s.write_all(head(&format!("{code} No"), "Content-Length: 0\r\n").as_bytes());
                    }
                    Answer::Line(ttl) => {
                        let json = json!({"stream": format!("{me}/music/stream?t={}", ticket(now().saturating_add_signed(ttl)))}).to_string();
                        let _ = s.write_all((head("200 OK", &format!("Content-Type: application/json\r\nContent-Length: {}\r\n", json.len())) + &json).as_bytes());
                    }
                    Answer::Open(end) => {
                        let _ = s.write_all(head("200 OK", "Content-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n").as_bytes());
                        let _ = s.write_all(b"6\r\n: hb\n\n\r\n");
                        if end {
                            let _ = s.write_all(b"0\r\n\r\n");
                        } else {
                            let tx = tx.clone();
                            std::thread::spawn(move || {
                                let _ = s.read(&mut [0u8; 16]);
                                let _ = tx.send(("closed".into(), Instant::now()));
                            });
                        }
                    }
                }
            }
        });
        (address, rx)
    }

    /// A ticket as the hub's, its signature a stand-in (only its end is read).
    fn ticket(e: u64) -> String {
        const ABC: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let json = format!(r#"{{"s":"online","p":1,"e":{e},"pl":"linux"}}"#);
        let mut out = String::new();
        for c in json.as_bytes().chunks(3) {
            let n = c.iter().enumerate().fold(0u32, |n, (i, b)| n | (*b as u32) << (16 - 8 * i));
            (0..=c.len()).for_each(|i| out.push(ABC[(n >> (18 - 6 * i) & 63) as usize] as char));
        }
        out + ".sig"
    }

    fn running(admin: &str, name: &str) -> PathBuf {
        let file = file(name);
        let (admin, at) = (admin.to_string(), file.clone());
        std::thread::spawn(move || run(&admin, "linux", "0.7.26", &at, FAST));
        file
    }

    fn next(got: &mpsc::Receiver<(String, Instant)>) -> (String, Instant) {
        got.recv_timeout(Duration::from_secs(10)).unwrap()
    }

    #[test]
    fn what_is_sent_is_the_contract_and_it_repeats() {
        let (admin, got) = stand_in(vec![]);
        let file = running(&admin, "send");
        let mut bodies = Vec::new();
        for _ in 0..2 {
            let (req, _) = next(&got);
            assert!(req.starts_with("POST /api/music/online HTTP/1.1\r\n"), "{req}");
            assert!(!req.to_ascii_lowercase().contains("authorization"), "{req}");
            bodies.push(serde_json::from_str::<Value>(req.split_once("\r\n\r\n").unwrap().1).unwrap());
        }
        let code = load(&file).unwrap().1;
        assert_eq!(bodies[0], json!({"platform": "linux", "version": "0.7.26", "code": code}));
        assert_eq!(bodies[1], bodies[0]);
    }

    #[test]
    fn a_line_is_held_without_pings_and_a_silent_one_is_dropped() {
        std::env::set_var("RADIANCE_ONLINE_URL", "http://127.0.0.1:9");
        let (admin, got) = stand_in(vec![Answer::Line(3600), Answer::Open(false)]);
        running(&admin, "held");
        next(&got);
        let (line, opened) = next(&got);
        assert!(line.starts_with("GET /music/stream?t=") && line.to_ascii_lowercase().contains("accept: text/event-stream"), "{line}");
        // nothing but the line until it has said nothing for `idle`: then it is closed
        let (what, closed) = next(&got);
        assert_eq!(what, "closed");
        assert!(closed - opened >= FAST.idle, "{:?}", closed - opened);
        let (again, posted) = next(&got);
        assert!(again.starts_with("POST ") && posted - closed >= FAST.every - Duration::from_millis(50), "{:?}", posted - closed);
    }

    #[test]
    fn an_ended_ticket_asks_soon_an_early_end_or_refusal_waits_the_turn() {
        std::env::set_var("RADIANCE_ONLINE_URL", "http://127.0.0.1:9");
        let (admin, got) = stand_in(vec![Answer::Line(0), Answer::Open(true), Answer::Line(3600), Answer::Open(true), Answer::Line(3600), Answer::Refuse(503)]);
        running(&admin, "ends");
        // a ticket that ran out: soon; a line ended early: the turn; a line refused: the turn
        next(&got);
        for soon in [true, false, false] {
            let (line, at) = next(&got);
            assert!(line.starts_with("GET "), "{line}");
            let (post, then) = next(&got);
            assert!(post.starts_with("POST "), "{post}");
            assert_eq!(then - at < Duration::from_millis(300), soon, "{:?}", then - at);
        }
    }

    #[test]
    fn the_waits() {
        let s = Duration::from_secs;
        assert_eq!(wait(Next::Turn, TURNS, 0.9), s(300));
        assert_eq!((wait(Next::Broke, TURNS, 0.0), wait(Next::Broke, TURNS, 1.0)), (s(300), s(360)));
        assert_eq!((wait(Next::Expired, TURNS, 0.0), wait(Next::Expired, TURNS, 1.0)), (s(1), s(10)));
        assert_eq!(TURNS.idle, s(60));
    }

    #[test]
    fn only_https_on_radianceph_com_or_the_stand_in() {
        for yes in ["https://hub.radianceph.com/music/stream?t=a.b", "https://radianceph.com/x", "https://LIVE.RadiancePH.com/x"] {
            assert!(allowed(yes, None), "{yes}");
        }
        for no in ["http://hub.radianceph.com/x", "https://radianceph.com.evil.example/x", "https://evilradianceph.com/x", "https://radianceph.com@evil.example/x", "http://127.0.0.1:1/x", "/music/stream", ""] {
            assert!(!allowed(no, None), "{no}");
        }
        assert!(allowed("http://127.0.0.1:2/x", Some("http://127.0.0.1:1")));
        assert!(!allowed("https://evil.example/x", Some("http://127.0.0.1:1")));
    }

    #[test]
    fn the_tickets_end_is_read() {
        assert_eq!(expiry(&format!("https://h/x?t={}", ticket(1_798_473_600))), Some(1_798_473_600));
        assert_eq!(expiry("https://h/x?t=!!.s"), None);
    }

    #[test]
    fn a_dead_or_silent_server_blocks_nothing() {
        // a port nothing listens on: refused, and said so
        let dead = format!("http://{}", TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap());
        assert_eq!(send(&dead, &body("linux", "0.7.26", "00")), Err(()));
        assert_eq!(listen(&format!("{dead}/x"), FAST.idle), Next::Broke);
        // one that takes the connection and never answers: the caller goes on at once
        let silent = TcpListener::bind("127.0.0.1:0").unwrap();
        let admin = format!("http://{}", silent.local_addr().unwrap());
        let asked = Instant::now();
        let sending = std::thread::spawn(move || send(&admin, &body("linux", "0.7.26", "00")));
        std::env::set_var("RADIANCE_ONLINE_URL", "http://127.0.0.1:9");
        start(); // (a test binary is Install::Other: nothing is sent)
        assert!(asked.elapsed() < Duration::from_secs(1), "{:?}", asked.elapsed());
        assert_eq!(sending.join().unwrap(), Err(()));
        assert!(asked.elapsed() < LIMIT + Duration::from_secs(4), "{:?}", asked.elapsed());
    }

    /// Against the real hub (radiance-hub on 127.0.0.1, run by hand): the line at
    /// HUB_LINE held for HUB_HOLD_S seconds, the app's own way, then the process ends.
    #[test]
    #[ignore]
    fn against_a_real_hub() {
        let line = std::env::var("HUB_LINE").unwrap();
        let hold = std::env::var("HUB_HOLD_S").unwrap().parse().unwrap();
        std::thread::spawn(move || {
            let next = listen(&line, Duration::from_secs(60));
            println!("the line ended: {next:?}");
        });
        std::thread::sleep(Duration::from_secs(hold));
    }
}

//! Liked Songs and playlists kept in step with the Radiance Music account (radiance-music #1757). A round sends
//! the changes made here (in batches under 1 MB), then asks admin.radianceph.com for what changed after the last
//! rev it saw (page by page), and applies that here the way a change here is applied. Times go out in the server's
//! time (this device's clock + the offset learned from the server's `Date`) and come back into this device's.
//! A song's file path never leaves the device.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use radiance_core::library_sync::{LikeRow, PlaylistRow};
use serde_json::{json, Map, Value};

use crate::feedback::{self, Failure};
use crate::track::Track;

/// What a round works on: this device's database (the app's own, or a second one in the tests).
pub trait Local {
    fn unsent(&self) -> (Vec<LikeRow>, Vec<PlaylistRow>);
    fn mark_sent(&self, likes: &[LikeRow], lists: &[PlaylistRow]);
    /// Applies rows from the account (times already in this device's clock); false if it couldn't.
    fn apply(&self, likes: Vec<LikeRow>, lists: Vec<PlaylistRow>) -> bool;
    fn rev(&self) -> i64;
    fn set_rev(&self, rev: i64);
    fn offset(&self) -> i64;
    fn set_offset(&self, ms: i64);
    /// A server's song: that server's (id, name), sent along so another device can say whose it is.
    fn server_of(&self, t: &Track) -> Option<(String, String)>;
    /// The account the rev and the sent marks belong to ("": none yet).
    fn synced_for(&self) -> String;
    fn set_synced_for(&self, who: &str);
    /// Everything here to be sent again.
    fn resend_all(&self);
}

/// The most a song's details take on the wire (the admin refuses more).
pub const MOST_TRACK: usize = 2048;
/// A POST stays under the admin's 1 MB.
const MOST_BATCH: usize = 900 * 1024;

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// A song as it goes to the account: no file path; its server's id and name for a server's song; at most 2 KB
/// (the picture's address, then the genres go first, then long words are cut).
pub fn wire_track(text: &str, server: Option<(String, String)>) -> Value {
    let mut v: Value = serde_json::from_str(text).unwrap_or_else(|_| json!({}));
    let Some(o) = v.as_object_mut() else { return json!({}) };
    o.remove("file");
    // a picture that isn't a web address (a file here) means nothing elsewhere, and stays here
    if o.get("art").and_then(Value::as_str).is_some_and(|a| !(a.starts_with("https://") || a.starts_with("http://"))) {
        o.remove("art");
    }
    if let Some((id, name)) = server {
        o.insert("server".into(), json!({"id": id, "name": name}));
    }
    let size = |o: &Map<String, Value>| Value::Object(o.clone()).to_string().len();
    for drop in ["art", "genres"] {
        if size(o) > MOST_TRACK {
            o.remove(drop);
        }
    }
    for (field, most) in [("album", 100), ("artist", 300), ("title", 300)] {
        if size(o) > MOST_TRACK {
            if let Some(s) = o.get(field).and_then(Value::as_str) {
                let cut: String = s.chars().take(most).collect();
                o.insert(field.into(), json!(cut));
            }
        }
    }
    if size(o) > MOST_TRACK {
        o.remove("album");
    }
    v
}

/// An HTTP date ("Thu, 01 Jan 2032 00:00:00 GMT") as ms since the epoch.
pub fn http_date_ms(s: &str) -> Option<i64> {
    let parts: Vec<&str> = s.split_whitespace().collect();
    if parts.len() != 6 || parts[5] != "GMT" {
        return None;
    }
    let day: i64 = parts[1].parse().ok()?;
    let month = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"].iter().position(|m| *m == parts[2])? as i64 + 1;
    let year: i64 = parts[3].parse().ok()?;
    let hms: Vec<i64> = parts[4].split(':').map(|x| x.parse().ok()).collect::<Option<Vec<_>>>()?;
    if hms.len() != 3 {
        return None;
    }
    // days from 1970-01-01 (Howard Hinnant's days_from_civil)
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(((days * 86_400) + hms[0] * 3600 + hms[1] * 60 + hms[2]) * 1000)
}

/// To the server's clock and back (0 stays 0: "never").
fn out(t: i64, offset: i64) -> i64 {
    if t == 0 { 0 } else { t + offset }
}
fn back(t: i64, offset: i64) -> i64 {
    if t == 0 { 0 } else { t - offset }
}

fn track_of(text: &str) -> Option<Track> {
    serde_json::from_str::<Value>(text).ok().as_ref().and_then(Track::from_json)
}

fn like_json(l: &LikeRow, offset: i64, local: &dyn Local) -> Value {
    let server = track_of(&l.track).and_then(|t| local.server_of(&t));
    json!({"key": l.key, "track": wire_track(&l.track, server), "liked_at_ms": out(l.liked_at_ms, offset), "gone_at_ms": l.gone_at_ms.map(|g| out(g, offset))})
}

fn list_json(p: &PlaylistRow, offset: i64, local: &dyn Local) -> Value {
    let songs: Vec<Value> = p.songs.iter().map(|(k, t)| json!({"key": k, "track": wire_track(t, track_of(t).and_then(|x| local.server_of(&x)))})).collect();
    let name = if p.name.trim().is_empty() { "Playlist".to_string() } else { p.name.chars().take(100).collect() };
    json!({"uid": p.uid, "name": name, "songs": songs, "changed_at_ms": out(p.changed_at_ms, offset), "gone_at_ms": p.gone_at_ms.map(|g| out(g, offset))})
}

/// The answer's JSON and the server's clock, or what went wrong.
fn exchange(resp: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<(Value, Option<i64>), Failure> {
    let mut resp = resp.map_err(|_| Failure::Offline)?;
    let status = resp.status().as_u16();
    let date = resp.headers().get("date").and_then(|v| v.to_str().ok()).and_then(http_date_ms);
    let retry = resp.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<u64>().ok());
    let body: Value = resp.body_mut().with_config().limit(64 << 20).read_json().unwrap_or(Value::Null);
    let said = body["message"].as_str().filter(|s| !s.is_empty()).map(str::to_string);
    match status {
        200..=299 if body.is_object() => Ok((body, date)),
        200..=299 => Err(Failure::Other("The account's answer couldn't be read.".into())),
        401 => Err(Failure::SignInAgain),
        400 | 413 | 422 => Err(Failure::Refused(said.unwrap_or_else(|| "The account didn't take these changes.".into()))),
        429 => Err(Failure::TooMany(retry.unwrap_or(60))),
        503 => Err(Failure::Unavailable),
        _ => Err(Failure::Other(format!("The account answered {status}."))),
    }
}

/// The server's clock, from its `Date` (whole seconds, plus the trip): kept unless it moved by more than 2 s, so a
/// time sent and read back is the same time (a jittery offset would move it, and could reorder a like and an
/// unlike made close together).
fn learn_clock(local: &dyn Local, date: Option<i64>) {
    if let Some(server) = date {
        let seen = server - now_ms();
        let kept = local.offset();
        if kept == 0 || (seen - kept).abs() > CLOCK_JITTER_MS {
            local.set_offset(if seen == 0 { 1 } else { seen });
        }
    }
}

const CLOCK_JITTER_MS: i64 = 2000;

/// One round: take in what changed elsewhere (which also tells the server's clock), then send what changed here.
/// `who` is the signed-in account: a different one than last time starts over (everything asked for, everything
/// here sent to it). A refused send still takes in the other devices' changes first.
pub fn round(base: &str, token: &str, who: &str, local: &dyn Local) -> Result<(), Failure> {
    let auth = format!("Bearer {token}");
    let url = format!("{base}/api/music/library");
    if local.synced_for() != who {
        local.set_rev(0);
        local.resend_all();
        local.set_synced_for(who);
    }
    pull(&url, &auth, local)?;
    push(&url, &auth, local)
}

/// What changed on the account since the last rev seen, page by page, applied here; then that rev kept.
fn pull(url: &str, auth: &str, local: &dyn Local) -> Result<(), Failure> {
    let agent = feedback::agent();
    let since = local.rev();
    let (mut got_likes, mut got_lists) = (Vec::new(), Vec::new());
    let mut page: Option<String> = None;
    let rev = loop {
        let mut ask = format!("{url}?since={since}");
        if let Some(p) = &page {
            ask += &format!("&page={p}");
        }
        let (v, date) = exchange(agent.get(&ask).header("Authorization", auth).call())?;
        learn_clock(local, date);
        let offset = local.offset();
        for l in v["likes"].as_array().into_iter().flatten() {
            let Some(key) = l["key"].as_str() else { continue };
            got_likes.push(LikeRow {
                key: key.into(),
                track: l["track"].to_string(),
                liked_at_ms: back(l["liked_at_ms"].as_i64().unwrap_or(0), offset),
                gone_at_ms: l["gone_at_ms"].as_i64().map(|g| back(g, offset)),
            });
        }
        for p in v["playlists"].as_array().into_iter().flatten() {
            let Some(uid) = p["uid"].as_str() else { continue };
            let songs = p["songs"].as_array().into_iter().flatten().filter_map(|s| Some((s["key"].as_str()?.to_string(), s["track"].to_string()))).collect();
            got_lists.push(PlaylistRow {
                uid: uid.into(),
                name: p["name"].as_str().unwrap_or("Playlist").into(),
                songs,
                changed_at_ms: back(p["changed_at_ms"].as_i64().unwrap_or(0), offset),
                gone_at_ms: p["gone_at_ms"].as_i64().map(|g| back(g, offset)),
            });
        }
        match v["next"].as_str() {
            Some(n) if !n.is_empty() => page = Some(n.to_string()),
            _ => break v["rev"].as_i64().unwrap_or(since),
        }
    };
    if (!got_likes.is_empty() || !got_lists.is_empty()) && !local.apply(got_likes, got_lists) {
        return Err(Failure::Other("The account's changes couldn't be kept here.".into()));
    }
    local.set_rev(rev);
    Ok(())
}

/// The changes made here, in the server's time, in batches under 1 MB; marked sent once all went.
fn push(url: &str, auth: &str, local: &dyn Local) -> Result<(), Failure> {
    let (likes, lists) = local.unsent();
    if likes.is_empty() && lists.is_empty() {
        return Ok(());
    }
    let offset = local.offset();
    let mut batches: Vec<(Vec<Value>, Vec<Value>)> = vec![(Vec::new(), Vec::new())];
    let mut size = 0;
    let mut add = |v: Value, is_like: bool| {
        let n = v.to_string().len();
        if size + n > MOST_BATCH && batches.last().is_some_and(|b| !b.0.is_empty() || !b.1.is_empty()) {
            batches.push((Vec::new(), Vec::new()));
            size = 0;
        }
        size += n;
        let b = batches.last_mut().expect("a batch");
        if is_like { b.0.push(v) } else { b.1.push(v) }
    };
    for l in &likes {
        add(like_json(l, offset, local), true);
    }
    for p in &lists {
        add(list_json(p, offset, local), false);
    }
    let agent = feedback::agent();
    for (l, p) in batches {
        let (_, date) = exchange(agent.post(url).header("Authorization", auth).send_json(json!({"likes": l, "playlists": p})))?;
        learn_clock(local, date);
    }
    local.mark_sent(&likes, &lists);
    Ok(())
}

// ------------------------------------------------------------------ the app's worker

/// How syncing is getting on, for the Account row.
#[derive(Clone, Debug, PartialEq)]
pub enum SyncState {
    SignedOut,
    /// Offline: changes wait.
    Waiting,
    Syncing,
    Synced { at_ms: i64 },
    Problem(String),
}

#[derive(Default)]
struct Wake {
    dirty_at: Option<Instant>,
    now: bool,
}

struct Worker {
    state: Mutex<SyncState>,
    wake: Mutex<Wake>,
    bell: Condvar,
}

fn worker() -> &'static Worker {
    static W: OnceLock<Worker> = OnceLock::new();
    W.get_or_init(|| Worker { state: Mutex::new(SyncState::SignedOut), wake: Mutex::new(Wake::default()), bell: Condvar::new() })
}

pub fn state() -> SyncState {
    worker().state.lock().map(|s| s.clone()).unwrap_or(SyncState::SignedOut)
}

fn set_state(s: SyncState) {
    if let Ok(mut g) = worker().state.lock() {
        *g = s;
    }
}

/// A change was made here: sent about 2 s later (more changes meanwhile go along).
pub fn changed() {
    if let Ok(mut w) = worker().wake.lock() {
        w.dirty_at.get_or_insert_with(Instant::now);
        worker().bell.notify_all();
    }
}

/// Sync Now (and right after signing in).
pub fn sync_now() {
    if let Ok(mut w) = worker().wake.lock() {
        w.now = true;
        worker().bell.notify_all();
    }
}

const SETTLE: Duration = Duration::from_secs(2);
/// How often an open app asks the account what changed elsewhere (a cheap GET: nothing since its rev, nothing sent back).
const EVERY: Duration = Duration::from_secs(60);
const RETRY: Duration = Duration::from_secs(60);

/// The app's own database, with the engine applying what comes from the account on its own thread.
struct AppLocal {
    apply: Box<dyn Fn(Vec<LikeRow>, Vec<PlaylistRow>) -> bool + Send>,
}

impl Local for AppLocal {
    fn unsent(&self) -> (Vec<LikeRow>, Vec<PlaylistRow>) {
        crate::db::unsent()
    }
    fn mark_sent(&self, likes: &[LikeRow], lists: &[PlaylistRow]) {
        crate::db::mark_sent(likes, lists)
    }
    fn apply(&self, likes: Vec<LikeRow>, lists: Vec<PlaylistRow>) -> bool {
        (self.apply)(likes, lists)
    }
    fn rev(&self) -> i64 {
        crate::db::sync_rev()
    }
    fn set_rev(&self, rev: i64) {
        crate::db::set_sync_rev(rev)
    }
    fn offset(&self) -> i64 {
        crate::db::sync_offset_ms()
    }
    fn set_offset(&self, ms: i64) {
        crate::db::set_sync_offset_ms(ms)
    }
    fn server_of(&self, t: &Track) -> Option<(String, String)> {
        crate::servers::of_track(t).map(|j| (j.id.unwrap_or_default(), j.name))
    }
    fn synced_for(&self) -> String {
        crate::db::sync_account()
    }
    fn set_synced_for(&self, who: &str) {
        crate::db::set_sync_account(who)
    }
    fn resend_all(&self) {
        crate::db::resend_all()
    }
}

/// Starts the worker (once): a round on start, ~2 s after changes here, every minute and on Sync Now.
/// `apply` runs on the engine's thread and says whether it applied.
pub fn start(apply: Box<dyn Fn(Vec<LikeRow>, Vec<PlaylistRow>) -> bool + Send>) {
    static STARTED: OnceLock<()> = OnceLock::new();
    if STARTED.set(()).is_err() {
        return;
    }
    crate::db::on_local_change(changed);
    let local = AppLocal { apply };
    let _ = std::thread::Builder::new().name("radiance-sync".into()).spawn(move || {
        let mut wait = Duration::ZERO;
        loop {
            {
                let w = worker();
                let mut g = w.wake.lock().unwrap_or_else(|e| e.into_inner());
                let until = Instant::now() + wait;
                loop {
                    let due = g.now || g.dirty_at.is_some_and(|d| d.elapsed() >= SETTLE) || Instant::now() >= until;
                    if due {
                        break;
                    }
                    let left = until.saturating_duration_since(Instant::now());
                    let step = g.dirty_at.map(|d| SETTLE.saturating_sub(d.elapsed())).unwrap_or(left).min(left).max(Duration::from_millis(50));
                    g = w.bell.wait_timeout(g, step).unwrap_or_else(|e| e.into_inner()).0;
                }
                *g = Wake::default();
            }
            let Some(account) = feedback::signed_in() else {
                set_state(SyncState::SignedOut);
                wait = EVERY;
                continue;
            };
            set_state(SyncState::Syncing);
            let who = if account.email.is_empty() { account.name.clone() } else { account.email.to_lowercase() };
            wait = match round(&feedback::base(), &account.token, &who, &local) {
                Ok(()) => {
                    set_state(SyncState::Synced { at_ms: now_ms() });
                    EVERY
                }
                Err(Failure::Offline) => {
                    set_state(SyncState::Waiting);
                    RETRY
                }
                Err(Failure::SignInAgain) => {
                    // the account no longer takes this sign-in: signed out here, the lists stay as they are
                    feedback::forget();
                    set_state(SyncState::SignedOut);
                    EVERY
                }
                Err(Failure::TooMany(s)) => {
                    set_state(SyncState::Waiting);
                    Duration::from_secs(s.max(5))
                }
                Err(Failure::Refused(m)) | Err(Failure::Other(m)) | Err(Failure::SignInStopped(m)) => {
                    crate::log::note(&format!("sync: {m}"));
                    set_state(SyncState::Problem(m));
                    EVERY
                }
                Err(Failure::Unavailable) => {
                    set_state(SyncState::Waiting);
                    EVERY
                }
            };
        }
    });
}

// ------------------------------------------------------------------ its words (the GTK app's Account, the beta's Settings)

pub const SIGNED_OUT: &str = "Sign in to keep your Liked Songs and playlists on every device.";

/// "Synced just now" / "Synced 2 min ago" / "Synced 3 h ago" / "Synced 2 days ago".
pub fn synced_words(at_ms: i64, now_ms: i64) -> String {
    let s = ((now_ms - at_ms).max(0) / 1000) as u64;
    match s {
        0..=59 => "Synced just now".into(),
        60..=3599 => format!("Synced {} min ago", s / 60),
        3600..=86_399 => format!("Synced {} h ago", s / 3600),
        _ => {
            let d = s / 86_400;
            format!("Synced {d} day{} ago", if d == 1 { "" } else { "s" })
        }
    }
}

/// The line under the account's name.
pub fn state_words(state: &SyncState, now_ms: i64) -> String {
    match state {
        SyncState::SignedOut => SIGNED_OUT.into(),
        SyncState::Waiting => "Waiting for internet: your changes are kept and sent then.".into(),
        SyncState::Syncing => "Syncing…".into(),
        SyncState::Synced { at_ms } => synced_words(*at_ms, now_ms),
        SyncState::Problem(why) => why.clone(),
    }
}

/// The sidebar's shorter line.
pub fn foot_words(state: &SyncState, now_ms: i64) -> String {
    match state {
        SyncState::Waiting => "Waiting for internet".into(),
        SyncState::Problem(_) => "Not synced: open Account".into(),
        other => state_words(other, now_ms),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synced_words_read_naturally() {
        let now = 10_000_000_000;
        assert_eq!(synced_words(now - 5_000, now), "Synced just now");
        assert_eq!(synced_words(now - 120_000, now), "Synced 2 min ago");
        assert_eq!(synced_words(now - 3 * 3_600_000, now), "Synced 3 h ago");
        assert_eq!(synced_words(now - 86_400_000, now), "Synced 1 day ago");
        assert_eq!(synced_words(now - 2 * 86_400_000, now), "Synced 2 days ago");
        assert_eq!(synced_words(now + 5_000, now), "Synced just now"); // a clock a little ahead
    }

    #[test]
    fn each_state_has_its_words() {
        assert_eq!(state_words(&SyncState::SignedOut, 0), SIGNED_OUT);
        assert!(state_words(&SyncState::Waiting, 0).starts_with("Waiting for internet"));
        assert_eq!(state_words(&SyncState::Problem("Too big.".into()), 0), "Too big.");
        assert_eq!(foot_words(&SyncState::Waiting, 0), "Waiting for internet");
        assert_eq!(foot_words(&SyncState::Problem("Too big.".into()), 0), "Not synced: open Account");
    }
}

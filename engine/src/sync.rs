//! Liked Songs and playlists kept in step with the Radiance Music account (radiance-music #1757). A round sends
//! the changes made here (in batches under 1 MB), then asks admin.radianceph.com for what changed after the last
//! rev it saw (page by page), and applies that here the way a change here is applied. Times go out in the server's
//! time (this device's clock + the offset learned from the server's `Date`) and come back into this device's.
//! A song's file path never leaves the device, and a round never takes out many songs or playlists at once
//! without being told to ([Held]).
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
    /// What of `likes` and `lists` (from the account) would take a song or a playlist out of this device.
    fn removals(&self, likes: &[LikeRow], lists: &[PlaylistRow]) -> Removals;
    /// Those stay here: each gets a change later than the account's, to be sent.
    fn keep(&self, r: &Removals);
    /// Forgets the unlikes and deletes made here (another account mustn't hear of them).
    fn clear_gone(&self);
    /// Whether this account's lists have come in here once.
    fn joined(&self) -> bool;
    fn set_joined(&self, joined: bool);
}

/// The songs and playlists the account's rows would take out, and how many there are here.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Removals {
    pub likes: Vec<LikeRow>,
    pub lists: Vec<PlaylistRow>,
    pub liked: usize,
    pub playlists: usize,
}

impl Removals {
    /// Too much to do without being asked: an empty or broken answer, or a big clean-up elsewhere.
    pub fn too_many(&self) -> bool {
        let big = |gone: usize, here: usize, most: usize| gone > most || (gone >= 5 && gone * 2 >= here);
        big(self.likes.len(), self.liked, 25) || big(self.lists.len(), self.playlists, 10)
    }
}

/// Removals from the account left waiting for the person to choose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Held {
    pub songs: usize,
    pub lists: usize,
}

/// What to do with held removals.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    /// Take them out here too.
    Remove,
    /// Keep them here and put them back on the account.
    Keep,
}

/// The most a song's details take on the wire (the admin refuses more).
pub const MOST_TRACK: usize = 2048;
/// A POST stays under the admin's 1 MB.
const MOST_BATCH: usize = 900 * 1024;
/// The admin's 1 MB a request, less a little for what's around the rows: a playlist longer than this can't be sent.
const MOST_BODY: usize = 1_000_000;
const MOST_LIKES_A_POST: usize = 500;
const MOST_LISTS_A_POST: usize = 20;
/// How long a page may be waited for when the admin says to slow down, and how often.
const PAGE_WAIT: u64 = 61;
const PAGE_TRIES: u32 = 30;

/// A value's length as the admin measures it: PHP's json_encode writes a slash as `\/` and anything beyond ASCII as
/// `\uXXXX`, and Laravel has turned empty strings into null by then.
pub fn php_len(v: &Value) -> usize {
    fn empties(v: &Value) -> usize {
        match v {
            Value::String(s) if s.trim().is_empty() => 2,
            Value::Array(a) => a.iter().map(empties).sum(),
            Value::Object(o) => o.values().map(empties).sum(),
            _ => 0,
        }
    }
    v.to_string().chars().map(|c| match c {
        '/' => 2,
        c if c.is_ascii() => 1,
        c => 6 * c.len_utf16(),
    }).sum::<usize>()
        + empties(v)
}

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
    let size = |o: &Map<String, Value>| php_len(&Value::Object(o.clone()));
    for drop in ["art", "genres"] {
        if size(o) > MOST_TRACK {
            o.remove(drop);
        }
    }
    for (field, most) in [("album", 100), ("artist", 100), ("title", 100), ("format", 20)] {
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

/// The answer's JSON and the server's clock, or what went wrong (with the fields a 422 named).
fn exchange(resp: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<(Value, Option<i64>), Refusal> {
    let mut resp = resp.map_err(|_| Refusal::of(Failure::Offline))?;
    let status = resp.status().as_u16();
    let date = resp.headers().get("date").and_then(|v| v.to_str().ok()).and_then(http_date_ms);
    let retry = resp.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<u64>().ok());
    let body: Value = resp.body_mut().with_config().limit(64 << 20).read_json().unwrap_or(Value::Null);
    let said = body["message"].as_str().filter(|s| !s.is_empty()).map(str::to_string);
    let refused = |words: &str| Failure::Refused(said.clone().unwrap_or_else(|| words.into()));
    Err(Refusal::of(match status {
        200..=299 if body.is_object() => return Ok((body, date)),
        200..=299 => Failure::Other("The account's answer couldn't be read.".into()),
        401 => Failure::SignInAgain,
        413 => refused("Your library is bigger than your account keeps."),
        422 => {
            let fields = body["errors"].as_object().map(|o| o.keys().cloned().collect()).unwrap_or_default();
            return Err(Refusal { why: refused("The account didn't take these changes."), check: true, fields });
        }
        429 => Failure::TooMany(retry.unwrap_or(60)),
        500..=599 => Failure::Unavailable,
        _ => Failure::Other(format!("The account answered {status}.")),
    }))
}

struct Refusal {
    why: Failure,
    /// A 422: some row was wrong.
    check: bool,
    fields: Vec<String>,
}

impl Refusal {
    fn of(why: Failure) -> Refusal {
        Refusal { why, check: false, fields: Vec::new() }
    }
}

/// The server's clock, from its `Date` (whole seconds, so half a second on): within 2 s of this device's it counts
/// as the same, and it's kept unless it moved by more than that, so a time sent and read back is the same time.
fn learn_clock(local: &dyn Local, date: Option<i64>) {
    if let Some(server) = date {
        let mut seen = server + 500 - now_ms();
        if seen.abs() <= CLOCK_JITTER_MS {
            seen = 1; // 0 means "not heard yet"
        }
        let kept = local.offset();
        if kept == 0 || (seen - kept).abs() > CLOCK_JITTER_MS {
            local.set_offset(seen);
        }
    }
}

const CLOCK_JITTER_MS: i64 = 2000;

/// One round: take in what changed elsewhere (which also tells the server's clock), then send what changed here.
/// `who` is the signed-in account: a different one than last time starts over (everything asked for, everything
/// here sent to it, but none of the unlikes made for the one before). A refused send still takes in the other
/// devices' changes first. `Some`: removals are waiting for a [Decision].
pub fn round(base: &str, token: &str, who: &str, local: &dyn Local) -> Result<Option<Held>, Failure> {
    round_decided(base, token, who, local, &mut None)
}

/// [round] with what was chosen for held removals (taken once used).
pub fn round_decided(base: &str, token: &str, who: &str, local: &dyn Local, decision: &mut Option<Decision>) -> Result<Option<Held>, Failure> {
    let auth = format!("Bearer {token}");
    let url = format!("{base}/api/music/library");
    if local.synced_for() != who {
        local.set_rev(0);
        local.set_joined(false);
        local.clear_gone();
        local.resend_all();
        local.set_synced_for(who);
        *decision = None;
    }
    let held = pull(&url, &auth, local, decision)?;
    push(&url, &auth, local)?;
    Ok(held)
}

fn page_of(url: &str, auth: &str, since: i64, page: Option<&str>) -> Result<(Value, Option<i64>), Failure> {
    let mut ask = format!("{url}?since={since}");
    if let Some(p) = page {
        ask += &format!("&page={p}");
    }
    let mut tries = 0;
    loop {
        match exchange(feedback::agent().get(&ask).header("Authorization", auth).call()) {
            // a big library's pages: waited for, so it isn't started again from the first
            Err(Refusal { why: Failure::TooMany(s), .. }) if page.is_some() && tries < PAGE_TRIES => {
                tries += 1;
                std::thread::sleep(Duration::from_secs(s.clamp(1, PAGE_WAIT)));
            }
            other => return other.map_err(|r| r.why),
        }
    }
}

/// What changed on the account since the last rev seen, page by page, applied here; then that rev kept.
fn pull(url: &str, auth: &str, local: &dyn Local, decision: &mut Option<Decision>) -> Result<Option<Held>, Failure> {
    let mut since = local.rev();
    let mut first = page_of(url, auth, since, None)?;
    if first.0["rev"].as_i64().is_some_and(|r| r < since) {
        // the account knows less than it told before (made again, or put back from a backup): all of it, both ways
        local.set_rev(0);
        local.set_joined(false);
        local.resend_all();
        since = 0;
        first = page_of(url, auth, 0, None)?;
    }
    let rev = first.0["rev"].as_i64().unwrap_or(since);
    let (mut got_likes, mut got_lists) = (Vec::new(), Vec::new());
    let (mut v, mut date) = first;
    loop {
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
        let Some(next) = v["next"].as_str().filter(|n| !n.is_empty()).map(str::to_string) else { break };
        (v, date) = page_of(url, auth, since, Some(&next))?;
    }

    let gone = local.removals(&got_likes, &got_lists);
    let mut held = None;
    if !local.joined() {
        // joining never takes anything out: what's here stays, and goes to the account
        local.keep(&gone);
    } else if gone.too_many() {
        match decision.take() {
            Some(Decision::Remove) => {}
            Some(Decision::Keep) => local.keep(&gone),
            None => {
                got_likes.retain(|l| !gone.likes.iter().any(|g| g.key == l.key));
                got_lists.retain(|p| !gone.lists.iter().any(|g| g.uid == p.uid));
                held = Some(Held { songs: gone.likes.len(), lists: gone.lists.len() });
            }
        }
    } else {
        *decision = None;
    }
    if (!got_likes.is_empty() || !got_lists.is_empty()) && !local.apply(got_likes, got_lists) {
        return Err(Failure::Other("The account's changes couldn't be kept here.".into()));
    }
    if held.is_none() {
        // held: the rev waits, so the removals are asked about again
        local.set_rev(rev);
        local.set_joined(true);
    }
    Ok(held)
}

/// A row on its way: what it is here, and as it's sent.
type Outgoing<T> = (T, Value);

/// The changes made here, in the server's time: the unlikes and deletes first (they make room), likes and playlists
/// in requests of their own, each marked sent as soon as the account takes it. A row the account won't take is left
/// out and the rest go on; what was left out is said at the end.
fn push(url: &str, auth: &str, local: &dyn Local) -> Result<(), Failure> {
    let (mut likes, mut lists) = local.unsent();
    if likes.is_empty() && lists.is_empty() {
        return Ok(());
    }
    likes.sort_by_key(LikeRow::is_liked);
    lists.sort_by_key(|p| !p.is_gone());
    let offset = local.offset();
    let mut problem = None;
    let likes: Vec<Outgoing<LikeRow>> = likes.into_iter().map(|l| { let v = like_json(&l, offset, local); (l, v) }).collect();
    let mut fits: Vec<Outgoing<PlaylistRow>> = Vec::new();
    for p in lists {
        let v = list_json(&p, offset, local);
        if v.to_string().len() > MOST_BODY {
            problem = Some(format!("“{}” is too long to keep on your account. It stays on this computer.", p.name));
        } else {
            fits.push((p, v));
        }
    }
    let agent = feedback::agent();
    for batch in batches(&likes, MOST_LIKES_A_POST) {
        send(agent, url, auth, local, "likes", batch, &|sent| local.mark_sent(&sent, &[]), &mut problem)?;
    }
    for batch in batches(&fits, MOST_LISTS_A_POST) {
        send(agent, url, auth, local, "playlists", batch, &|sent| local.mark_sent(&[], &sent), &mut problem)?;
    }
    match problem {
        Some(why) => Err(Failure::Refused(why)),
        None => Ok(()),
    }
}

/// `rows` in requests of at most `most` rows and about 900 KB.
fn batches<T>(rows: &[Outgoing<T>], most: usize) -> Vec<&[Outgoing<T>]> {
    let mut out = Vec::new();
    let (mut from, mut size) = (0, 0);
    for (i, (_, v)) in rows.iter().enumerate() {
        let n = v.to_string().len() + 1;
        if i > from && (i - from >= most || size + n > MOST_BATCH) {
            out.push(&rows[from..i]);
            (from, size) = (i, 0);
        }
        size += n;
    }
    if from < rows.len() {
        out.push(&rows[from..]);
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn send<T: Clone>(agent: &ureq::Agent, url: &str, auth: &str, local: &dyn Local, kind: &str, rows: &[Outgoing<T>], sent: &dyn Fn(Vec<T>), problem: &mut Option<String>) -> Result<(), Failure> {
    if rows.is_empty() {
        return Ok(());
    }
    let mut body = json!({"likes": [], "playlists": []});
    body[kind] = Value::Array(rows.iter().map(|r| r.1.clone()).collect());
    match exchange(agent.post(url).header("Authorization", auth).send_json(body)) {
        Ok((_, date)) => {
            learn_clock(local, date);
            sent(rows.iter().map(|r| r.0.clone()).collect());
            Ok(())
        }
        Err(Refusal { why: Failure::Refused(why), check: false, .. }) => {
            *problem = Some(why);
            Ok(())
        }
        Err(Refusal { why: Failure::Refused(why), fields, .. }) => {
            // which rows: "likes.12.key"
            let bad: std::collections::HashSet<usize> = fields.iter().filter_map(|f| f.strip_prefix(kind)?.strip_prefix('.')?.split('.').next()?.parse().ok()).filter(|i| *i < rows.len()).collect();
            *problem = Some(format!("Some songs or playlists couldn't be kept on your account ({why}). They stay on this computer."));
            if rows.len() == 1 {
                Ok(())
            } else if bad.is_empty() {
                let (a, b) = rows.split_at(rows.len() / 2);
                send(agent, url, auth, local, kind, a, sent, problem)?;
                send(agent, url, auth, local, kind, b, sent, problem)
            } else {
                let rest: Vec<Outgoing<T>> = rows.iter().enumerate().filter(|(i, _)| !bad.contains(i)).map(|(_, r)| r.clone()).collect();
                send(agent, url, auth, local, kind, &rest, sent, problem)
            }
        }
        Err(r) => Err(r.why),
    }
}

// ------------------------------------------------------------------ the app's worker

/// How syncing is getting on, for the Account row.
#[derive(Clone, Debug, PartialEq)]
pub enum SyncState {
    SignedOut,
    /// Signed in (for ratings), syncing not turned on here.
    Off,
    /// The account no longer takes this sign-in: signed out here.
    Ended,
    /// Offline: changes wait.
    Waiting,
    Syncing,
    Synced { at_ms: i64 },
    /// The account would take many songs or playlists out: waiting to be asked.
    Held(Held),
    Problem(String),
}

#[derive(Default)]
struct Wake {
    dirty_at: Option<Instant>,
    now: bool,
    decision: Option<Decision>,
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

/// Remove Here Too, or Keep Them.
pub fn decide(d: Decision) {
    if let Ok(mut w) = worker().wake.lock() {
        w.decision = Some(d);
        w.now = true;
        worker().bell.notify_all();
    }
}

/// Turns syncing on for the signed-in account here, and syncs at once.
pub fn turn_on() {
    feedback::set_sync_on(true);
    sync_now();
}

/// When this computer's lists last matched the account's (ms, this clock); None: not yet.
pub fn last_synced() -> Option<i64> {
    Some(crate::db::sync_at_ms()).filter(|t| *t > 0)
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
    fn removals(&self, likes: &[LikeRow], lists: &[PlaylistRow]) -> Removals {
        crate::db::removals(likes, lists)
    }
    fn keep(&self, r: &Removals) {
        crate::db::keep_removals(r)
    }
    fn clear_gone(&self) {
        crate::db::clear_gone();
        crate::db::set_sync_at_ms(0);
    }
    fn joined(&self) -> bool {
        crate::db::sync_joined()
    }
    fn set_joined(&self, joined: bool) {
        crate::db::set_sync_joined(joined)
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
        let mut decision = None;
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
                decision = g.decision.or(decision);
                *g = Wake::default();
            }
            let Some(account) = feedback::signed_in() else {
                if state() != SyncState::Ended {
                    set_state(SyncState::SignedOut);
                }
                wait = EVERY;
                continue;
            };
            if !feedback::sync_on() {
                set_state(SyncState::Off);
                wait = EVERY;
                continue;
            }
            if !matches!(state(), SyncState::Held(_)) {
                set_state(SyncState::Syncing);
            }
            let who = if account.email.is_empty() { account.name.clone() } else { account.email.to_lowercase() };
            wait = match round_decided(&feedback::base(), &account.token, &who, &local, &mut decision) {
                Ok(held) => {
                    match held {
                        Some(h) => set_state(SyncState::Held(h)),
                        None => {
                            let at = now_ms();
                            crate::db::set_sync_at_ms(at);
                            set_state(SyncState::Synced { at_ms: at });
                        }
                    }
                    EVERY
                }
                Err(Failure::Offline) => {
                    set_state(SyncState::Waiting);
                    RETRY
                }
                Err(Failure::SignInAgain) => {
                    // the account no longer takes this sign-in: signed out here, the lists stay as they are (unless
                    // signed in again meanwhile)
                    if feedback::signed_in().is_some_and(|a| a.token == account.token) {
                        feedback::forget();
                        set_state(SyncState::Ended);
                    }
                    EVERY
                }
                Err(Failure::TooMany(s)) => {
                    set_state(SyncState::Problem(SLOW_DOWN.into()));
                    Duration::from_secs(s.max(5))
                }
                Err(Failure::Refused(m)) | Err(Failure::Other(m)) | Err(Failure::SignInStopped(m)) => {
                    crate::log::note(&format!("sync: {m}"));
                    set_state(SyncState::Problem(m));
                    EVERY
                }
                Err(Failure::Unavailable) => {
                    set_state(SyncState::Problem(SERVER_DOWN.into()));
                    EVERY
                }
            };
        }
    });
}

// ------------------------------------------------------------------ its words (the GTK app's Account, the beta's Settings)

pub const SIGNED_OUT: &str = "Sign in to keep your Liked Songs and playlists on every device.";
pub const OFF: &str = "Syncing is off on this computer.";
pub const ENDED: &str = "You've been signed out. Sign in again to keep syncing: your lists are still here.";
const SERVER_DOWN: &str = "Radiance's server isn't answering right now. Your changes are kept and sent when it does.";
const SLOW_DOWN: &str = "Radiance's server is busy. Syncing goes on by itself in a moment.";

/// "12 Liked Songs and 1 playlist were removed on another device."
pub fn held_words(h: Held) -> String {
    let many = |n: usize, one: &str, more: &str| format!("{n} {}", if n == 1 { one } else { more });
    let what = match (h.songs, h.lists) {
        (s, 0) => many(s, "liked song", "liked songs"),
        (0, l) => many(l, "playlist", "playlists"),
        (s, l) => format!("{} and {}", many(s, "liked song", "liked songs"), many(l, "playlist", "playlists")),
    };
    format!("{what} removed on another device. Nothing is removed here until you choose.")
}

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
        SyncState::Off => OFF.into(),
        SyncState::Ended => ENDED.into(),
        SyncState::Held(h) => held_words(*h),
        SyncState::Waiting => "Waiting for internet: your changes are kept and sent then.".into(),
        SyncState::Syncing => "Syncing…".into(),
        SyncState::Synced { at_ms } => synced_words(*at_ms, now_ms),
        SyncState::Problem(why) => why.clone(),
    }
}

/// [state_words], with when the lists last matched where they don't say it themselves.
pub fn line_words(state: &SyncState, last_ms: Option<i64>, now_ms: i64) -> String {
    let words = state_words(state, now_ms);
    match (state, last_ms) {
        (SyncState::Waiting | SyncState::Syncing | SyncState::Held(_) | SyncState::Problem(_), Some(at)) => {
            format!("{words}\nLast synced {}.", synced_words(at, now_ms).trim_start_matches("Synced "))
        }
        _ => words,
    }
}

/// The sidebar's shorter line.
pub fn foot_words(state: &SyncState, now_ms: i64) -> String {
    match state {
        SyncState::Waiting => "Waiting for internet".into(),
        SyncState::Problem(_) => "Not synced: open Account".into(),
        SyncState::Off => "Syncing is off: open Account".into(),
        SyncState::Held(_) => "Open Account to choose".into(),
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

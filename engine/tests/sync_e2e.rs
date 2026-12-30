//! Liked Songs and playlists kept in step through the account (radiance-music #1757), end to end: two devices'
//! databases and a small stand-in for admin.radianceph.com's `api/music/library` (same rules, small pages).

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use radiance_core::library_sync::{merge_like, merge_playlist, LikeRow, PlaylistRow};
use radiance_core::track::{Source, Track};
use radiance_engine::db::Store;
use radiance_engine::feedback::Failure;
use radiance_engine::sync::{self, Asking, Decision, Held, Local, Removals};
use serde_json::{json, Value};

#[derive(Default)]
struct Account {
    rev: i64,
    likes: HashMap<String, (LikeRow, i64)>,
    lists: HashMap<String, (PlaylistRow, i64)>,
}

/// The stand-in admin: one account per token; "too-big" answers 413; "revoked" answers 401.
struct Admin {
    /// GETs of a later page answered 429 this many times.
    busy: Mutex<u32>,
    accounts: Mutex<HashMap<String, Account>>,
    base: String,
}

impl Admin {
    fn start() -> Arc<Admin> {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let admin = Arc::new(Admin { busy: Mutex::new(0), accounts: Mutex::new(HashMap::new()), base: format!("http://{}", listener.local_addr().unwrap()) });
        let a = admin.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let a = a.clone();
                std::thread::spawn(move || a.serve(stream));
            }
        });
        admin
    }

    fn serve(&self, mut stream: std::net::TcpStream) {
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let (mut len, mut token) = (0usize, String::new());
        loop {
            let mut h = String::new();
            reader.read_line(&mut h).unwrap();
            if h.trim().is_empty() {
                break;
            }
            let lower = h.to_ascii_lowercase();
            if let Some(v) = lower.strip_prefix("content-length:") {
                len = v.trim().parse().unwrap();
            }
            if lower.starts_with("authorization:") {
                token = h.trim().rsplit(' ').next().unwrap().to_string();
            }
        }
        let mut body = vec![0; len];
        reader.read_exact(&mut body).unwrap();
        let (status, answer) = self.answer(&line, &token, &body);
        let text = answer.to_string();
        let _ = write!(stream, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nDate: Thu, 01 Jan 2032 00:00:00 GMT\r\nRetry-After: 1\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
    }

    fn answer(&self, line: &str, token: &str, body: &[u8]) -> (u16, Value) {
        if token == "revoked" {
            return (401, json!({"error": "invalid_token"}));
        }
        if token == "too-big" && line.starts_with("POST") {
            return (413, json!({"error": "too_big", "message": "Your library is bigger than Radiance Music keeps."}));
        }
        // answers that are no answer: nothing in them may take anything out
        match token {
            "empty" => return (200, json!({})),
            "nonsense" => return (200, json!("<html>Down for maintenance</html>")),
            "down" => return (500, Value::Null),
            // account "t"'s rows with fields missing or of another kind, all newer than anything on a device
            "halfrows" if line.starts_with("GET") => {
                let all = self.accounts.lock().unwrap();
                let acc = all.get("t").unwrap();
                let late = 4_000_000_000_000i64;
                let mut lists = Vec::new();
                for (p, _) in acc.lists.values() {
                    lists.push(json!({"uid": p.uid, "name": p.name, "changed_at_ms": late, "gone_at_ms": null}));
                    lists.push(json!({"uid": p.uid, "name": p.name, "songs": "none", "changed_at_ms": late, "gone_at_ms": null}));
                    lists.push(json!({"uid": p.uid, "songs": [], "changed_at_ms": late, "gone_at_ms": null}));
                    lists.push(json!({"uid": p.uid, "name": p.name, "songs": [{"track": {}}], "changed_at_ms": late, "gone_at_ms": null}));
                }
                let likes: Vec<Value> = acc.likes.keys().flat_map(|k| [json!({"key": k, "gone_at_ms": late}), json!({"key": k, "liked_at_ms": 1, "gone_at_ms": "later"})]).collect();
                return (200, json!({"rev": acc.rev + 1, "likes": likes, "playlists": lists, "next": null}));
            }
            _ => {}
        }
        if line.contains("&page=") {
            let mut busy = self.busy.lock().unwrap();
            if *busy > 0 {
                *busy -= 1;
                return (429, json!({"message": "Too Many Attempts."}));
            }
        }
        if token == "picky" && line.starts_with("POST") {
            // as the admin refuses one broken row: the whole request, saying which
            let v: Value = serde_json::from_slice(body).unwrap();
            if let Some(i) = v["likes"].as_array().unwrap().iter().position(|l| l["key"] == "yt:bad") {
                return (422, json!({"message": "A song’s details are too long.", "errors": {format!("likes.{i}.track"): ["long"]}}));
            }
        }
        let mut all = self.accounts.lock().unwrap();
        let acc = all.entry(token.to_string()).or_default();
        if line.starts_with("POST") {
            let v: Value = serde_json::from_slice(body).unwrap();
            let next = acc.rev + 1;
            let mut changed = false;
            for l in v["likes"].as_array().unwrap() {
                let row = LikeRow { key: l["key"].as_str().unwrap().into(), track: l["track"].to_string(), liked_at_ms: l["liked_at_ms"].as_i64().unwrap(), gone_at_ms: l["gone_at_ms"].as_i64() };
                assert!(l["track"].get("file").is_none(), "a song's file path never leaves the device");
                let old = acc.likes.get(&row.key).map(|x| x.0.clone());
                let merged = merge_like(old.as_ref(), &row);
                if old.as_ref() != Some(&merged) {
                    acc.likes.insert(row.key.clone(), (merged, next));
                    changed = true;
                }
            }
            for p in v["playlists"].as_array().unwrap() {
                let songs = p["songs"].as_array().unwrap().iter().map(|s| (s["key"].as_str().unwrap().to_string(), s["track"].to_string())).collect();
                let row = PlaylistRow { uid: p["uid"].as_str().unwrap().into(), name: p["name"].as_str().unwrap().into(), songs, changed_at_ms: p["changed_at_ms"].as_i64().unwrap(), gone_at_ms: p["gone_at_ms"].as_i64() };
                let old = acc.lists.get(&row.uid).map(|x| x.0.clone());
                let merged = merge_playlist(old.as_ref(), &row);
                if old.as_ref() != Some(&merged) {
                    acc.lists.insert(row.uid.clone(), (merged, next));
                    changed = true;
                }
            }
            if changed {
                acc.rev = next;
            }
            return (200, json!({"rev": acc.rev, "likes": [], "playlists": []}));
        }
        // GET /api/music/library?since=N[&page=K]: pages of 2 songs, then 1 playlist (K = rows already given)
        let q = line.split_whitespace().nth(1).unwrap().split('?').nth(1).unwrap_or("");
        let arg = |name: &str| q.split('&').find_map(|kv| kv.strip_prefix(&format!("{name}="))).map(|v| v.parse::<i64>().unwrap());
        let since = arg("since").unwrap();
        let skip = arg("page").unwrap_or(0) as usize;
        let mut likes: Vec<_> = acc.likes.values().filter(|x| x.1 > since).cloned().collect();
        likes.sort_by_key(|x| (x.1, x.0.key.clone()));
        let mut lists: Vec<_> = acc.lists.values().filter(|x| x.1 > since).cloned().collect();
        lists.sort_by_key(|x| (x.1, x.0.uid.clone()));
        let rows: Vec<Value> = likes
            .iter()
            .map(|(l, _)| json!({"kind": "like", "key": l.key, "track": serde_json::from_str::<Value>(&l.track).unwrap(), "liked_at_ms": l.liked_at_ms, "gone_at_ms": l.gone_at_ms}))
            .chain(lists.iter().map(|(p, _)| {
                json!({"kind": "list", "uid": p.uid, "name": p.name, "songs": p.songs.iter().map(|(k, t)| json!({"key": k, "track": serde_json::from_str::<Value>(t).unwrap()})).collect::<Vec<_>>(), "changed_at_ms": p.changed_at_ms, "gone_at_ms": p.gone_at_ms})
            }))
            .collect();
        let page: Vec<&Value> = rows.iter().skip(skip).take(2).collect();
        let next = (skip + page.len() < rows.len()).then(|| (skip + page.len()).to_string());
        (200, json!({
            "rev": acc.rev,
            "likes": page.iter().filter(|r| r["kind"] == "like").collect::<Vec<_>>(),
            "playlists": page.iter().filter(|r| r["kind"] == "list").collect::<Vec<_>>(),
            "next": next,
        }))
    }
}

/// A device: its own database, applied as the engine would.
struct Device(Store);

impl Local for Device {
    fn unsent(&self) -> (Vec<LikeRow>, Vec<PlaylistRow>) {
        self.0.unsent()
    }
    fn mark_sent(&self, likes: &[LikeRow], lists: &[PlaylistRow]) {
        self.0.mark_sent(likes, lists)
    }
    fn apply(&self, likes: Vec<LikeRow>, lists: Vec<PlaylistRow>) -> bool {
        for l in &likes {
            self.0.apply_like(l);
        }
        for p in &lists {
            self.0.apply_playlist(p);
        }
        true
    }
    fn rev(&self) -> i64 {
        self.0.meta("sync_rev")
    }
    fn set_rev(&self, rev: i64) {
        self.0.set_meta("sync_rev", rev)
    }
    fn offset(&self) -> i64 {
        self.0.meta("sync_offset_ms")
    }
    fn set_offset(&self, ms: i64) {
        self.0.set_meta("sync_offset_ms", ms)
    }
    fn server_of(&self, _t: &Track) -> Option<(String, String)> {
        Some(("srv-1".into(), "Bassi's server".into()))
    }
    fn synced_for(&self) -> String {
        self.0.meta_text("sync_account")
    }
    fn set_synced_for(&self, who: &str) {
        self.0.set_meta_text("sync_account", who)
    }
    fn resend_all(&self) -> bool {
        self.0.resend_all();
        true
    }
    fn removals(&self, likes: &[LikeRow], lists: &[PlaylistRow]) -> Option<Removals> {
        Some(self.0.removals(likes, lists))
    }
    fn keep(&self, r: &Removals) -> bool {
        self.0.keep_removals(r);
        true
    }
    fn clear_gone(&self) -> bool {
        self.0.clear_gone();
        true
    }
    fn joined(&self) -> bool {
        self.0.meta("sync_joined") != 0
    }
    fn set_joined(&self, joined: bool) {
        self.0.set_meta("sync_joined", joined as i64)
    }
}

/// A device whose database can't take what comes from the account.
/// A device whose database fails at one thing.
struct Broken(Store, &'static str);

impl Local for Broken {
    fn unsent(&self) -> (Vec<LikeRow>, Vec<PlaylistRow>) {
        self.0.unsent()
    }
    fn mark_sent(&self, likes: &[LikeRow], lists: &[PlaylistRow]) {
        self.0.mark_sent(likes, lists)
    }
    fn apply(&self, _likes: Vec<LikeRow>, _lists: Vec<PlaylistRow>) -> bool {
        assert_eq!(self.1, "apply", "nothing is applied once the database has failed");
        false
    }
    fn rev(&self) -> i64 {
        self.0.meta("sync_rev")
    }
    fn set_rev(&self, rev: i64) {
        self.0.set_meta("sync_rev", rev)
    }
    fn offset(&self) -> i64 {
        self.0.meta("sync_offset_ms")
    }
    fn set_offset(&self, ms: i64) {
        self.0.set_meta("sync_offset_ms", ms)
    }
    fn server_of(&self, _t: &Track) -> Option<(String, String)> {
        None
    }
    fn synced_for(&self) -> String {
        self.0.meta_text("sync_account")
    }
    fn set_synced_for(&self, who: &str) {
        self.0.set_meta_text("sync_account", who)
    }
    fn resend_all(&self) -> bool {
        self.0.resend_all();
        true
    }
    fn removals(&self, likes: &[LikeRow], lists: &[PlaylistRow]) -> Option<Removals> {
        (self.1 != "removals").then(|| self.0.removals(likes, lists))
    }
    fn keep(&self, r: &Removals) -> bool {
        if self.1 == "keep" {
            return false;
        }
        self.0.keep_removals(r);
        true
    }
    fn clear_gone(&self) -> bool {
        if self.1 == "clear_gone" {
            return false;
        }
        self.0.clear_gone();
        true
    }
    fn joined(&self) -> bool {
        self.0.meta("sync_joined") != 0
    }
    fn set_joined(&self, joined: bool) {
        self.0.set_meta("sync_joined", joined as i64)
    }
}

fn song(id: &str) -> Track {
    Track { source: Source::YouTube, id: id.into(), title: format!("Song {id}"), artist: "A".into(), album: String::new(), seconds: 200, art: String::new(), format: "Opus".into(), file: Some(format!("/music/{id}.opus")), video: false, genres: None }
}

fn keys(d: &Device) -> Vec<String> {
    d.0.liked().iter().map(|t| t.key()).collect()
}

fn names(d: &Device) -> Vec<String> {
    let mut v: Vec<String> = d.0.playlists().into_iter().map(|p| format!("{}:{}", p.1, p.2.join(","))).collect();
    v.sort();
    v
}

fn pause() {
    std::thread::sleep(std::time::Duration::from_millis(3));
}

#[test]
fn two_devices_end_up_equal() {
    let admin = Admin::start();
    let (a, b) = (Device(Store::memory()), Device(Store::memory()));
    a.0.set_liked(&[song("1"), song("2")]);
    let road = a.0.create_playlist("Road");
    a.0.add_to_playlist(road, &song("1"));
    sync::round(&admin.base, "t", "A", &a).unwrap();
    sync::round(&admin.base, "t", "A", &b).unwrap();
    assert_eq!(keys(&b), keys(&a));
    assert_eq!(names(&b), ["Road:yt:1"]);

    // both offline: a unlikes 2 and renames; b likes 3 and adds a song
    pause();
    a.0.set_liked(&[song("1")]);
    a.0.rename_playlist(road, "Road trip");
    pause();
    b.0.set_liked(&[song("3"), song("1"), song("2")]);
    let gym = b.0.create_playlist("Gym");
    b.0.add_to_playlist(gym, &song("3"));
    for _ in 0..2 {
        sync::round(&admin.base, "t", "A", &a).unwrap();
        sync::round(&admin.base, "t", "A", &b).unwrap();
    }
    assert_eq!(keys(&a), ["yt:3", "yt:1"]);
    assert_eq!(keys(&b), keys(&a));
    assert_eq!(names(&a), ["Gym:yt:3", "Road trip:yt:1"]);
    assert_eq!(names(&b), names(&a));
    assert!(a.0.unsent().0.is_empty() && b.0.unsent().0.is_empty());
}

#[test]
fn first_sign_in_is_union() {
    let admin = Admin::start();
    let (a, b) = (Device(Store::memory()), Device(Store::memory()));
    a.0.set_liked(&[song("1"), song("2")]);
    sync::round(&admin.base, "u", "U", &a).unwrap();
    b.0.set_liked(&[song("2"), song("9")]);
    sync::round(&admin.base, "u", "U", &b).unwrap();
    let mut got = keys(&b);
    got.sort();
    assert_eq!(got, ["yt:1", "yt:2", "yt:9"]);
}

#[test]
fn revoked_token_signs_out_keeps_lists() {
    let admin = Admin::start();
    let a = Device(Store::memory());
    a.0.set_liked(&[song("1")]);
    assert!(matches!(sync::round(&admin.base, "revoked", "R", &a), Err(Failure::SignInAgain)));
    assert_eq!(keys(&a), ["yt:1"]);
    assert_eq!(a.0.unsent().0.len(), 1);
}

#[test]
fn too_big_keeps_local() {
    let admin = Admin::start();
    let a = Device(Store::memory());
    a.0.set_liked(&[song("1")]);
    match sync::round(&admin.base, "too-big", "T", &a) {
        Err(Failure::Refused(m)) => assert!(m.contains("bigger")),
        other => panic!("{other:?}"),
    }
    assert_eq!(keys(&a), ["yt:1"]);
    assert_eq!(a.0.unsent().0.len(), 1);
}

#[test]
fn server_song_carries_its_server_and_never_its_file() {
    let mut t = song("x");
    t.source = Source::Server;
    t.id = "https://music.example.com/api/songs/x".into();
    let wire = sync::wire_track(&t.to_json().to_string(), Some(("srv-1".into(), "Bassi's server".into())));
    assert!(wire.get("file").is_none());
    assert_eq!(wire["server"], json!({"id": "srv-1", "name": "Bassi's server"}));
}

#[test]
fn long_song_details_are_trimmed_to_2_kb() {
    let mut t = song("x");
    t.art = "https://e.com/".to_string() + &"a".repeat(3000);
    t.album = "b".repeat(3000);
    let wire = sync::wire_track(&t.to_json().to_string(), None);
    assert!(wire.to_string().len() <= 2048);
    assert_eq!(wire["title"], "Song x");
}

#[test]
fn reads_the_servers_clock() {
    assert_eq!(sync::http_date_ms("Thu, 01 Jan 2032 00:00:00 GMT"), Some(1_956_528_000_000));
    assert_eq!(sync::http_date_ms("Wed, 17 Dec 2026 10:18:37 GMT"), Some(1_797_502_717_000));
    assert_eq!(sync::http_date_ms("nonsense"), None);
}

#[test]
fn another_account_gets_everything() {
    let admin = Admin::start();
    // account B already has a song (from its own phone), at a lower rev than A will reach
    let phone = Device(Store::memory());
    phone.0.set_liked(&[song("b1")]);
    sync::round(&admin.base, "b", "B", &phone).unwrap();
    let a = Device(Store::memory());
    a.0.set_liked(&[song("1"), song("2")]);
    for _ in 0..3 {
        a.0.set_liked(&[song("1"), song("2"), song("3")]);
        sync::round(&admin.base, "a", "A", &a).unwrap();
        a.0.set_liked(&[song("1"), song("2")]);
        sync::round(&admin.base, "a", "A", &a).unwrap();
    }
    // signed out of A, into B: B's songs arrive, and this computer's go to B too
    sync::round(&admin.base, "b", "B", &a).unwrap();
    let mut got = keys(&a);
    got.sort();
    assert_eq!(got, ["yt:1", "yt:2", "yt:b1"]);
    sync::round(&admin.base, "b", "B", &phone).unwrap();
    let mut on_phone = keys(&phone);
    on_phone.sort();
    assert_eq!(on_phone, ["yt:1", "yt:2", "yt:b1"]);
}

#[test]
fn rev_waits_when_changes_cant_be_kept() {
    let admin = Admin::start();
    let a = Device(Store::memory());
    a.0.set_liked(&[song("1")]);
    sync::round(&admin.base, "t", "A", &a).unwrap();
    let b = Broken(Store::memory(), "apply");
    assert!(sync::round(&admin.base, "t", "A", &b).is_err());
    assert_eq!(b.rev(), 0, "what wasn't kept is asked for again");
}

#[test]
fn too_big_still_brings_other_devices_changes() {
    let admin = Admin::start();
    // the account (refusing more) already has a song from another device
    let mut likes = HashMap::new();
    let row = LikeRow { key: "yt:9".into(), track: song("9").to_json().to_string(), liked_at_ms: 1_956_000_000_000, gone_at_ms: None };
    likes.insert(row.key.clone(), (row, 1));
    admin.accounts.lock().unwrap().insert("too-big".into(), Account { rev: 1, likes, lists: HashMap::new() });
    let a = Device(Store::memory());
    a.0.set_liked(&[song("1")]);
    assert!(matches!(sync::round(&admin.base, "too-big", "T", &a), Err(Failure::Refused(_))));
    let mut got = keys(&a);
    got.sort();
    assert_eq!(got, ["yt:1", "yt:9"]);
}

#[test]
fn first_round_sends_in_the_servers_time() {
    // the stand-in admin's clock says 2032: a like made now goes in 2032's time, not this computer's
    let admin = Admin::start();
    let a = Device(Store::memory());
    a.0.set_liked(&[song("1")]);
    sync::round(&admin.base, "t", "A", &a).unwrap();
    let kept = admin.accounts.lock().unwrap()["t"].likes["yt:1"].0.liked_at_ms;
    assert!((kept - 1_956_528_000_000).abs() < 120_000, "{kept}");
}

#[test]
fn a_picture_that_isnt_a_web_address_stays_here() {
    let mut t = song("x");
    t.art = "/home/me/.cache/radiance-music/art/x.jpg".into();
    let wire = sync::wire_track(&t.to_json().to_string(), None);
    assert!(wire.get("art").is_none_or(|a| a == ""));
    t.art = "https://i.ytimg.com/vi/x/hq.jpg".into();
    assert_eq!(sync::wire_track(&t.to_json().to_string(), None)["art"], "https://i.ytimg.com/vi/x/hq.jpg");
}

fn many(range: std::ops::Range<u32>) -> Vec<Track> {
    range.map(|i| song(&i.to_string())).collect()
}

/// Two devices on one account, 40 songs each, then the second unlikes all but `left`.
fn cleared_elsewhere(admin: &Admin, left: u32) -> (Device, Device) {
    let (a, b) = (Device(Store::memory()), Device(Store::memory()));
    a.0.set_liked(&many(0..40));
    sync::round(&admin.base, "t", "A", &a).unwrap();
    sync::round(&admin.base, "t", "A", &b).unwrap();
    pause();
    b.0.set_liked(&many(0..left));
    sync::round(&admin.base, "t", "A", &b).unwrap();
    (a, b)
}

#[test]
fn many_removals_at_once_wait_to_be_asked_then_go() {
    let admin = Admin::start();
    let (a, _b) = cleared_elsewhere(&admin, 0);
    for _ in 0..2 {
        assert_eq!(counts(sync::round(&admin.base, "t", "A", &a).unwrap()), Some((40, 0, 0)));
        assert_eq!(a.0.liked().len(), 40, "nothing is taken out while it waits");
    }
    let held = sync::round(&admin.base, "t", "A", &a).unwrap().unwrap();
    let mut asking = answered(Decision::Remove, held);
    assert_eq!(sync::round_decided(&admin.base, "t", "A", &a, &mut asking).unwrap(), None);
    assert!(a.0.liked().is_empty() && asking.said.is_none());
}

#[test]
fn many_removals_kept_go_back_to_the_account() {
    let admin = Admin::start();
    let (a, b) = cleared_elsewhere(&admin, 2);
    let held = sync::round(&admin.base, "t", "A", &a).unwrap().unwrap();
    pause();
    sync::round_decided(&admin.base, "t", "A", &a, &mut answered(Decision::Keep, held)).unwrap();
    assert_eq!(a.0.liked().len(), 40);
    assert_eq!(sync::round(&admin.base, "t", "A", &a).unwrap(), None);
    sync::round(&admin.base, "t", "A", &b).unwrap();
    assert_eq!(b.0.liked().len(), 40, "back on the other device too");
}

#[test]
fn a_few_removals_are_just_taken() {
    let admin = Admin::start();
    let (a, _b) = cleared_elsewhere(&admin, 37);
    assert_eq!(sync::round(&admin.base, "t", "A", &a).unwrap(), None);
    assert_eq!(a.0.liked().len(), 37);
}

#[test]
fn joining_takes_nothing_out() {
    let admin = Admin::start();
    let phone = Device(Store::memory());
    phone.0.set_liked(&[song("1"), song("2")]);
    sync::round(&admin.base, "t", "A", &phone).unwrap();
    let computer = Device(Store::memory());
    computer.0.set_liked(&[song("1"), song("3")]);
    pause();
    phone.0.set_liked(&[song("2")]); // unliked on the phone after the computer liked it
    sync::round(&admin.base, "t", "A", &phone).unwrap();
    pause();
    sync::round(&admin.base, "t", "A", &computer).unwrap();
    let mut got = keys(&computer);
    got.sort();
    assert_eq!(got, ["yt:1", "yt:2", "yt:3"]);
    sync::round(&admin.base, "t", "A", &phone).unwrap();
    assert_eq!(phone.0.liked().len(), 3);
}

#[test]
fn an_empty_or_broken_answer_takes_nothing_out() {
    let admin = Admin::start();
    for token in ["empty", "nonsense", "down"] {
        let a = Device(Store::memory());
        a.0.set_liked(&many(0..40));
        a.0.create_playlist("Road");
        a.set_synced_for("A");
        a.set_joined(true);
        a.set_rev(7);
        let _ = sync::round(&admin.base, token, "A", &a);
        assert_eq!((a.0.liked().len(), a.0.playlists().len()), (40, 1), "{token}");
    }
}

#[test]
fn another_account_doesnt_hear_the_first_ones_unlikes() {
    let admin = Admin::start();
    let phone = Device(Store::memory());
    phone.0.set_liked(&[song("1")]);
    sync::round(&admin.base, "b", "B", &phone).unwrap();
    pause();
    let computer = Device(Store::memory());
    computer.0.set_liked(&[song("1"), song("2")]);
    sync::round(&admin.base, "a", "A", &computer).unwrap();
    computer.0.set_liked(&[song("2")]); // unliked while on account A
    sync::round(&admin.base, "b", "B", &computer).unwrap();
    sync::round(&admin.base, "b", "B", &phone).unwrap();
    let mut got = keys(&phone);
    got.sort();
    assert_eq!(got, ["yt:1", "yt:2"]);
}

#[test]
fn a_playlist_delete_not_sent_yet_survives_an_edit_from_elsewhere() {
    let admin = Admin::start();
    let (a, b) = (Device(Store::memory()), Device(Store::memory()));
    let id = a.0.create_playlist("Road");
    sync::round(&admin.base, "t", "A", &a).unwrap();
    sync::round(&admin.base, "t", "A", &b).unwrap();
    pause();
    b.0.rename_playlist(1, "Road trip");
    sync::round(&admin.base, "t", "A", &b).unwrap();
    pause();
    a.0.delete_playlist(id);
    sync::round(&admin.base, "t", "A", &a).unwrap();
    sync::round(&admin.base, "t", "A", &b).unwrap();
    assert!(a.0.playlists().is_empty() && b.0.playlists().is_empty(), "{:?} {:?}", a.0.playlists(), b.0.playlists());
}

#[test]
fn one_row_the_account_wont_take_doesnt_hold_the_rest() {
    let admin = Admin::start();
    let a = Device(Store::memory());
    a.0.set_liked(&[song("1"), song("bad"), song("2")]);
    a.0.create_playlist("Road");
    assert!(matches!(sync::round(&admin.base, "picky", "P", &a), Err(Failure::Refused(_))));
    let all = admin.accounts.lock().unwrap();
    assert_eq!((all["picky"].likes.len(), all["picky"].lists.len()), (2, 1));
    let (likes, lists) = a.0.unsent();
    assert_eq!((likes.len(), likes[0].key.as_str(), lists.len()), (1, "yt:bad", 0));
    assert_eq!(a.0.liked().len(), 3);
}

#[test]
fn a_busy_admin_is_waited_for_between_pages() {
    let admin = Admin::start();
    let (a, b) = (Device(Store::memory()), Device(Store::memory()));
    a.0.set_liked(&many(0..9));
    sync::round(&admin.base, "t", "A", &a).unwrap();
    *admin.busy.lock().unwrap() = 2;
    sync::round(&admin.base, "t", "A", &b).unwrap();
    assert_eq!(b.0.liked().len(), 9);
}

#[test]
fn an_account_made_again_gets_everything_again() {
    let admin = Admin::start();
    let a = Device(Store::memory());
    a.0.set_liked(&many(0..10));
    sync::round(&admin.base, "t", "A", &a).unwrap();
    sync::round(&admin.base, "t", "A", &a).unwrap();
    admin.accounts.lock().unwrap().remove("t"); // removed and made again: its rev starts over
    sync::round(&admin.base, "t", "A", &a).unwrap();
    assert_eq!(a.0.liked().len(), 10);
    assert_eq!(admin.accounts.lock().unwrap()["t"].likes.len(), 10);
}

#[test]
fn details_are_measured_as_the_admin_measures_them() {
    // 300 Japanese characters are 900 bytes here, 1800 as PHP writes them
    let mut t = song("x");
    t.title = "歌".repeat(300);
    t.artist = "手".repeat(300);
    t.art = "https://e.com/a".into();
    let wire = sync::wire_track(&t.to_json().to_string(), None);
    assert!(sync::php_len(&wire) <= sync::MOST_TRACK, "{}", sync::php_len(&wire));
    assert_eq!(sync::php_len(&json!({"a": "/é", "b": ""})), r#"{"a":"\/\u00e9","b":null}"#.len());
}

#[test]
fn a_big_library_goes_and_comes_in_parts() {
    let admin = Admin::start();
    let (a, b) = (Device(Store::memory()), Device(Store::memory()));
    a.0.set_liked(&many(0..1200));
    sync::round(&admin.base, "t", "A", &a).unwrap();
    assert!(a.0.unsent().0.is_empty());
    assert_eq!(admin.accounts.lock().unwrap()["t"].likes.len(), 1200);
    let started = std::time::Instant::now();
    sync::round(&admin.base, "t", "A", &b).unwrap();
    assert_eq!(b.0.liked().len(), 1200);
    println!("1200 songs joined in {:?}", started.elapsed());
}

fn counts(held: Option<Held>) -> Option<(usize, usize, usize)> {
    held.map(|h| (h.songs, h.lists, h.cut))
}

fn answered(answer: Decision, held: Held) -> Asking {
    let mut asking = Asking::default();
    asking.said = Some((answer, held.set));
    asking
}

#[test]
fn a_database_that_cant_say_what_would_go_stops_the_round() {
    let admin = Admin::start();
    let a = Device(Store::memory());
    a.0.set_liked(&[song("1")]);
    sync::round(&admin.base, "t", "A", &a).unwrap();
    pause();
    a.0.set_liked(&[]);
    sync::round(&admin.base, "t", "A", &a).unwrap();
    for what in ["removals", "keep"] {
        // liked here before the unlike elsewhere was heard of: joining would keep it
        let b = Broken(Store::memory(), what);
        b.0.set_liked(&[song("1")]);
        assert!(sync::round(&admin.base, "t", "A", &b).is_err(), "{what}");
        assert_eq!((b.rev(), b.joined(), b.0.liked().len()), (0, false, 1), "{what}");
    }
    let c = Broken(Store::memory(), "clear_gone");
    assert!(sync::round(&admin.base, "t", "A", &c).is_err());
    assert_eq!(c.synced_for(), "", "still to be done next round");
}

/// Two devices with a playlist of 10; `b` then keeps only its first `left` songs.
fn cut_elsewhere(admin: &Admin, left: usize) -> (Device, Device) {
    let (a, b) = (Device(Store::memory()), Device(Store::memory()));
    let id = a.0.create_playlist("Road");
    for t in many(0..10) {
        a.0.add_to_playlist(id, &t);
    }
    sync::round(&admin.base, "t", "A", &a).unwrap();
    sync::round(&admin.base, "t", "A", &b).unwrap();
    pause();
    for t in many(left as u32..10) {
        b.0.remove_from_playlist(1, &t.key());
    }
    sync::round(&admin.base, "t", "A", &b).unwrap();
    (a, b)
}

#[test]
fn a_playlist_emptied_or_much_cut_elsewhere_waits_to_be_asked() {
    for left in [0, 3] {
        let admin = Admin::start();
        let (a, b) = cut_elsewhere(&admin, left);
        let held = sync::round(&admin.base, "t", "A", &a).unwrap();
        assert_eq!(counts(held), Some((0, 0, 1)), "{left}");
        assert_eq!(a.0.playlists()[0].2.len(), 10, "nothing is taken out while it waits");
        pause();
        sync::round_decided(&admin.base, "t", "A", &a, &mut answered(Decision::Keep, held.unwrap())).unwrap();
        assert_eq!(a.0.playlists()[0].2.len(), 10);
        sync::round(&admin.base, "t", "A", &b).unwrap();
        assert_eq!(b.0.playlists()[0].2.len(), 10, "back on the other device");
    }
}

#[test]
fn a_song_or_two_off_a_playlist_is_just_taken() {
    let admin = Admin::start();
    let (a, _b) = cut_elsewhere(&admin, 8);
    assert_eq!(sync::round(&admin.base, "t", "A", &a).unwrap(), None);
    assert_eq!(a.0.playlists()[0].2.len(), 8);
}

#[test]
fn rows_with_missing_fields_are_skipped_never_read_as_empty() {
    let admin = Admin::start();
    let a = Device(Store::memory());
    a.0.set_liked(&[song("1")]);
    let id = a.0.create_playlist("Road");
    a.0.add_to_playlist(id, &song("1"));
    sync::round(&admin.base, "t", "A", &a).unwrap();
    assert_eq!(sync::round(&admin.base, "halfrows", "A", &a).unwrap(), None);
    assert_eq!(a.0.liked().len(), 1);
    let lists = a.0.playlists();
    assert_eq!((lists[0].1.as_str(), lists[0].2.len()), ("Road", 1));
}

#[test]
fn an_answer_counts_only_for_the_songs_it_was_given_for() {
    let admin = Admin::start();
    let (a, b) = cleared_elsewhere(&admin, 10);
    let shown = sync::round(&admin.base, "t", "A", &a).unwrap().unwrap();
    assert_eq!(shown.songs, 30);
    pause();
    b.0.set_liked(&[]);
    sync::round(&admin.base, "t", "A", &b).unwrap();
    let mut asking = answered(Decision::Remove, shown);
    let held = sync::round_decided(&admin.base, "t", "A", &a, &mut asking).unwrap();
    assert_eq!(counts(held), Some((40, 0, 0)), "more than was answered about");
    assert_eq!(a.0.liked().len(), 40);
    assert_ne!(held.unwrap().set, shown.set, "the new set is what's asked about now");
    // then fewer than would be asked about on their own: still not what was answered about
    pause();
    b.0.set_liked(&many(0..35));
    sync::round(&admin.base, "t", "A", &b).unwrap();
    asking.said = Some((Decision::Remove, held.unwrap().set));
    for _ in 0..2 {
        assert_eq!(counts(sync::round_decided(&admin.base, "t", "A", &a, &mut asking).unwrap()), Some((5, 0, 0)));
        assert_eq!(a.0.liked().len(), 40);
    }
}

#[test]
fn an_answer_is_dropped_with_the_sign_in() {
    let mut asking = Asking::default();
    asking.for_sign_in("one");
    asking.said = Some((Decision::Remove, 7));
    asking.for_sign_in("one");
    assert!(asking.said.is_some());
    for next in ["", "two"] {
        asking.said = Some((Decision::Remove, 7));
        asking.for_sign_in(next);
        assert!(asking.said.is_none(), "{next:?}: signed out, syncing off or another sign-in");
    }
    // another account on the same device: asked about nothing, and nothing goes
    let admin = Admin::start();
    let (a, _b) = cleared_elsewhere(&admin, 0);
    let held = sync::round(&admin.base, "t", "A", &a).unwrap().unwrap();
    sync::round_decided(&admin.base, "t", "B", &a, &mut answered(Decision::Remove, held)).unwrap();
    assert_eq!(a.0.liked().len(), 40);
}

#[test]
fn the_log_never_carries_the_screens_message() {
    for f in [Failure::Refused("“Secret list” is too long".into()), Failure::Other("Secret list".into())] {
        assert!(!sync::log_line(&f).contains("Secret"));
    }
    let h = Held { songs: 0, lists: 1, cut: 2, set: 0 };
    assert_eq!(sync::held_words(h), "1 playlist and most songs in 2 playlists removed on another device. Nothing is removed here until you choose.");
}

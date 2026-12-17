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
use radiance_engine::sync::{self, Local};
use serde_json::{json, Value};

#[derive(Default)]
struct Account {
    rev: i64,
    likes: HashMap<String, (LikeRow, i64)>,
    lists: HashMap<String, (PlaylistRow, i64)>,
}

/// The stand-in admin: one account per token; "too-big" answers 413; "revoked" answers 401.
struct Admin {
    accounts: Mutex<HashMap<String, Account>>,
    base: String,
}

impl Admin {
    fn start() -> Arc<Admin> {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let admin = Arc::new(Admin { accounts: Mutex::new(HashMap::new()), base: format!("http://{}", listener.local_addr().unwrap()) });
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
        let _ = write!(stream, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nDate: Thu, 01 Jan 2032 00:00:00 GMT\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
    }

    fn answer(&self, line: &str, token: &str, body: &[u8]) -> (u16, Value) {
        if token == "revoked" {
            return (401, json!({"error": "invalid_token"}));
        }
        if token == "too-big" && line.starts_with("POST") {
            return (413, json!({"error": "too_big", "message": "Your library is bigger than Radiance Music keeps."}));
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
    sync::round(&admin.base, "t", &a).unwrap();
    sync::round(&admin.base, "t", &b).unwrap();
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
        sync::round(&admin.base, "t", &a).unwrap();
        sync::round(&admin.base, "t", &b).unwrap();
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
    sync::round(&admin.base, "u", &a).unwrap();
    b.0.set_liked(&[song("2"), song("9")]);
    sync::round(&admin.base, "u", &b).unwrap();
    let mut got = keys(&b);
    got.sort();
    assert_eq!(got, ["yt:1", "yt:2", "yt:9"]);
}

#[test]
fn revoked_token_signs_out_keeps_lists() {
    let admin = Admin::start();
    let a = Device(Store::memory());
    a.0.set_liked(&[song("1")]);
    assert!(matches!(sync::round(&admin.base, "revoked", &a), Err(Failure::SignInAgain)));
    assert_eq!(keys(&a), ["yt:1"]);
    assert_eq!(a.0.unsent().0.len(), 1);
}

#[test]
fn too_big_keeps_local() {
    let admin = Admin::start();
    let a = Device(Store::memory());
    a.0.set_liked(&[song("1")]);
    match sync::round(&admin.base, "too-big", &a) {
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

//! The server end to end, over real HTTP on 127.0.0.1: setup → invite → join
//! → tokens, removing people and devices, the library and its files (Range),
//! the split queue (with the stand-in engine), the listening
//! party (its states, a late joiner's position, the WebSocket) and /api/time.

use std::path::{Path, PathBuf};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use reqwest::{Client, StatusCode};
use serde_json::{json, Value};


struct Server {
    base: String,
    dir: PathBuf,
    http: Client,
}

impl Server {
    fn library(&self) -> PathBuf {
        self.dir.join("data/library")
    }

    async fn get(&self, path: &str, token: Option<&str>) -> (StatusCode, Value) {
        let mut req = self.http.get(format!("{}{path}", self.base));
        if let Some(t) = token {
            req = req.bearer_auth(t);
        }
        let res = req.send().await.unwrap();
        let status = res.status();
        (status, res.json().await.unwrap_or(Value::Null))
    }

    async fn post(&self, path: &str, token: Option<&str>, body: Value) -> (StatusCode, Value) {
        let mut req = self.http.post(format!("{}{path}", self.base)).json(&body);
        if let Some(t) = token {
            req = req.bearer_auth(t);
        }
        let res = req.send().await.unwrap();
        let status = res.status();
        (status, res.json().await.unwrap_or(Value::Null))
    }

    async fn delete(&self, path: &str, token: &str) -> (StatusCode, Value) {
        let res = self.http.delete(format!("{}{path}", self.base)).bearer_auth(token).send().await.unwrap();
        let status = res.status();
        (status, res.json().await.unwrap_or(Value::Null))
    }

    /// The owner set up: their browser's token.
    async fn setup(&self, name: &str) -> String {
        let (s, v) = self.post("/api/setup", None, json!({ "name": name, "key": TEST_KEY })).await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
        v["token"].as_str().unwrap().to_string()
    }

    /// A friend invited and joined: (their token, their person id).
    async fn friend(&self, owner: &str, name: &str) -> (String, i64) {
        let (s, inv) = self.post("/api/invites", Some(owner), json!({ "name": name })).await;
        assert_eq!(s, StatusCode::CREATED, "{inv}");
        let (s, j) = self.post("/api/join", None, json!({ "code": inv["code"], "device_name": format!("{name}'s phone") })).await;
        assert_eq!(s, StatusCode::CREATED, "{j}");
        (j["token"].as_str().unwrap().to_string(), j["person"]["id"].as_i64().unwrap())
    }
}

/// The setup key the test servers are deployed with.
const TEST_KEY: &str = "Our-Test-Key-1234";

/// A fresh server on its own port and data folder. `splits`: the stand-in
/// engine splits, or says it can't (no splitter here).
async fn server(splits: bool) -> Server {
    server_with(splits, Some(TEST_KEY)).await
}

/// …and its setup key from the deploy (None: the server makes one).
async fn server_with(splits: bool, setup_key: Option<&str>) -> Server {
    let dir = test_dir();
    server_in(dir, splits, setup_key).await
}

fn test_dir() -> PathBuf {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("rms-test-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn config(dir: &Path, setup_key: Option<&str>, threads: usize) -> rms::Config {
    rms::Config {
        data: dir.join("data"),
        bind: "127.0.0.1:0".into(),
        domain: None,
        public_url: None,
        setup_key: setup_key.map(String::from),
        threads,
    }
}

async fn server_in(dir: PathBuf, splits: bool, setup_key: Option<&str>) -> Server {
    let cfg = config(&dir, setup_key, 2);
    let engine = std::sync::Arc::new(rms::engine::StandIn::new(dir.clone(), splits));
    let app = rms::open_with(cfg, engine).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, rms::router(app)).await.unwrap() });
    Server { base, dir, http: Client::new() }
}

/// A FLAC file's header (44.1 kHz) saying it's `ms` long, and some bytes.
fn flac(ms: u64) -> Vec<u8> {
    let (rate, samples) = (44_100u64, 44_100 * ms / 1000);
    let mut v = b"fLaC".to_vec();
    v.extend([0x80, 0, 0, 34]);
    let mut si = [0u8; 34];
    si[10] = (rate >> 12) as u8;
    si[11] = (rate >> 4) as u8;
    si[12] = (((rate & 0xf) << 4) as u8) | 2;
    si[13] = 0xf0 | ((samples >> 32) & 0xf) as u8;
    si[14..18].copy_from_slice(&(samples as u32).to_be_bytes());
    v.extend(si);
    v.extend((0..3000u32).map(|i| (i % 251) as u8));
    v
}

fn put(dir: &Path, name: &str, bytes: &[u8]) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join(name), bytes).unwrap();
}

async fn wait_for<F: Fn(&Value) -> bool>(s: &Server, path: &str, token: Option<&str>, ok: F, secs: u64) -> Value {
    let until = std::time::Instant::now() + Duration::from_secs(secs);
    loop {
        let (_, v) = s.get(path, token).await;
        if ok(&v) {
            return v;
        }
        assert!(std::time::Instant::now() < until, "waited {secs} s for {path}: {v}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn setup_invite_join_and_tokens() {
    let s = server(true).await;
    let (st, v) = s.get("/api/status", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["needs_setup"], true);
    assert!(v["server"].is_null());
    let page = s.http.get(format!("{}/", s.base)).send().await.unwrap();
    assert_eq!(page.status(), StatusCode::OK);
    assert!(page.text().await.unwrap().contains("Radiance Music Server"));

    // the setup page: a name is needed
    let (st, _) = s.post("/api/setup", None, json!({ "name": "   ", "key": TEST_KEY })).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    // the setup key (owner, 2026-11-01): missing or wrong, refused, saying where to find it
    assert_eq!(v["setup_key_needed"], true);
    let (st, v) = s.post("/api/setup", None, json!({ "name": "Bassi" })).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    assert!(v["error"].as_str().unwrap().contains("Docker Manager"), "{v}");
    let (st, v) = s.post("/api/setup", None, json!({ "name": "Bassi", "key": "Our-Test-Key-9999" })).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    assert!(v["error"].as_str().unwrap().contains("isn't right"), "{v}");
    let (_, v) = s.get("/api/status", None).await;
    assert_eq!(v["needs_setup"], true, "a wrong key sets nothing up");
    // the right one, typed loosely (no dashes, small letters)
    let (st, setup) = s.post("/api/setup", None, json!({ "name": "Bassi", "key": "ourtestkey1234" })).await;
    assert_eq!(st, StatusCode::CREATED);
    assert_eq!(setup["server"]["name"], "Bassi's server");
    let owner = setup["token"].as_str().unwrap().to_string();
    assert_eq!(owner.len(), 64);
    let link = setup["invite"]["link"].as_str().unwrap();
    assert!(link.starts_with(&format!("{}/join/", s.base)), "{link}");
    assert!(setup["invite"]["qr_svg"].as_str().unwrap().starts_with("<svg"));
    // only once (even with the key)
    let (st, _) = s.post("/api/setup", None, json!({ "name": "Someone Else", "key": TEST_KEY })).await;
    assert_eq!(st, StatusCode::CONFLICT);
    let (_, v) = s.get("/api/status", None).await;
    assert_eq!(v["server"], "Bassi's server");
    assert_eq!(v["needs_setup"], false);

    // tokens: none, a wrong one, the owner's
    let (st, v) = s.get("/api/me", None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    assert!(v["error"].as_str().unwrap().contains("key"));
    let (st, _) = s.get("/api/me", Some("not-a-token")).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    let (st, me) = s.get("/api/me", Some(&owner)).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(me["person"]["role"], "owner");
    assert_eq!(me["server"]["name"], "Bassi's server");
    // the database keeps only the token's hash
    let db = rusqlite::Connection::open(s.dir.join("data/server.db")).unwrap();
    let kept: String = db.query_row("SELECT token_sha256 FROM devices LIMIT 1", [], |r| r.get(0)).unwrap();
    assert_ne!(kept, owner);
    assert_eq!(kept.len(), 64);

    // an invite for a friend: its page, then the app joins with its code
    let (st, inv) = s.post("/api/invites", Some(&owner), json!({ "name": "Mika" })).await;
    assert_eq!(st, StatusCode::CREATED);
    let code = inv["code"].as_str().unwrap().to_string();
    assert_eq!(code.len(), 14, "XXXX-XXXX-XXXX: {code}");
    let page = s.http.get(format!("{}/join/{code}", s.base)).send().await.unwrap();
    assert_eq!(page.status(), StatusCode::OK);
    let html = page.text().await.unwrap();
    assert!(html.contains("Bassi&#39;s server") && html.contains("Mika") && html.contains("<svg"), "{html}");
    let typed = code.replace('-', "").to_lowercase();
    let (st, joined) = s.post("/api/join", None, json!({ "code": typed, "device_name": "Mika's phone" })).await;
    assert_eq!(st, StatusCode::CREATED, "{joined}");
    let mika = joined["token"].as_str().unwrap().to_string();
    assert_eq!(joined["person"]["name"], "Mika");
    assert_eq!(joined["server"]["name"], "Bassi's server");
    // one-time
    let (st, v) = s.post("/api/join", None, json!({ "code": code })).await;
    assert_eq!(st, StatusCode::GONE, "{v}");
    let page = s.http.get(format!("{}/join/{code}", s.base)).send().await.unwrap();
    assert_eq!(page.status(), StatusCode::NOT_FOUND);
    let (st, _) = s.post("/api/join", None, json!({ "code": "AAAA-BBBB-CCCC" })).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (_, me) = s.get("/api/me", Some(&mika)).await;
    assert_eq!(me["person"]["role"], "friend");
    assert_eq!(me["device"]["name"], "Mika's phone");
    // friends don't manage the server
    let (st, _) = s.post("/api/invites", Some(&mika), json!({ "name": "Someone" })).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    let (st, _) = s.get("/api/people", Some(&mika)).await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    // the owner's own app joins with the link from the setup page
    let (st, app) = s.post("/api/join", None, json!({ "code": setup["invite"]["code"], "device_name": "Bassi's S24" })).await;
    assert_eq!(st, StatusCode::CREATED);
    assert_eq!(app["person"]["role"], "owner");
    let (_, people) = s.get("/api/people", Some(&owner)).await;
    let list = people["people"].as_array().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0]["name"], "Bassi");
    assert_eq!(list[0]["devices"].as_array().unwrap().len(), 2);
    assert_eq!(list[1]["devices"][0]["name"], "Mika's phone");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn removing_devices_friends_and_invites() {
    let s = server(true).await;
    let owner = s.setup("Bassi").await;
    let (mika, mika_id) = s.friend(&owner, "Mika").await;
    let (_, me) = s.get("/api/me", Some(&mika)).await;
    let device = me["device"]["id"].as_i64().unwrap();

    // a device removed stops working at once
    let (st, _) = s.post(&format!("/api/devices/{device}/revoke"), Some(&owner), json!({})).await;
    assert_eq!(st, StatusCode::OK);
    let (st, v) = s.get("/api/me", Some(&mika)).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    assert!(v["error"].as_str().unwrap().contains("removed"));

    // a new invite for the same friend (their next device)
    let (st, inv) = s.post("/api/invites", Some(&owner), json!({ "person": mika_id })).await;
    assert_eq!(st, StatusCode::CREATED);
    let (_, j) = s.post("/api/join", None, json!({ "code": inv["code"], "device_name": "Mika's laptop" })).await;
    let laptop = j["token"].as_str().unwrap().to_string();
    let (st, _) = s.get("/api/me", Some(&laptop)).await;
    assert_eq!(st, StatusCode::OK);

    // an invite taken back can't be used
    let (_, inv) = s.post("/api/invites", Some(&owner), json!({ "person": mika_id })).await;
    let open_codes = |v: &Value| v["invites"].as_array().unwrap().iter().map(|i| i["code"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    let (_, open) = s.get("/api/invites", Some(&owner)).await;
    // this one, and the owner's own link from the setup page (not used yet)
    assert_eq!(open_codes(&open).len(), 2);
    assert!(open_codes(&open).contains(&inv["code"].as_str().unwrap().to_string()));
    let (st, _) = s.delete(&format!("/api/invites/{}", inv["code"].as_str().unwrap()), &owner).await;
    assert_eq!(st, StatusCode::OK);
    let (st, _) = s.post("/api/join", None, json!({ "code": inv["code"] })).await;
    assert_eq!(st, StatusCode::GONE);
    let (_, open) = s.get("/api/invites", Some(&owner)).await;
    assert!(!open_codes(&open).contains(&inv["code"].as_str().unwrap().to_string()));
    assert_eq!(open_codes(&open).len(), 1);

    // the owner can't remove themselves, nor their last device
    let (_, me) = s.get("/api/me", Some(&owner)).await;
    let (st, _) = s.post(&format!("/api/people/{}/revoke", me["person"]["id"]), Some(&owner), json!({})).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    let (st, _) = s.post(&format!("/api/devices/{}/revoke", me["device"]["id"]), Some(&owner), json!({})).await;
    assert_eq!(st, StatusCode::CONFLICT);
    // a friend can't remove someone else's device
    let (st, _) = s.post(&format!("/api/devices/{}/revoke", me["device"]["id"]), Some(&laptop), json!({})).await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    // a friend removed: every device of theirs stops, and their open invites go
    let (_, inv) = s.post("/api/invites", Some(&owner), json!({ "person": mika_id })).await;
    let (st, _) = s.post(&format!("/api/people/{mika_id}/revoke"), Some(&owner), json!({})).await;
    assert_eq!(st, StatusCode::OK);
    let (st, _) = s.get("/api/me", Some(&laptop)).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    let (st, _) = s.post("/api/join", None, json!({ "code": inv["code"] })).await;
    assert_eq!(st, StatusCode::GONE);
    let (_, people) = s.get("/api/people", Some(&owner)).await;
    let mika_row = people["people"].as_array().unwrap().iter().find(|p| p["id"] == mika_id).unwrap().clone();
    assert_eq!(mika_row["removed"], true);
    // and can't be invited by id again
    let (st, _) = s.post("/api/invites", Some(&owner), json!({ "person": mika_id })).await;
    assert_eq!(st, StatusCode::CONFLICT);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn library_listing_files_and_uploads() {
    let s = server(true).await;
    let owner = s.setup("Bassi").await;
    let (mika, _) = s.friend(&owner, "Mika").await;
    let lib = s.library();
    // as the app saves them
    put(&lib, "Ann - One.flac", &flac(61_000));
    for p in ["drums", "bass", "other", "vocals", "music"] {
        put(&lib, &format!("Ann - One.{p}.flac"), b"part");
    }
    put(&lib, "Ann - One.lyrics.yaml", b"version: '1.0'\nlines:\n  - text: 'hi'\n    start_ms: 0\n    end_ms: 900\n    words:\n      - text: 'hi'\n        start_ms: 0\n        end_ms: 900\n");
    put(&lib, "Ann - One.jpg", b"0123456789abcdef");
    put(&lib, "Ann - One.video.mkv", b"video");
    put(&lib, "Bob - Two.flac", &flac(5_000));
    put(&lib, "Bob - Two.vocals.ogg", b"half a split");
    put(&lib, "notes.txt", b"not a song");

    let (st, v) = s.get("/api/library", None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    let (st, v2) = s.get("/api/library", Some(&mika)).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v2["server"], "Bassi's server");
    let songs = v2["songs"].as_array().unwrap();
    assert_eq!(songs.len(), 2, "{v2}");
    let ann = &songs[0];
    assert_eq!(ann["artist"], "Ann");
    assert_eq!(ann["title"], "One");
    assert_eq!(ann["duration_ms"], 61_000);
    assert_eq!(ann["split"], true);
    assert_eq!(ann["parts"], json!(["drums", "bass", "other", "vocals", "music"]));
    assert_eq!(ann["lyrics"], true);
    assert_eq!(ann["word_times"], true);
    assert_eq!(ann["cover"], "/files/Ann%20-%20One.jpg");
    assert_eq!(ann["files"]["video"]["name"], "Ann - One.video.mkv");
    assert_eq!(ann["files"]["drums"]["size"], 4);
    assert!(ann["added_by"].is_null(), "put there by hand");
    let bob = &songs[1];
    assert_eq!(bob["split"], false);
    assert_eq!(bob["parts"], json!(["vocals"]));
    assert_eq!(bob["lyrics"], false);

    // files: the header or ?t=, nothing outside the folder
    let cover = format!("{}{}", s.base, ann["cover"].as_str().unwrap());
    assert_eq!(s.http.get(&cover).send().await.unwrap().status(), StatusCode::UNAUTHORIZED);
    let res = s.http.get(format!("{cover}?t={mika}")).send().await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()["content-type"], "image/jpeg");
    assert_eq!(res.bytes().await.unwrap().as_ref(), b"0123456789abcdef");
    let res = s.http.get(format!("{}/files/..%2Fserver.db?t={mika}", s.base)).send().await.unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    let res = s.http.get(format!("{}/files/%2E%2E/server.db?t={mika}", s.base)).send().await.unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);

    // a Range request (seeking)
    let res = s.http.get(&cover).bearer_auth(&mika).header("Range", "bytes=2-5").send().await.unwrap();
    assert_eq!(res.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(res.headers()["content-range"], "bytes 2-5/16");
    assert_eq!(res.bytes().await.unwrap().as_ref(), b"2345");
    let song = format!("{}{}", s.base, ann["url"].as_str().unwrap());
    let res = s.http.get(format!("{song}?t={mika}")).header("Range", "bytes=-10").send().await.unwrap();
    assert_eq!(res.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(res.headers()["content-type"], "audio/flac");
    assert_eq!(res.bytes().await.unwrap().len(), 10);

    // an upload, by a friend: their name on it
    let form = reqwest::multipart::Form::new()
        .text("artist", "Cee")
        .text("title", "Three: Live")
        .part("song", reqwest::multipart::Part::bytes(flac(30_000)).file_name("whatever.flac"))
        .part("cover", reqwest::multipart::Part::bytes(b"jpeg".to_vec()).file_name("cover.jpg"));
    let res = s.http.post(format!("{}/api/songs", s.base)).bearer_auth(&mika).multipart(form).send().await.unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let up: Value = res.json().await.unwrap();
    assert_eq!(up["added"], true);
    assert_eq!(up["song"]["file"], "Cee - Three_ Live.flac");
    assert_eq!(up["song"]["title"], "Three: Live");
    assert_eq!(up["song"]["added_by"]["name"], "Mika");
    assert_eq!(up["song"]["duration_ms"], 30_000);
    assert!(lib.join("Cee - Three_ Live.jpg").exists());
    // the same song again: skipped; only the extra it lacks is kept
    let form = reqwest::multipart::Form::new()
        .part("song", reqwest::multipart::Part::bytes(flac(30_000)).file_name("Cee - Three_ Live.opus"))
        .part("lyrics", reqwest::multipart::Part::bytes(b"[00:01.00]la la".to_vec()).file_name("x.lrc"))
        .part("cover", reqwest::multipart::Part::bytes(b"other".to_vec()).file_name("c.jpg"));
    let res = s.http.post(format!("{}/api/songs", s.base)).bearer_auth(&owner).multipart(form).send().await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let up: Value = res.json().await.unwrap();
    assert_eq!(up["skipped"], true);
    assert_eq!(up["extras"], json!(["lyrics"]));
    assert_eq!(std::fs::read(lib.join("Cee - Three_ Live.jpg")).unwrap(), b"jpeg");
    assert!(lib.join("Cee - Three_ Live.lrc").exists());
    assert!(!lib.join("Cee - Three_ Live.opus").exists());
    // only songs as the apps save them
    let form = reqwest::multipart::Form::new().part("song", reqwest::multipart::Part::bytes(b"x".to_vec()).file_name("a.mp3"));
    let res = s.http.post(format!("{}/api/songs", s.base)).bearer_auth(&owner).multipart(form).send().await.unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let (_, v) = s.get("/api/library", Some(&owner)).await;
    assert_eq!(v["count"], 3);

    // a song taken out of the folder leaves the list
    std::fs::remove_file(lib.join("Bob - Two.flac")).unwrap();
    let (_, v) = s.get("/api/library", Some(&owner)).await;
    assert_eq!(v["count"], 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn split_queue_runs_the_splitter() {
    let s = server(true).await;
    let owner = s.setup("Bassi").await;
    let (mika, _) = s.friend(&owner, "Mika").await;
    let lib = s.library();
    put(&lib, "Dee - Four.flac", &flac(10_000));
    put(&lib, "Dee - Four.lyrics.yaml", b"version: '1.0'\nlines:\n  - text: 'hello there'\n    start_ms: 1000\n    end_ms: 2000\n");
    put(&lib, "Eve - Five.flac", &flac(10_000));
    // the models download at the first start (here: the stand-in, at once)
    let v = wait_for(&s, "/api/status", None, |v| v["models"]["state"] == "ready", 20).await;
    assert_eq!(v["splitter"]["ready"], true);
    assert!(s.dir.join("data/models/.ready").exists());

    let (_, lib_now) = s.get("/api/library", Some(&mika)).await;
    let dee = lib_now["songs"].as_array().unwrap().iter().find(|x| x["artist"] == "Dee").unwrap()["id"].clone();
    let (st, v) = s.post("/api/split", Some(&mika), json!({ "song": dee })).await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    assert_eq!(v["queued"], true);
    assert_eq!(v["job"]["asked_by"]["name"], "Mika");
    // asking again doesn't queue it twice
    let (st, v) = s.post("/api/split", Some(&owner), json!({ "song": dee })).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["queued"], false);
    // a song by its file's name
    let (st, v) = s.post("/api/split", Some(&owner), json!({ "song": "Eve - Five.flac" })).await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    let (st, _) = s.post("/api/split", Some(&owner), json!({ "song": 999 })).await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    let q = wait_for(&s, "/api/queue", Some(&mika), |v| v["jobs"].as_array().is_some_and(|j| j.len() == 2 && j.iter().all(|j| j["state"] == "done")), 30).await;
    assert_eq!(q["splitter"]["ready"], true);
    let job = q["jobs"].as_array().unwrap().iter().find(|j| j["song"]["artist"] == "Dee").unwrap().clone();
    assert_eq!(job["progress"], 1.0);
    assert!(job["note"].as_str().unwrap().contains("every word is timed"), "{job}");
    // the parts landed beside the song, with the apps' names
    for p in ["vocals", "music", "drums", "bass", "other"] {
        assert!(lib.join(format!("Dee - Four.{p}.ogg")).exists(), "{p}");
    }
    // the splitter was given the song and a work folder; the aligner the lyrics' lines
    let args = std::fs::read_to_string(s.dir.join("split-args.txt")).unwrap();
    assert!(args.contains("Eve - Five.flac") || args.contains("Dee - Four.flac"), "{args}");
    let given: Value = serde_json::from_str(&std::fs::read_to_string(s.dir.join("given.json")).unwrap()).unwrap();
    assert_eq!(given, json!({ "lines": [{ "start": 1.0, "end": 2.0, "text": "hello there" }] }));
    let lyrics = std::fs::read_to_string(lib.join("Dee - Four.lyrics.yaml")).unwrap();
    assert!(lyrics.contains("MMS forced alignment"));
    let eve = q["jobs"].as_array().unwrap().iter().find(|j| j["song"]["artist"] == "Eve").unwrap().clone();
    assert!(eve["note"].as_str().unwrap().contains("no lyrics"), "{eve}");

    let (_, v) = s.get("/api/library", Some(&mika)).await;
    let dee_now = v["songs"].as_array().unwrap().iter().find(|x| x["artist"] == "Dee").unwrap().clone();
    assert_eq!(dee_now["split"], true);
    assert_eq!(dee_now["word_times"], true);
    // split already
    let (st, v) = s.post("/api/split", Some(&mika), json!({ "song": dee })).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["already_split"], true);
    // finished songs can't be taken out of the queue
    let (st, _) = s.delete(&format!("/api/queue/{}", job["id"]), &owner).await;
    assert_eq!(st, StatusCode::CONFLICT);
    // the queue empty, the engine lets go of what it holds (the graphics card's memory)
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while !s.dir.join("rests.txt").exists() && std::time::Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(s.dir.join("rests.txt").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_engines_models_are_fetched_again() {
    // a server that had the Python splitter's models (its marker says so) gets this engine's own, once
    let dir = test_dir();
    put(&dir.join("data/models"), ".ready", b"htdemucs mms_fa\n");
    let s = server_in(dir, true, Some(TEST_KEY)).await;
    wait_for(&s, "/api/status", None, |v| v["models"]["state"] == "ready", 20).await;
    assert_eq!(std::fs::read_to_string(s.dir.join("data/models/.ready")).unwrap().trim(), "stand-in");
    assert_eq!(std::fs::read_to_string(s.dir.join("fetches.txt")).unwrap().lines().count(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn removing_the_song_being_split_stops_it() {
    let s = server(true).await;
    let owner = s.setup("Bassi").await;
    let lib = s.library();
    // the stand-in takes its time over a "Slow" song (until it's told to stop)
    put(&lib, "Gus - Slow.flac", &flac(5_000));
    put(&lib, "Hal - Quick.flac", &flac(5_000));
    wait_for(&s, "/api/status", None, |v| v["models"]["state"] == "ready", 20).await;
    let (_, v) = s.post("/api/split", Some(&owner), json!({ "song": "Gus - Slow.flac" })).await;
    let slow = v["job"]["id"].clone();
    s.post("/api/split", Some(&owner), json!({ "song": "Hal - Quick.flac" })).await;
    wait_for(&s, "/api/queue", Some(&owner), |q| q["jobs"].as_array().is_some_and(|j| j.iter().any(|j| j["id"] == slow && j["state"] == "splitting")), 10).await;
    let asked = std::time::Instant::now();
    let (st, _) = s.delete(&format!("/api/queue/{slow}"), &owner).await;
    assert_eq!(st, StatusCode::OK);
    // the next song is split soon after: the slow one stopped
    let q = wait_for(&s, "/api/queue", Some(&owner), |q| q["jobs"].as_array().is_some_and(|j| j.iter().any(|j| j["song"]["artist"] == "Hal" && j["state"] == "done")), 10).await;
    assert!(asked.elapsed() < Duration::from_secs(5), "{:?}", asked.elapsed());
    assert!(q["jobs"].as_array().unwrap().iter().all(|j| j["id"] != slow), "{q}");
    assert!(!lib.join("Gus - Slow.vocals.ogg").exists());
    assert!(std::fs::read_to_string(s.dir.join("stopped.txt")).unwrap().contains("Gus - Slow.flac"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn removing_a_song_while_its_parts_are_written_keeps_them_out() {
    let s = server(true).await;
    let owner = s.setup("Bassi").await;
    let lib = s.library();
    put(&lib, "Ivy - Late.flac", &flac(5_000));
    wait_for(&s, "/api/status", None, |v| v["models"]["state"] == "ready", 20).await;
    let (_, v) = s.post("/api/split", Some(&owner), json!({ "song": "Ivy - Late.flac" })).await;
    let id = v["job"]["id"].clone();
    wait_for(&s, "/api/queue", Some(&owner), |q| q["jobs"].as_array().is_some_and(|j| j.iter().any(|j| j["id"] == id && j["state"] == "splitting")), 10).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    let (st, _) = s.delete(&format!("/api/queue/{id}"), &owner).await;
    assert_eq!(st, StatusCode::OK);
    // the engine finishes its writing; the parts never reach the library
    tokio::time::sleep(Duration::from_millis(2500)).await;
    assert!(!lib.join("Ivy - Late.vocals.ogg").exists());
    let (_, v) = s.get("/api/library", Some(&owner)).await;
    assert_eq!(v["songs"][0]["split"], false, "{v}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_song_that_stopped_the_server_twice_is_taken_out() {
    let s = server(true).await;
    let owner = s.setup("Bassi").await;
    put(&s.library(), "Jo - Huge.flac", &flac(5_000));
    wait_for(&s, "/api/status", None, |v| v["models"]["state"] == "ready", 20).await;
    // its first job was started twice and never finished (the server stopped during it: memory)
    put(&s.dir.join("data/work"), "job-1.tries", b"2");
    let (_, v) = s.post("/api/split", Some(&owner), json!({ "song": "Jo - Huge.flac" })).await;
    assert_eq!(v["job"]["id"], 1);
    let q = wait_for(&s, "/api/queue", Some(&owner), |q| q["jobs"][0]["state"] == "failed", 10).await;
    let note = q["jobs"][0]["note"].as_str().unwrap();
    assert!(note.contains("stopped the server"), "{note}");
    assert!(!s.dir.join("split-args.txt").exists(), "it wasn't split again");
    assert!(!s.dir.join("data/work/job-1.tries").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_splitter_that_wont_load_keeps_songs_waiting() {
    let dir = test_dir();
    let cfg = config(&dir, Some(TEST_KEY), 2);
    let app = rms::open_with(cfg, std::sync::Arc::new(rms::engine::StandIn::not_loading(dir.clone()))).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, rms::router(app)).await.unwrap() });
    let s = Server { base, dir, http: Client::new() };
    let owner = s.setup("Bassi").await;
    put(&s.library(), "Kit - Wait.flac", &flac(5_000));
    // fetched, then it can't load: the page says why, and songs wait (not one failure after another)
    let v = wait_for(&s, "/api/status", None, |v| v["models"]["state"] == "ready" && v["splitter"]["ready"] == false, 20).await;
    assert!(v["splitter"]["message"].as_str().unwrap().contains("didn't load"), "{v}");
    s.post("/api/split", Some(&owner), json!({ "song": "Kit - Wait.flac" })).await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let (_, q) = s.get("/api/queue", Some(&owner)).await;
    assert_eq!(q["jobs"][0]["state"], "waiting", "{q}");
}

/// A song sent as the apps send it (POST /api/songs, `query`: e.g. "?parts=coming").
async fn upload_song(s: &Server, token: &str, name: &str, query: &str) -> Value {
    let form = reqwest::multipart::Form::new().part("song", reqwest::multipart::Part::bytes(flac(4_000)).file_name(name.to_string()));
    let res = s.http.post(format!("{}/api/songs{query}", s.base)).bearer_auth(token).multipart(form).send().await.unwrap();
    assert!(res.status().is_success(), "{}", res.status());
    res.json().await.unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_uploaded_song_is_split() {
    // owner 2026-11-09: "never mag kakaroon ng kanta sa server na hindi na iisplit"
    let s = server(true).await;
    let owner = s.setup("Bassi").await;
    let (mika, _) = s.friend(&owner, "Mika").await;
    wait_for(&s, "/api/status", None, |v| v["models"]["state"] == "ready", 20).await;
    let v = upload_song(&s, &mika, "Lia - Twelve.flac", "").await;
    assert_eq!(v["split_job"]["asked_by"]["name"], "Mika", "{v}");
    wait_for(&s, "/api/queue", Some(&owner), |q| q["jobs"].as_array().is_some_and(|j| j.iter().any(|j| j["song"]["title"] == "Twelve" && j["state"] == "done")), 20).await;
    assert!(s.library().join("Lia - Twelve.vocals.ogg").exists());
    // the same song again: split already, nothing queued
    let v = upload_song(&s, &mika, "Lia - Twelve.flac", "").await;
    assert_eq!(v["split_job"], Value::Null, "{v}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_song_whose_parts_follow_isnt_split_by_the_server() {
    let s = server(true).await;
    let owner = s.setup("Bassi").await;
    wait_for(&s, "/api/status", None, |v| v["models"]["state"] == "ready", 20).await;
    // its parts follow (a computer split it): nothing queued
    let v = upload_song(&s, &owner, "Max - Thirteen.flac", "?parts=coming").await;
    assert_eq!(v["split_job"], Value::Null, "{v}");
    let (_, q) = s.get("/api/queue", Some(&owner)).await;
    assert!(q["jobs"].as_array().unwrap().is_empty(), "{q}");
    // a plain upload whose parts arrive before its turn: done, not split again
    put(&s.library(), "Gus - Slow.flac", &flac(5_000));
    let (_, v) = s.post("/api/split", Some(&owner), json!({ "song": "Gus - Slow.flac" })).await;
    let slow = v["job"]["id"].clone();
    wait_for(&s, "/api/queue", Some(&owner), |q| q["jobs"].as_array().is_some_and(|j| j.iter().any(|j| j["id"] == slow && j["state"] == "splitting")), 10).await;
    let v = upload_song(&s, &owner, "Ned - Fourteen.flac", "").await;
    assert_eq!(v["split_job"]["state"], "waiting", "{v}");
    let id = v["song"]["id"].as_i64().unwrap();
    let parts: Vec<(&str, String, Vec<u8>)> = FOUR_AND_MUSIC.iter().map(|p| (*p, format!("{p}.ogg"), format!("{p} from a computer").into_bytes())).collect();
    let form = parts_form(&parts.iter().map(|(n, f, b)| (*n, f.as_str(), b.as_slice())).collect::<Vec<_>>());
    let res = s.http.post(format!("{}/api/songs/{id}/parts", s.base)).bearer_auth(&owner).multipart(form).send().await.unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    s.delete(&format!("/api/queue/{slow}"), &owner).await;
    let q = wait_for(&s, "/api/queue", Some(&owner), |q| q["jobs"].as_array().is_some_and(|j| j.iter().any(|j| j["song"]["title"] == "Fourteen" && j["state"] == "done")), 20).await;
    let job = q["jobs"].as_array().unwrap().iter().find(|j| j["song"]["title"] == "Fourteen").unwrap().clone();
    assert!(job["note"].as_str().unwrap().contains("parts came"), "{job}");
    let splits = std::fs::read_to_string(s.dir.join("split-args.txt")).unwrap_or_default();
    assert!(!splits.contains("Fourteen"), "{splits}");
    assert_eq!(std::fs::read(s.library().join("Ned - Fourteen.vocals.ogg")).unwrap(), b"vocals from a computer");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn songs_put_in_the_library_folder_are_split_when_the_server_starts() {
    let dir = test_dir();
    let lib = dir.join("data/library");
    put(&lib, "Ola - Fifteen.flac", &flac(4_000));
    // one split already: left alone
    put(&lib, "Pia - Sixteen.flac", &flac(4_000));
    for p in FOUR_AND_MUSIC {
        put(&lib, &format!("Pia - Sixteen.{p}.ogg"), b"part");
    }
    let s = server_in(dir, true, Some(TEST_KEY)).await;
    let owner = s.setup("Bassi").await;
    let q = wait_for(&s, "/api/queue", Some(&owner), |q| q["jobs"].as_array().is_some_and(|j| j.iter().any(|j| j["song"]["title"] == "Fifteen" && j["state"] == "done")), 20).await;
    let jobs = q["jobs"].as_array().unwrap();
    assert!(jobs.iter().all(|j| j["song"]["title"] != "Sixteen"), "{q}");
    let fifteen = jobs.iter().find(|j| j["song"]["title"] == "Fifteen").unwrap();
    assert_eq!(fifteen["asked_by"], Value::Null, "asked by the server itself");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn queue_says_when_the_splitter_is_missing() {
    let s = server(false).await;
    let owner = s.setup("Bassi").await;
    let (mika, _) = s.friend(&owner, "Mika").await;
    put(&s.library(), "Fay - Six.flac", &flac(3_000));
    let v = wait_for(&s, "/api/status", None, |v| v["splitter"]["checked"] == true, 20).await;
    assert_eq!(v["splitter"]["ready"], false);
    assert!(v["splitter"]["message"].as_str().unwrap().contains("isn't installed"), "{v}");
    assert_eq!(v["models"]["state"], "waiting");
    let (_, lib) = s.get("/api/library", Some(&owner)).await;
    let (st, v) = s.post("/api/split", Some(&mika), json!({ "song": lib["songs"][0]["id"] })).await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    let (_, q) = s.get("/api/queue", Some(&mika)).await;
    assert_eq!(q["jobs"][0]["state"], "waiting");
    assert_eq!(q["jobs"][0]["note"], "Waiting: the splitter isn't installed on this server yet.");
    // the one who asked (or the owner) takes it out
    let (st, _) = s.delete(&format!("/api/queue/{}", q["jobs"][0]["id"]), &owner).await;
    assert_eq!(st, StatusCode::OK);
    let (_, q) = s.get("/api/queue", Some(&mika)).await;
    assert_eq!(q["jobs"].as_array().unwrap().len(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn time_is_the_servers_clock() {
    let s = server(true).await;
    let before = now_ms();
    let (st, v) = s.get("/api/time", None).await;
    let after = now_ms();
    assert_eq!(st, StatusCode::OK);
    let t = v["now_ms"].as_i64().unwrap();
    assert!(t >= before - 5 && t <= after + 5, "{before} {t} {after}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_player_files_are_served() {
    let s = server(true).await;
    for (path, kind) in [
        ("/assets/player/radiance_web.js", "text/javascript; charset=utf-8"),
        ("/assets/player/worker.js", "text/javascript; charset=utf-8"),
        ("/assets/player/worklet.js", "text/javascript; charset=utf-8"),
        ("/assets/player/player.js", "text/javascript; charset=utf-8"),
        ("/assets/player/radiance_web_bg.wasm", "application/wasm"),
        ("/sw.js", "text/javascript; charset=utf-8"),
        ("/manifest.webmanifest", "application/manifest+json"),
    ] {
        let res = s.http.get(format!("{}{path}", s.base)).send().await.unwrap();
        assert_eq!(res.status(), StatusCode::OK, "{path}");
        assert_eq!(res.headers()["content-type"], kind, "{path}");
        assert_eq!(res.headers()["cache-control"], "no-cache", "{path}");
        if path.ends_with(".wasm") {
            assert_eq!(&res.bytes().await.unwrap()[..4], b"\0asm", "{path}");
        }
    }
    let res = s.http.get(format!("{}/manifest.webmanifest", s.base)).send().await.unwrap();
    let m: Value = res.json().await.unwrap();
    assert_eq!(m["name"], "Radiance Music");
    assert_eq!(m["start_url"], "/");
    assert_eq!(m["display"], "standalone");
    assert_eq!(m["icons"][0]["src"], "/assets/logo.svg");
    let res = s.http.get(format!("{}/assets/player/nope.js", s.base)).send().await.unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn listening_party() {
    let s = server(true).await;
    let owner = s.setup("Bassi").await;
    let (mika, mika_id) = s.friend(&owner, "Mika").await;
    let lib = s.library();
    put(&lib, "A - Long.flac", &flac(120_000));
    put(&lib, "A - Long.jpg", b"cover");
    put(&lib, "B - Short.flac", &flac(1_000));
    put(&lib, "C - Mid.flac", &flac(60_000));
    let (_, v) = s.get("/api/library", Some(&owner)).await;
    let id = |artist: &str| v["songs"].as_array().unwrap().iter().find(|x| x["artist"] == artist).unwrap()["id"].clone();
    let (a, b, c) = (id("A"), id("B"), id("C"));

    let (st, p) = s.get("/api/party", Some(&mika)).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(p["on"], false);
    let (st, _) = s.post("/api/party/add", Some(&mika), json!({ "song": a })).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "no party yet");

    // Mika starts it (anyone can); one at a time
    let (st, p) = s.post("/api/party/start", Some(&mika), json!({})).await;
    assert_eq!(st, StatusCode::CREATED);
    assert_eq!(p["host"]["name"], "Mika");
    assert_eq!(p["everyone_controls"], false);
    assert!(p["song"].is_null());
    let (st, v) = s.post("/api/party/start", Some(&owner), json!({})).await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert!(v["error"].as_str().unwrap().contains("Mika"));

    // a listener on the WebSocket (as a browser: ?t=)
    let ws_url = format!("{}/api/party/ws?t={mika}", s.base.replace("http://", "ws://"));
    let (mut ws, _) = tokio_tungstenite::connect_async(ws_url).await.unwrap();
    let first: Value = serde_json::from_str(ws.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
    assert_eq!(first["type"], "state");
    assert_eq!(first["on"], true);
    // no key, no listening
    assert!(tokio_tungstenite::connect_async(format!("{}/api/party/ws", s.base.replace("http://", "ws://"))).await.is_err());

    // anyone adds; nothing playing: it starts LEAD_MS from now
    let t0 = now_ms();
    let (st, p) = s.post("/api/party/add", Some(&owner), json!({ "song": a })).await;
    assert_eq!(st, StatusCode::OK, "{p}");
    assert_eq!(p["song"]["title"], "Long");
    assert_eq!(p["song"]["added_by"]["name"], "Bassi");
    assert_eq!(p["song"]["duration_ms"], 120_000);
    assert_eq!(p["song"]["cover"], "/files/A%20-%20Long.jpg");
    assert_eq!(p["playing"], true);
    let started = p["started_at_server_ms"].as_i64().unwrap();
    assert!(started >= t0 + rms::party::LEAD_MS - 50 && started <= now_ms() + rms::party::LEAD_MS + 50, "{started} {t0}");
    assert!(p["paused_at_ms"].is_null());
    // the WebSocket pushes every change (members joining, the song)
    let mut pushed = Value::Null;
    for _ in 0..10 {
        let m: Value = serde_json::from_str(tokio::time::timeout(Duration::from_secs(5), ws.next()).await.unwrap().unwrap().unwrap().to_text().unwrap()).unwrap();
        if m["song"]["title"] == "Long" {
            pushed = m;
            break;
        }
    }
    assert_eq!(pushed["members"][0]["name"], "Mika");
    assert_eq!(pushed["members"][0]["host"], true);
    // clock pings on the same line
    ws.send(tokio_tungstenite::tungstenite::Message::Text(json!({ "type": "time", "client_ms": 42 }).to_string().into())).await.unwrap();
    let mut pong = Value::Null;
    for _ in 0..10 {
        let m: Value = serde_json::from_str(tokio::time::timeout(Duration::from_secs(5), ws.next()).await.unwrap().unwrap().unwrap().to_text().unwrap()).unwrap();
        if m["type"] == "time" {
            pong = m;
            break;
        }
    }
    assert_eq!(pong["client_ms"], 42);
    assert!((pong["server_ms"].as_i64().unwrap() - now_ms()).abs() < 2000);

    // only the host controls (until they allow everyone)
    let (st, v) = s.post("/api/party/control", Some(&owner), json!({ "action": "pause" })).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "{v}");
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let (st, p) = s.post("/api/party/control", Some(&mika), json!({ "action": "pause" })).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(p["playing"], false);
    assert!(p["started_at_server_ms"].is_null());
    let paused = p["paused_at_ms"].as_i64().unwrap();
    assert!((300..=1500).contains(&paused), "{paused}");
    // paused, the position holds
    tokio::time::sleep(Duration::from_millis(300)).await;
    let (_, p) = s.get("/api/party", Some(&owner)).await;
    assert_eq!(p["position_ms"], paused);

    // seek while paused, then play: a late joiner computes where everyone is
    let (_, p) = s.post("/api/party/control", Some(&mika), json!({ "action": "seek", "position_ms": 30_000 })).await;
    assert_eq!(p["paused_at_ms"], 30_000);
    let (_, p) = s.post("/api/party/control", Some(&mika), json!({ "action": "play" })).await;
    assert_eq!(p["playing"], true);
    let started = p["started_at_server_ms"].as_i64().unwrap();
    assert!(((now_ms() - started) - (30_000 - rms::party::LEAD_MS)).abs() < 300);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let (_, late) = s.get("/api/party", Some(&owner)).await;
    let server_now = late["server_ms"].as_i64().unwrap();
    let where_to_be = server_now - late["started_at_server_ms"].as_i64().unwrap();
    assert!((where_to_be - (30_000 - rms::party::LEAD_MS + 1500)).abs() < 400, "{where_to_be}");
    assert_eq!(late["position_ms"], where_to_be);
    // seeking while playing starts there after the lead
    let (_, p) = s.post("/api/party/control", Some(&mika), json!({ "action": "seek", "position_ms": 60_000 })).await;
    assert!((p["position_ms"].as_i64().unwrap() - (60_000 - rms::party::LEAD_MS)).abs() < 300);

    // the queue: add two, reorder, allow everyone, react
    s.post("/api/party/add", Some(&mika), json!({ "song": c })).await;
    let (_, p) = s.post("/api/party/add", Some(&owner), json!({ "song": b })).await;
    let queue: Vec<String> = p["queue"].as_array().unwrap().iter().map(|e| e["title"].as_str().unwrap().to_string()).collect();
    assert_eq!(queue, ["Mid", "Short"]);
    let b_entry = p["queue"][1]["entry"].clone();
    let (st, _) = s.post("/api/party/control", Some(&owner), json!({ "action": "reorder", "entry": b_entry, "to": 0 })).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    let (st, _) = s.post("/api/party/control", Some(&owner), json!({ "action": "allow", "everyone": true })).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "only the host allows");
    let (_, p) = s.post("/api/party/control", Some(&mika), json!({ "action": "allow", "everyone": true })).await;
    assert_eq!(p["everyone_controls"], true);
    let (st, p) = s.post("/api/party/control", Some(&owner), json!({ "action": "reorder", "entry": b_entry, "to": 0 })).await;
    assert_eq!(st, StatusCode::OK);
    let queue: Vec<String> = p["queue"].as_array().unwrap().iter().map(|e| e["title"].as_str().unwrap().to_string()).collect();
    assert_eq!(queue, ["Short", "Mid"]);
    let (st, p) = s.post("/api/party/react", Some(&owner), json!({ "emoji": "🔥" })).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(p["reactions"][0]["emoji"], "🔥");
    assert_eq!(p["reactions"][0]["by"]["name"], "Bassi");
    let (st, _) = s.post("/api/party/react", Some(&owner), json!({ "emoji": "hello" })).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (st, _) = s.post("/api/party/control", Some(&owner), json!({ "action": "dance" })).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    // skip to the short song; when it ends, the next starts by itself
    let (_, p) = s.post("/api/party/control", Some(&owner), json!({ "action": "skip" })).await;
    assert_eq!(p["song"]["title"], "Short");
    let p = wait_for(&s, "/api/party", Some(&mika), |p| p["song"]["title"] == "Mid", 5).await;
    assert_eq!(p["playing"], true);
    assert_eq!(p["queue"].as_array().unwrap().len(), 0);
    let late = p["server_ms"].as_i64().unwrap() - p["started_at_server_ms"].as_i64().unwrap();
    assert!(late < 1000, "the next song starts from its beginning: {late}");
    // the last one skipped: quiet, the party stays on
    let (_, p) = s.post("/api/party/control", Some(&mika), json!({ "action": "skip" })).await;
    assert!(p["song"].is_null());
    assert_eq!(p["playing"], false);
    assert_eq!(p["on"], true);
    let (st, _) = s.post("/api/party/control", Some(&mika), json!({ "action": "play" })).await;
    assert_eq!(st, StatusCode::CONFLICT, "nothing to play");

    // a removed friend leaves at once (their WebSocket is closed)
    let (_, me) = s.get("/api/me", Some(&owner)).await;
    assert_ne!(me["person"]["id"], mika_id);
    s.post(&format!("/api/people/{mika_id}/revoke"), Some(&owner), json!({})).await;
    let mut closed = false;
    for _ in 0..20 {
        match tokio::time::timeout(Duration::from_secs(5), ws.next()).await.unwrap() {
            Some(Ok(m)) if m.is_close() => {
                closed = true;
                break;
            }
            Some(Ok(m)) if m.to_text().unwrap_or("").contains("\"removed\"") => continue,
            Some(Ok(_)) => continue,
            _ => {
                closed = true;
                break;
            }
        }
    }
    assert!(closed);
    let p = wait_for(&s, "/api/party", Some(&owner), |p| p["members"].as_array().is_some_and(|m| m.is_empty()), 5).await;
    assert_eq!(p["host"]["name"], "Mika", "the party goes on");
    // the server's owner can end it
    let (st, p) = s.post("/api/party/end", Some(&owner), json!({})).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(p["on"], false);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_setup_key_is_made_when_none_was_given() {
    let s = server_with(true, None).await;
    // made at the first start: readable like an invite code, on file
    let file = s.dir.join("data/setup-key.txt");
    let key = std::fs::read_to_string(&file).unwrap().trim().to_string();
    assert_eq!(key.len(), 14, "{key}");
    assert!(key.chars().all(|c| c == '-' || c.is_ascii_uppercase() || c.is_ascii_digit()), "{key}");
    assert_eq!(&key[4..5], "-");
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    }
    let (_, v) = s.get("/api/status", None).await;
    assert_eq!(v["setup_key_needed"], true);
    let (st, _) = s.post("/api/setup", None, json!({ "name": "Bassi", "key": "WRONG-WRONG-WRON" })).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    let (st, v) = s.post("/api/setup", None, json!({ "name": "Bassi", "key": key.to_lowercase() })).await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    // set up: no key any more (a restart makes none)
    std::fs::remove_file(&file).unwrap();
    let cfg = rms::Config { domain: None, ..config(&s.dir, None, 1) };
    let again = rms::open(cfg).unwrap();
    assert!(again.cfg.setup_key.is_none());
    assert!(!file.exists());
    let (_, v) = s.get("/api/status", None).await;
    assert_eq!(v["setup_key_needed"], false);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_owners_switches_for_a_friend() {
    let s = server(true).await;
    let owner = s.setup("Bassi").await;
    let (mika, mika_id) = s.friend(&owner, "Mika").await;
    put(&s.library(), "Gio - Seven.flac", &flac(4_000));
    let (_, lib) = s.get("/api/library", Some(&mika)).await;
    let song = lib["songs"][0]["id"].clone();
    // all on at first
    let (_, me) = s.get("/api/me", Some(&mika)).await;
    assert_eq!(me["can"], json!({ "add": true, "split": true, "host": true }));
    let patch = |token: String, body: Value| {
        let http = s.http.clone();
        let url = format!("{}/api/people/{mika_id}", s.base);
        async move {
            let res = http.patch(url).bearer_auth(token).json(&body).send().await.unwrap();
            let st = res.status();
            (st, res.json::<Value>().await.unwrap_or(Value::Null))
        }
    };
    // only the owner flips them, and not their own
    let (st, _) = patch(mika.clone(), json!({ "can_add": false })).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    let (_, me_owner) = s.get("/api/me", Some(&owner)).await;
    let res = s.http.patch(format!("{}/api/people/{}", s.base, me_owner["person"]["id"])).bearer_auth(&owner).json(&json!({ "can_add": false })).send().await.unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    let (st, v) = patch(owner.clone(), json!({ "can_add": false, "can_split": false, "can_host": false })).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["can"], json!({ "add": false, "split": false, "host": false }));
    let (_, people) = s.get("/api/people", Some(&owner)).await;
    assert_eq!(people["people"][1]["can"]["add"], false);
    let (_, me) = s.get("/api/me", Some(&mika)).await;
    assert_eq!(me["can"], json!({ "add": false, "split": false, "host": false }));
    // each one off: a plain 403
    let form = reqwest::multipart::Form::new().part("song", reqwest::multipart::Part::bytes(flac(3_000)).file_name("Hal - Eight.flac"));
    let res = s.http.post(format!("{}/api/songs", s.base)).bearer_auth(&mika).multipart(form).send().await.unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    let v: Value = res.json().await.unwrap();
    assert_eq!(v["error"], "The server's owner (Bassi) turned off adding songs for you. Ask them if you'd like it back on.");
    let (st, v) = s.post("/api/split", Some(&mika), json!({ "song": song })).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    assert!(v["error"].as_str().unwrap().contains("turned off splitting songs"), "{v}");
    let (st, v) = s.post("/api/party/start", Some(&mika), json!({})).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    assert!(v["error"].as_str().unwrap().contains("turned off hosting parties"), "{v}");
    // still: playing, and joining someone else's party
    let (st, _) = s.get("/api/library", Some(&mika)).await;
    assert_eq!(st, StatusCode::OK);
    s.post("/api/party/start", Some(&owner), json!({})).await;
    let (st, _) = s.post("/api/party/add", Some(&mika), json!({ "song": song })).await;
    assert_eq!(st, StatusCode::OK);
    // the owner is never switched off
    let (st, _) = s.post("/api/split", Some(&owner), json!({ "song": song })).await;
    assert!(st.is_success());
    // back on
    let (_, v) = patch(owner.clone(), json!({ "can_add": true })).await;
    assert_eq!(v["can"], json!({ "add": true, "split": false, "host": false }));
    let form = reqwest::multipart::Form::new().part("song", reqwest::multipart::Part::bytes(flac(3_000)).file_name("Hal - Eight.flac"));
    let res = s.http.post(format!("{}/api/songs", s.base)).bearer_auth(&mika).multipart(form).send().await.unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_split_queue_takes_turns() {
    let s = server(true).await;
    let owner = s.setup("Bassi").await;
    let (mika, _) = s.friend(&owner, "Mika").await;
    for n in 1..=3 {
        put(&s.library(), &format!("Owner - Song {n}.flac"), &flac(5_000));
        put(&s.library(), &format!("Mika - Song {n}.flac"), &flac(5_000));
    }
    wait_for(&s, "/api/status", None, |v| v["models"]["state"] == "ready", 20).await;
    // three each: Bassi asks first, then Mika
    for (token, who) in [(&owner, "Owner"), (&mika, "Mika")] {
        for n in 1..=3 {
            let (st, v) = s.post("/api/split", Some(token), json!({ "song": format!("{who} - Song {n}.flac") })).await;
            assert_eq!(st, StatusCode::CREATED, "{v}");
        }
    }
    // Bassi's first is being split: the next turn is Mika's, then they take turns
    let q = wait_for(&s, "/api/queue", Some(&mika), |q| q["jobs"].as_array().is_some_and(|j| j.iter().any(|j| j["state"] == "splitting")), 10).await;
    let titles: Vec<String> = q["jobs"].as_array().unwrap().iter().filter(|j| j["state"] == "waiting").map(|j| format!("{} {}", j["song"]["artist"].as_str().unwrap(), j["song"]["title"].as_str().unwrap())).collect();
    assert_eq!((q["jobs"][0]["song"]["artist"].as_str(), q["jobs"][0]["song"]["title"].as_str()), (Some("Owner"), Some("Song 1")), "{q}");
    assert_eq!(q["next_turn"]["name"], "Mika", "{q}");
    assert_eq!(titles, ["Mika Song 1", "Owner Song 2", "Mika Song 2", "Owner Song 3", "Mika Song 3"]);
    assert_eq!(q["jobs"][1]["note"], "Next up.");
    assert_eq!(q["jobs"][2]["note"], "Waiting: 1 song before it.");
    wait_for(&s, "/api/queue", Some(&mika), |q| q["jobs"].as_array().is_some_and(|j| j.len() == 6 && j.iter().all(|j| j["state"] == "done")), 30).await;
    // the order they were split in
    let order: Vec<String> = std::fs::read_to_string(s.dir.join("split-args.txt"))
        .unwrap()
        .lines()
        .map(|l| l.split("/library/").nth(1).unwrap().split(".flac").next().unwrap().to_string())
        .collect();
    assert_eq!(order, ["Owner - Song 1", "Mika - Song 1", "Owner - Song 2", "Mika - Song 2", "Owner - Song 3", "Mika - Song 3"]);
    let (_, q) = s.get("/api/queue", Some(&mika)).await;
    assert!(q["next_turn"].is_null());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn invites_expire_after_seven_days() {
    let s = server(true).await;
    let owner = s.setup("Bassi").await;
    let (_, inv) = s.post("/api/invites", Some(&owner), json!({ "name": "Mika" })).await;
    assert_eq!(inv["expires_in_days"], 7);
    assert_eq!(inv["expires_ms"].as_i64().unwrap() - inv["created_ms"].as_i64().unwrap(), 7 * 24 * 3600 * 1000);
    let mika_id = inv["person"]["id"].as_i64().unwrap();
    // eight days later
    let db = rusqlite::Connection::open(s.dir.join("data/server.db")).unwrap();
    db.busy_timeout(Duration::from_secs(5)).unwrap();
    db.execute("UPDATE invites SET created_ms = created_ms - 8 * 24 * 3600 * 1000 WHERE code = ?1", [inv["code"].as_str().unwrap().replace('-', "")]).unwrap();
    let (st, v) = s.post("/api/join", None, json!({ "code": inv["code"] })).await;
    assert_eq!(st, StatusCode::GONE);
    assert!(v["error"].as_str().unwrap().contains("expired"), "{v}");
    let page = s.http.get(format!("{}/join/{}", s.base, inv["code"].as_str().unwrap())).send().await.unwrap();
    assert_eq!(page.status(), StatusCode::NOT_FOUND);
    assert!(page.text().await.unwrap().contains("invites last 7 days"));
    let (_, open) = s.get("/api/invites", Some(&owner)).await;
    assert!(open["invites"].as_array().unwrap().iter().all(|i| i["person"]["id"] != mika_id));
    let (_, people) = s.get("/api/people", Some(&owner)).await;
    let mika = people["people"].as_array().unwrap().iter().find(|p| p["id"] == mika_id).unwrap().clone();
    assert_eq!(mika["expired_invites"], 1);
    assert_eq!(mika["open_invites"], 0);
    // a new link for them works
    let (_, again) = s.post("/api/invites", Some(&owner), json!({ "person": mika_id })).await;
    let (st, _) = s.post("/api/join", None, json!({ "code": again["code"] })).await;
    assert_eq!(st, StatusCode::CREATED);
}

/// A multipart form with these parts (name, file name, bytes).
fn parts_form(parts: &[(&str, &str, &[u8])]) -> reqwest::multipart::Form {
    parts.iter().fold(reqwest::multipart::Form::new(), |f, (name, file, bytes)| f.part(name.to_string(), reqwest::multipart::Part::bytes(bytes.to_vec()).file_name(file.to_string())))
}

const FOUR_AND_MUSIC: [&str; 5] = ["drums", "bass", "other", "vocals", "music"];

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn parts_split_on_a_device_come_to_the_server() {
    // no splitter here: a song asked for waits in the queue
    let s = server(false).await;
    let owner = s.setup("Bassi").await;
    let (mika, mika_id) = s.friend(&owner, "Mika").await;
    let lib = s.library();
    put(&lib, "Ivy - Nine.flac", &flac(9_000));
    put(&lib, "Jay - Ten.flac", &flac(9_000));
    let (_, v) = s.get("/api/library", Some(&mika)).await;
    let id = |artist: &str| v["songs"].as_array().unwrap().iter().find(|x| x["artist"] == artist).unwrap()["id"].as_i64().unwrap();
    let (ivy, jay) = (id("Ivy"), id("Jay"));
    let (st, _) = s.post("/api/split", Some(&mika), json!({ "song": ivy })).await;
    assert_eq!(st, StatusCode::CREATED);
    let send = |token: &str, song: i64, query: &str, form: reqwest::multipart::Form| {
        s.http.post(format!("{}/api/songs/{song}/parts{query}", s.base)).bearer_auth(token.to_string()).multipart(form).send()
    };
    let timed = b"version: \"1.0\"\n# word times: MMS forced alignment (Meta, torchaudio MMS_FA) on the song's Vocals part\nlines:\n  - text: \"hi\"\n    start_ms: 0\n    end_ms: 900\n    words:\n      - text: \"hi\"\n        start_ms: 0\n        end_ms: 900\n";

    // the four and music, and its timed lyrics, from Mika's phone
    let mut all: Vec<(&str, String, Vec<u8>)> = FOUR_AND_MUSIC.iter().map(|p| (*p, format!("{p}.ogg"), format!("{p} from the phone").into_bytes())).collect();
    all.push(("lyrics", "Ivy - Nine.lyrics.yaml".into(), timed.to_vec()));
    let form = parts_form(&all.iter().map(|(n, f, b)| (*n, f.as_str(), b.as_slice())).collect::<Vec<_>>());
    let res = send(&mika, ivy, "", form).await.unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let v: Value = res.json().await.unwrap();
    assert_eq!(v["added"], json!(["drums", "bass", "other", "vocals", "music"]));
    assert_eq!(v["lyrics"], true);
    assert_eq!(v["song"]["split"], true);
    assert_eq!(v["song"]["word_times"], true);
    assert_eq!(std::fs::read(lib.join("Ivy - Nine.vocals.ogg")).unwrap(), b"vocals from the phone");
    // the song waiting in the queue for it is done
    let (_, q) = s.get("/api/queue", Some(&mika)).await;
    assert_eq!(q["jobs"][0]["state"], "done", "{q}");
    assert_eq!(q["jobs"][0]["note"], "Its parts came from Mika's device.");

    // again: the server has them, so they're skipped
    let form = parts_form(&[("drums", "drums.ogg", "other drums".as_bytes()), ("vocals", "vocals.ogg", "other vocals".as_bytes())]);
    let res = send(&mika, ivy, "", form).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let v: Value = res.json().await.unwrap();
    assert_eq!(v["skipped"], json!(["drums", "vocals"]));
    assert_eq!(v["added"], json!([]));
    assert_eq!(std::fs::read(lib.join("Ivy - Nine.drums.ogg")).unwrap(), b"drums from the phone");
    // replacing: the owner only
    let form = parts_form(&[("drums", "drums.flac", "lossless drums".as_bytes())]);
    let res = send(&mika, ivy, "?replace=1", form).await.unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    let form = parts_form(&[("drums", "drums.flac", "lossless drums".as_bytes())]);
    let res = send(&owner, ivy, "?replace=1", form).await.unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    assert_eq!(std::fs::read(lib.join("Ivy - Nine.drums.flac")).unwrap(), b"lossless drums");
    assert!(!lib.join("Ivy - Nine.drums.ogg").exists(), "the old drums made way");
    // as a form field too
    let form = parts_form(&[("bass", "bass.ogg", "new bass".as_bytes())]).text("replace", "1");
    let res = send(&owner, ivy, "", form).await.unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    assert_eq!(std::fs::read(lib.join("Ivy - Nine.bass.ogg")).unwrap(), b"new bass");

    // a split is whole: a song without parts needs all four
    let form = parts_form(&[("vocals", "vocals.ogg", "just the voice".as_bytes())]);
    let res = send(&mika, jay, "", form).await.unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let v: Value = res.json().await.unwrap();
    assert!(v["error"].as_str().unwrap().contains("drums, bass, other"), "{v}");
    assert!(!lib.join("Jay - Ten.vocals.ogg").exists());
    let form = parts_form(&[("drums", "drums.mp3", "x".as_bytes())]);
    assert_eq!(send(&mika, jay, "", form).await.unwrap().status(), StatusCode::BAD_REQUEST);
    let form = parts_form(&[("drums", "drums.ogg", "x".as_bytes())]);
    assert_eq!(send(&mika, 9999, "", form).await.unwrap().status(), StatusCode::NOT_FOUND);
    // the same switch as adding songs
    let res = s.http.patch(format!("{}/api/people/{mika_id}", s.base)).bearer_auth(&owner).json(&json!({ "can_add": false })).send().await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let form = parts_form(&FOUR_AND_MUSIC.iter().map(|p| (*p, "x.ogg", b"x".as_slice())).collect::<Vec<_>>());
    let res = send(&mika, jay, "", form).await.unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    let v: Value = res.json().await.unwrap();
    assert!(v["error"].as_str().unwrap().contains("turned off adding songs"), "{v}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_song_and_searching_the_library() {
    let s = server(true).await;
    let owner = s.setup("Bassi").await;
    for (name, ms) in [("Ben&Ben - Leaves", 271_000), ("Ben&Ben - Maybe the Night", 250_000), ("NIKI - Every Summertime", 198_000), ("Zack Tabudlo - Binibini", 233_000), ("Moira - Paubaya", 284_000)] {
        put(&s.library(), &format!("{name}.flac"), &flac(ms));
    }
    let (st, all) = s.get("/api/library", Some(&owner)).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(all["total"], 5);
    assert_eq!(all["count"], 5);
    // one song: the same as its entry in the library
    let entry = all["songs"][2].clone();
    let (st, one) = s.get(&format!("/api/songs/{}", entry["id"]), Some(&owner)).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(one, entry);
    let (st, _) = s.get("/api/songs/9999", Some(&owner)).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, _) = s.get(&format!("/api/songs/{}", entry["id"]), None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    // searching: every word, any case
    let (_, v) = s.get("/api/library?q=ben", Some(&owner)).await;
    assert_eq!(v["total"], 2);
    let (_, v) = s.get("/api/library?q=BEN%20night", Some(&owner)).await;
    assert_eq!(v["total"], 1);
    assert_eq!(v["songs"][0]["title"], "Maybe the Night");
    let (_, v) = s.get("/api/library?q=nothing-like-it", Some(&owner)).await;
    assert_eq!((v["total"].as_i64(), v["count"].as_i64()), (Some(0), Some(0)));
    // paging
    let (_, v) = s.get("/api/library?limit=2", Some(&owner)).await;
    assert_eq!((v["total"].as_i64(), v["count"].as_i64(), v["offset"].as_i64()), (Some(5), Some(2), Some(0)));
    assert_eq!(v["songs"][0], all["songs"][0]);
    let (_, v) = s.get("/api/library?offset=4&limit=2", Some(&owner)).await;
    assert_eq!(v["count"], 1);
    assert_eq!(v["songs"][0], all["songs"][4]);
    let (_, v) = s.get("/api/library?offset=99", Some(&owner)).await;
    assert_eq!((v["total"].as_i64(), v["count"].as_i64()), (Some(5), Some(0)));
    let (_, v) = s.get("/api/library?q=ben&offset=1&limit=5", Some(&owner)).await;
    assert_eq!((v["total"].as_i64(), v["count"].as_i64()), (Some(2), Some(1)));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_server_keeps_its_id() {
    let s = server(true).await;
    let (_, v) = s.get("/api/status", None).await;
    let id = v["id"].as_str().unwrap().to_string();
    assert_eq!(id.len(), 32);
    assert!(id.chars().all(|c| c.is_ascii_hexdigit()));
    let owner = s.setup("Bassi").await;
    let (_, me) = s.get("/api/me", Some(&owner)).await;
    assert_eq!(me["server"]["id"], id.as_str());
    let (_, inv) = s.post("/api/invites", Some(&owner), json!({ "name": "Mika" })).await;
    let (_, joined) = s.post("/api/join", None, json!({ "code": inv["code"] })).await;
    assert_eq!(joined["server"]["id"], id.as_str());
    // the same after a restart (its address may have changed meanwhile)
    let cfg = rms::Config { domain: Some("music.example.com".into()), ..config(&s.dir, None, 1) };
    assert_eq!(rms::open(cfg).unwrap().server_id(), id);
    // another server: another id
    let other = server(true).await;
    let (_, v) = other.get("/api/status", None).await;
    assert_ne!(v["id"], id.as_str());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_join_page_opens_the_app() {
    let s = server(true).await;
    let owner = s.setup("Bassi").await;
    let (_, inv) = s.post("/api/invites", Some(&owner), json!({ "name": "Mika" })).await;
    let link = inv["link"].as_str().unwrap();
    let html = s.http.get(link).send().await.unwrap().text().await.unwrap();
    let encoded: String = link.chars().map(|c| match c { ':' => "%3A".to_string(), '/' => "%2F".to_string(), c => c.to_string() }).collect();
    assert!(html.contains(&format!("href=\"radiancemusic://join?u={encoded}\"")), "{html}");
    assert!(html.contains("Open in Radiance Music"));
    // the QR and the code stay
    assert!(html.contains("<svg") && html.contains(inv["code"].as_str().unwrap()));
}

/// The next text message on an events line that `ok` likes (others skipped).
async fn next_event<S>(ws: &mut S, ok: impl Fn(&Value) -> bool) -> Value
where
    S: futures_util::Stream<Item = Result<tokio_tungstenite::tungstenite::Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    // 30 s for the one wanted, whatever else comes meanwhile (the server's pings every 25 s, other events)
    let until = tokio::time::Instant::now() + Duration::from_secs(30);
    loop {
        let m = tokio::time::timeout_at(until, ws.next()).await.expect("an event in time").expect("the line is open").unwrap();
        if let Ok(text) = m.to_text() {
            if let Ok(v) = serde_json::from_str::<Value>(text) {
                if ok(&v) {
                    return v;
                }
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn change_events_instead_of_polling() {
    let s = server(true).await;
    let owner = s.setup("Bassi").await;
    let (mika, mika_id) = s.friend(&owner, "Mika").await;
    wait_for(&s, "/api/status", None, |v| v["models"]["state"] == "ready", 20).await;
    let (_, status) = s.get("/api/status", None).await;
    let url = format!("{}/api/events?t={mika}", s.base.replace("http://", "ws://"));
    assert!(tokio_tungstenite::connect_async(format!("{}/api/events", s.base.replace("http://", "ws://"))).await.is_err(), "no key, no events");
    let (mut ws, _) = tokio_tungstenite::connect_async(url).await.unwrap();
    let hello = next_event(&mut ws, |v| v["type"] == "hello").await;
    assert_eq!(hello["server"]["id"], status["id"]);

    // a song added: the library changed. (Its parts are said to follow, so the server doesn't split it
    // at once: its parts then land only after the split asked for below, never inside this first change,
    // as two changes close together go out as one "library".)
    let v = upload_song(&s, &owner, "Kai - Eleven.flac", "?parts=coming").await;
    let song = v["song"]["id"].clone();
    next_event(&mut ws, |v| v["type"] == "library").await;
    // a split asked for: the queue as it goes, up to done, and the library (its parts);
    // asking again gives its place, not a second job
    let (st, v) = s.post("/api/split", Some(&mika), json!({ "song": song })).await;
    assert!(st.is_success() && v["queued"] == true, "{v}");
    let (st, v) = s.post("/api/split", Some(&mika), json!({ "song": song })).await;
    assert!(st == StatusCode::OK && v["queued"] == false, "{v}");
    let first = next_event(&mut ws, |v| v["type"] == "queue").await;
    assert_eq!(first["jobs"][0]["song"]["title"], "Eleven");
    assert!(first["splitter"]["ready"].as_bool().unwrap());
    // (its parts land a moment before it's marked done: either order)
    let (mut done, mut parts) = (Value::Null, false);
    while done.is_null() || !parts {
        let v = next_event(&mut ws, |v| v["type"] == "library" || (v["type"] == "queue" && v["jobs"][0]["state"] == "done")).await;
        if v["type"] == "library" {
            parts = true;
        } else {
            done = v;
        }
    }
    assert_eq!(done["jobs"][0]["progress"], 1.0);
    // a party started and ended: on and off, with its host (the apps' party cards stop polling)
    let (st, _) = s.post("/api/party/start", Some(&owner), json!({})).await;
    assert_eq!(st, StatusCode::CREATED);
    let on = next_event(&mut ws, |v| v["type"] == "party").await;
    assert_eq!((on["on"].clone(), on["host"].clone()), (json!(true), json!("Bassi")));
    s.post("/api/party/end", Some(&owner), json!({})).await;
    let off = next_event(&mut ws, |v| v["type"] == "party").await;
    assert_eq!((off["on"].clone(), off["host"].clone()), (json!(false), Value::Null));
    // Mika's switches changed: she's told
    let res = s.http.patch(format!("{}/api/people/{mika_id}", s.base)).bearer_auth(&owner).json(&json!({ "can_split": false })).send().await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    next_event(&mut ws, |v| v["type"] == "me").await;
    // removed: told, then the line closes
    s.post(&format!("/api/people/{mika_id}/revoke"), Some(&owner), json!({})).await;
    next_event(&mut ws, |v| v["type"] == "me").await;
    let mut closed = false;
    for _ in 0..10 {
        match tokio::time::timeout(Duration::from_secs(5), ws.next()).await.unwrap() {
            Some(Ok(m)) if m.is_close() => {
                closed = true;
                break;
            }
            Some(Ok(_)) => continue,
            _ => {
                closed = true;
                break;
            }
        }
    }
    assert!(closed);
    let (st, _) = s.get("/api/me", Some(&mika)).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
}

/// The line closes right after the "me" of the removal itself, never after an earlier "me" (radiance-music#74:
/// a friend removed the moment they heard of a switch change could have their line closed without the
/// removal's own "me"). Many friends, each removed as soon as they're told of a change.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_removal_is_told_before_the_line_closes() {
    let s = server(true).await;
    let owner = s.setup("Bassi").await;
    for n in 0..25 {
        let (token, id) = s.friend(&owner, &format!("Friend {n}")).await;
        let (mut ws, _) = tokio_tungstenite::connect_async(format!("{}/api/events?t={token}", s.base.replace("http://", "ws://"))).await.unwrap();
        next_event(&mut ws, |v| v["type"] == "hello").await;
        let res = s.http.patch(format!("{}/api/people/{id}", s.base)).bearer_auth(&owner).json(&json!({ "can_split": false })).send().await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        next_event(&mut ws, |v| v["type"] == "me").await;
        s.post(&format!("/api/people/{id}/revoke"), Some(&owner), json!({})).await;
        next_event(&mut ws, |v| v["type"] == "me").await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_device_code_signs_in_the_same_person_once() {
    let s = server(true).await;
    let owner = s.setup("Bassi").await;
    let (mika, mika_id) = s.friend(&owner, "Mika").await;
    let (st, c) = s.post("/api/me/code", Some(&mika), json!({})).await;
    assert_eq!(st, StatusCode::CREATED, "{c}");
    let code = c["code"].as_str().unwrap().to_string();
    assert_eq!(code.len(), 9, "{code}");
    assert_eq!(code.as_bytes()[4], b'-');
    let db = rusqlite::Connection::open(s.dir.join("data/server.db")).unwrap();
    let (stored, created): (String, i64) = db.query_row("SELECT code_sha256, created_ms FROM device_codes", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!(c["expires_ms"].as_i64().unwrap(), created + rms::people::DEVICE_CODE_MS);
    // only the hash is kept
    assert_eq!(stored, rms::auth::hash(&rms::auth::plain_code(&code)));
    // typed small, with spaces: the same code
    let typed = code.replace('-', " ").to_lowercase();
    let (st, j) = s.post("/api/join", None, json!({ "code": typed, "device_name": "Mika's iPhone Home Screen" })).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let token = j["token"].as_str().unwrap().to_string();
    let (_, me) = s.get("/api/me", Some(&token)).await;
    assert_eq!(me["person"]["id"].as_i64().unwrap(), mika_id);
    // once
    let (st, _) = s.post("/api/join", None, json!({ "code": code })).await;
    assert_eq!(st, StatusCode::GONE);
    // the owner sees the new device under Mika
    let (_, people) = s.get("/api/people", Some(&owner), ).await;
    let mika_row = people["people"].as_array().unwrap().iter().find(|p| p["id"] == mika_id).unwrap().clone();
    assert!(mika_row["devices"].as_array().unwrap().iter().any(|d| d["name"] == "Mika's iPhone Home Screen"), "{mika_row}");
    // a new code replaces an earlier unused one
    let (_, a) = s.post("/api/me/code", Some(&mika), json!({})).await;
    let (_, b) = s.post("/api/me/code", Some(&mika), json!({})).await;
    let (st, _) = s.post("/api/join", None, json!({ "code": a["code"] })).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, _) = s.post("/api/join", None, json!({ "code": b["code"] })).await;
    assert_eq!(st, StatusCode::CREATED);
    // no token, no code
    let (st, _) = s.post("/api/me/code", None, json!({})).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_device_code_expires_after_ten_minutes() {
    let s = server(true).await;
    let owner = s.setup("Bassi").await;
    let (st, c) = s.post("/api/me/code", Some(&owner), json!({})).await;
    assert_eq!(st, StatusCode::CREATED, "{c}");
    let db = rusqlite::Connection::open(s.dir.join("data/server.db")).unwrap();
    db.busy_timeout(Duration::from_secs(5)).unwrap();
    db.execute("UPDATE device_codes SET created_ms = created_ms - 600001", []).unwrap();
    let (st, v) = s.post("/api/join", None, json!({ "code": c["code"] })).await;
    assert_eq!(st, StatusCode::GONE, "{v}");
    assert!(v["error"].as_str().unwrap().contains("expired"), "{v}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_removed_persons_code_is_refused() {
    let s = server(true).await;
    let owner = s.setup("Bassi").await;
    let (mika, mika_id) = s.friend(&owner, "Mika").await;
    let (_, c) = s.post("/api/me/code", Some(&mika), json!({})).await;
    s.post(&format!("/api/people/{mika_id}/revoke"), Some(&owner), json!({})).await;
    let (st, v) = s.post("/api/join", None, json!({ "code": c["code"] })).await;
    assert_eq!(st, StatusCode::GONE, "{v}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_removed_devices_pending_code_is_refused() {
    let s = server(true).await;
    let owner = s.setup("Bassi").await;
    let (mika, _) = s.friend(&owner, "Mika").await;
    let (_, me) = s.get("/api/me", Some(&mika)).await;
    let (_, c) = s.post("/api/me/code", Some(&mika), json!({})).await;
    let (st, _) = s.post(&format!("/api/devices/{}/revoke", me["device"]["id"]), Some(&owner), json!({})).await;
    assert_eq!(st, StatusCode::OK);
    let (st, v) = s.post("/api/join", None, json!({ "code": c["code"] })).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_new_device_code_clears_the_persons_old_rows() {
    let s = server(true).await;
    let owner = s.setup("Bassi").await;
    let (_, first) = s.post("/api/me/code", Some(&owner), json!({})).await;
    let (st, _) = s.post("/api/join", None, json!({ "code": first["code"] })).await;
    assert_eq!(st, StatusCode::CREATED);
    let db = rusqlite::Connection::open(s.dir.join("data/server.db")).unwrap();
    db.busy_timeout(Duration::from_secs(5)).unwrap();
    db.execute("UPDATE device_codes SET created_ms = created_ms - 600001", []).unwrap();
    let (st, _) = s.post("/api/me/code", Some(&owner), json!({})).await;
    assert_eq!(st, StatusCode::CREATED);
    let rows: i64 = db.query_row("SELECT COUNT(*) FROM device_codes", [], |r| r.get(0)).unwrap();
    assert_eq!(rows, 1);
}

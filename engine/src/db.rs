//! The app's data in one SQLite database, ~/.local/share/radiance-music/radiance.db:
//! liked songs, every play (the history; all of it is kept), where you left off
//! (the queue, the song in it and how far in) and which splits the server's
//! library has. Settings stay in settings.json, a small file to read or edit.
//!
//! The JSON files earlier versions wrote are read in when they're newer than
//! the last time (so nothing is lost switching over) and left as they are, as a
//! backup. A screenshot copy (RADIANCE_SHOT) reads but never writes.

use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::Value;

use crate::track::Track;
use crate::sync::{big, Removals, MOST_SONGS_GONE};
use radiance_core::library_sync::{merge_like, merge_playlist, LikeRow, PlaylistRow};

static DB: Mutex<Option<Connection>> = Mutex::new(None);

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS meta (name TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS liked (
    key TEXT PRIMARY KEY, place INTEGER NOT NULL,
    title TEXT NOT NULL, artist TEXT NOT NULL, album TEXT NOT NULL, track TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS plays (
    id INTEGER PRIMARY KEY, key TEXT NOT NULL, played_at INTEGER NOT NULL,
    title TEXT NOT NULL, artist TEXT NOT NULL, track TEXT NOT NULL, UNIQUE (key, played_at));
CREATE INDEX IF NOT EXISTS plays_by_time ON plays (played_at);
CREATE TABLE IF NOT EXISTS session (
    id INTEGER PRIMARY KEY CHECK (id = 1), queue TEXT NOT NULL, place INTEGER NOT NULL, position REAL NOT NULL);
CREATE TABLE IF NOT EXISTS hosted (key TEXT PRIMARY KEY, at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS skips (id INTEGER PRIMARY KEY, key TEXT NOT NULL, at INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS skips_by_key ON skips (key);
CREATE TABLE IF NOT EXISTS playlists (id INTEGER PRIMARY KEY, name TEXT NOT NULL, created INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS playlist_songs (
    playlist INTEGER NOT NULL, place INTEGER NOT NULL, key TEXT NOT NULL, track TEXT NOT NULL, PRIMARY KEY (playlist, key));
CREATE TABLE IF NOT EXISTS lyrics_checked (key TEXT PRIMARY KEY, at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS videos (video_id TEXT PRIMARY KEY, song_key TEXT NOT NULL, file TEXT NOT NULL, saved_at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS six_parts (key TEXT PRIMARY KEY, at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS two_parts (key TEXT PRIMARY KEY, at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS sing_keys (key TEXT PRIMARY KEY, root INTEGER NOT NULL, minor INTEGER NOT NULL, fixed INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS sing_best (key TEXT PRIMARY KEY, score INTEGER NOT NULL, at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS sing_recordings (file TEXT PRIMARY KEY, key TEXT NOT NULL, at INTEGER NOT NULL, score INTEGER NOT NULL);
";

fn dir() -> PathBuf {
    glib::user_data_dir().join("radiance-music")
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

fn shot() -> bool {
    std::env::var_os("RADIANCE_SHOT").is_some()
}

fn open() -> rusqlite::Result<Connection> {
    let _ = fs::create_dir_all(dir());
    let c = Connection::open(dir().join("radiance.db"))?;
    c.busy_timeout(Duration::from_secs(3))?;
    c.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;")?;
    c.execute_batch(SCHEMA)?;
    upgrade(&c)?;
    read_json(&c)?;
    Ok(c)
}

/// Runs `f` on the database (opened the first time). None if it can't be used.
fn with<T>(f: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Option<T> {
    let mut guard = DB.lock().ok()?;
    if guard.is_none() {
        *guard = open().map_err(|e| eprintln!("database: {e}")).ok();
    }
    f(guard.as_ref()?).map_err(|e| eprintln!("database: {e}")).ok()
}

/// A change (never from a screenshot copy).
fn write(f: impl FnOnce(&Connection) -> rusqlite::Result<()>) {
    if !shot() {
        with(f);
    }
}

fn json(t: &Track) -> String {
    t.to_json().to_string()
}

fn track(text: String) -> Option<Track> {
    serde_json::from_str::<Value>(&text).ok().as_ref().and_then(Track::from_json)
}

/// Earlier versions' JSON files, when newer than the last time they were read.
fn read_json(c: &Connection) -> rusqlite::Result<()> {
    let since: i64 = c.query_row("SELECT value FROM meta WHERE name = 'json_read_at'", [], |r| r.get::<_, String>(0)).optional()?.and_then(|v| v.parse().ok()).unwrap_or(0);
    let newer = |name: &str| -> Option<Value> {
        let p = dir().join(name);
        let changed = fs::metadata(&p).and_then(|m| m.modified()).ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs() as i64;
        (changed > since).then(|| fs::read_to_string(&p).ok().and_then(|t| serde_json::from_str(&t).ok())).flatten()
    };
    let tx = c.unchecked_transaction()?;
    if let Some(v) = newer("liked.json") {
        let liked: Vec<Track> = v.as_array().map(|a| a.iter().filter_map(Track::from_json).collect()).unwrap_or_default();
        put_liked(&tx, &liked)?;
    }
    if let Some(v) = newer("session.json") {
        let queue: Vec<Value> = v["queue"].as_array().cloned().unwrap_or_default();
        tx.execute(
            "INSERT OR REPLACE INTO session (id, queue, place, position) VALUES (1, ?1, ?2, ?3)",
            params![Value::Array(queue).to_string(), v["index"].as_i64().unwrap_or(0), v["position"].as_f64().unwrap_or(0.0)],
        )?;
        for h in v["history"].as_array().into_iter().flatten() {
            if let Some(t) = Track::from_json(h) {
                tx.execute(
                    "INSERT OR IGNORE INTO plays (key, played_at, title, artist, track) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![t.key(), h["played_at"].as_i64().unwrap_or(0), t.title, t.artist, json(&t)],
                )?;
            }
        }
    }
    if let Some(v) = newer("hosted.json") {
        for k in v.as_array().into_iter().flatten().filter_map(|k| k.as_str()) {
            tx.execute("INSERT OR IGNORE INTO hosted (key, at) VALUES (?1, ?2)", params![k, now()])?;
        }
    }
    tx.execute("INSERT OR REPLACE INTO meta (name, value) VALUES ('json_read_at', ?1)", params![now().to_string()])?;
    tx.commit()
}

/// Liked Songs as `liked` says, newest first. Each change is remembered for syncing (#1757): a song newly in the
/// list gets the time it was liked, a song gone from it leaves its unlike in `liked_gone`; both wait to be sent.
fn put_liked(c: &Connection, liked: &[Track]) -> rusqlite::Result<()> {
    let mut known: std::collections::HashMap<String, (i64, i64)> = std::collections::HashMap::new();
    {
        let mut q = c.prepare("SELECT key, COALESCE(liked_at, 0), sent FROM liked")?;
        for r in q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)))? {
            let (k, at, sent) = r?;
            known.insert(k, (at, sent));
        }
    }
    let now = now_ms();
    let keep: std::collections::HashSet<String> = liked.iter().map(|t| t.key()).collect();
    for (key, _) in known.iter().filter(|(k, _)| !keep.contains(*k)) {
        c.execute(
            "INSERT OR REPLACE INTO liked_gone (key, track, gone_at, sent) SELECT key, track, ?2, 0 FROM liked WHERE key = ?1",
            params![key, now],
        )?;
    }
    c.execute("DELETE FROM liked", [])?;
    let mut add = c.prepare("INSERT OR REPLACE INTO liked (key, place, title, artist, album, track, liked_at, sent) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)")?;
    let mut fresh_ones = 0;
    for (i, t) in liked.iter().enumerate() {
        let key = t.key();
        let (at, sent) = match known.get(&key) {
            Some(&(at, sent)) => (at, sent),
            None => {
                fresh_ones += 1;
                c.execute("DELETE FROM liked_gone WHERE key = ?1", params![key])?;
                (now - (fresh_ones - 1), 0)
            }
        };
        add.execute(params![key, i as i64, t.title, t.artist, t.album, json(t), at, sent])?;
    }
    if fresh_ones > 0 || known.len() != liked.len() {
        changed();
    }
    Ok(())
}

/// Adds what syncing needs to a database from before it (#1757); safe to run again. Likes kept before get times
/// in their order (newest first), playlists an id and a change time; all wait to be sent once signed in.
fn upgrade(c: &Connection) -> rusqlite::Result<()> {
    let has = |table: &str, column: &str| -> rusqlite::Result<bool> {
        let mut q = c.prepare(&format!("PRAGMA table_info({table})"))?;
        let names: Vec<String> = q.query_map([], |r| r.get::<_, String>(1))?.filter_map(|r| r.ok()).collect();
        Ok(names.iter().any(|n| n == column))
    };
    let tx = c.unchecked_transaction()?;
    if !has("liked", "liked_at")? {
        tx.execute_batch("ALTER TABLE liked ADD COLUMN liked_at INTEGER; ALTER TABLE liked ADD COLUMN sent INTEGER NOT NULL DEFAULT 0;")?;
    }
    if !has("playlists", "uid")? {
        tx.execute_batch("ALTER TABLE playlists ADD COLUMN uid TEXT; ALTER TABLE playlists ADD COLUMN changed_at INTEGER; ALTER TABLE playlists ADD COLUMN sent INTEGER NOT NULL DEFAULT 0;")?;
    }
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS liked_gone (key TEXT PRIMARY KEY, track TEXT NOT NULL, gone_at INTEGER NOT NULL, sent INTEGER NOT NULL DEFAULT 0);
         CREATE TABLE IF NOT EXISTS playlists_gone (uid TEXT PRIMARY KEY, name TEXT NOT NULL, gone_at INTEGER NOT NULL, sent INTEGER NOT NULL DEFAULT 0);
         CREATE UNIQUE INDEX IF NOT EXISTS playlists_by_uid ON playlists (uid);
         CREATE TABLE IF NOT EXISTS like_times (key TEXT PRIMARY KEY, liked_at INTEGER NOT NULL, sent INTEGER NOT NULL);
         CREATE TRIGGER IF NOT EXISTS keep_like_time BEFORE DELETE ON liked WHEN old.liked_at IS NOT NULL
             BEGIN INSERT OR REPLACE INTO like_times (key, liked_at, sent) VALUES (old.key, old.liked_at, old.sent); END;",
    )?;
    // back from an older version, which writes Liked Songs without their times: each song's own again
    tx.execute_batch(
        "UPDATE liked SET liked_at = (SELECT t.liked_at FROM like_times t WHERE t.key = liked.key),
             sent = COALESCE((SELECT t.sent FROM like_times t WHERE t.key = liked.key), 0) WHERE liked_at IS NULL;",
    )?;
    let missing: Vec<i64> = {
        let mut q = tx.prepare("SELECT place FROM liked WHERE liked_at IS NULL ORDER BY place")?;
        let v = q.query_map([], |r| r.get::<_, i64>(0))?.filter_map(|r| r.ok()).collect();
        v
    };
    if !missing.is_empty() {
        let now = now_ms();
        let times = radiance_core::library_sync::backfill_times(missing.len(), now);
        for (place, at) in missing.iter().zip(times) {
            tx.execute("UPDATE liked SET liked_at = ?2, sent = 0 WHERE place = ?1 AND liked_at IS NULL", params![place, at])?;
        }
    }
    let lists: Vec<(i64, i64)> = {
        let mut q = tx.prepare("SELECT id, created FROM playlists WHERE uid IS NULL")?;
        let v = q.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?.filter_map(|r| r.ok()).collect();
        v
    };
    for (id, created) in lists {
        tx.execute("UPDATE playlists SET uid = ?2, changed_at = ?3, sent = 0 WHERE id = ?1", params![id, uuid_v4(), created * 1000])?;
    }
    tx.commit()
}

/// A random id for a playlist (UUID version 4), the same on every device it reaches.
pub fn uuid_v4() -> String {
    let mut b = [0u8; 16];
    let _ = getrandom::fill(&mut b);
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

// ------------------------------------------------------------------ liked songs

/// The liked songs, newest first.
pub fn liked() -> Vec<Track> {
    liked_read().unwrap_or_default()
}

/// [liked]; None: the database couldn't be read (never to be taken for "no songs": keeping that would unlike all).
pub fn liked_read() -> Option<Vec<Track>> {
    with(|c| {
        let mut q = c.prepare("SELECT track FROM liked ORDER BY place")?;
        let rows = q.query_map([], |r| r.get::<_, String>(0))?;
        Ok(rows.filter_map(|r| r.ok().and_then(track)).collect())
    })
}

pub fn set_liked(liked: &[Track]) {
    write(|c| {
        let tx = c.unchecked_transaction()?;
        put_liked(&tx, liked)?;
        tx.commit()
    });
}

// ------------------------------------------------------------------ where you left off

/// The queue, the song in it and how far in.
pub fn session() -> (Vec<Track>, usize, f64) {
    with(|c| {
        c.query_row("SELECT queue, place, position FROM session WHERE id = 1", [], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, f64>(2)?)))
            .optional()
    })
    .flatten()
    .map(|(q, place, position)| {
        let v: Value = serde_json::from_str(&q).unwrap_or(Value::Null);
        let queue: Vec<Track> = v.as_array().map(|a| a.iter().filter_map(Track::from_json).collect()).unwrap_or_default();
        let place = (place.max(0) as usize).min(queue.len().saturating_sub(1));
        (queue, place, position.max(0.0))
    })
    .unwrap_or_default()
}

pub fn set_session(queue: &[Track], place: usize, position: f64) {
    let q = Value::Array(queue.iter().map(Track::to_json).collect()).to_string();
    write(|c| c.execute("INSERT OR REPLACE INTO session (id, queue, place, position) VALUES (1, ?1, ?2, ?3)", params![q, place as i64, position]).map(|_| ()));
}

// ------------------------------------------------------------------ history

/// The latest `n` plays, newest first: (song, when, unix seconds).
pub fn plays(n: usize) -> Vec<(Track, i64)> {
    with(|c| {
        let mut q = c.prepare("SELECT track, played_at FROM plays ORDER BY played_at DESC, id DESC LIMIT ?1")?;
        let rows = q.query_map(params![n as i64], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
        Ok(rows.filter_map(|r| r.ok()).filter_map(|(t, at)| Some((track(t)?, at))).collect())
    })
    .unwrap_or_default()
}

/// How many songs were played here, and when the first one was (unix seconds): the feedback pop-up's timing.
pub fn play_stats() -> (usize, Option<i64>) {
    with(|c| c.query_row("SELECT COUNT(*), MIN(played_at) FROM plays", [], |r| Ok((r.get::<_, i64>(0)? as usize, r.get::<_, Option<i64>>(1)?)))).unwrap_or((0, None))
}

pub fn add_play(t: &Track, at: i64) {
    write(|c| {
        c.execute("INSERT OR IGNORE INTO plays (key, played_at, title, artist, track) VALUES (?1, ?2, ?3, ?4, ?5)", params![t.key(), at, t.title, t.artist, json(t)]).map(|_| ())
    });
}

// ------------------------------------------------------------------ the server's library

pub fn hosted() -> std::collections::HashSet<String> {
    with(|c| {
        let mut q = c.prepare("SELECT key FROM hosted")?;
        let rows = q.query_map([], |r| r.get::<_, String>(0))?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    })
    .unwrap_or_default()
}

pub fn add_hosted(key: &str) {
    write(|c| c.execute("INSERT OR REPLACE INTO hosted (key, at) VALUES (?1, ?2)", params![key, now()]).map(|_| ()));
}

// ------------------------------------------------------------------ six parts

/// The song was ticked to be in six parts (Piano and Guitar too).
pub fn wants_six(key: &str) -> bool {
    with(|c| c.query_row("SELECT 1 FROM six_parts WHERE key = ?1", params![key], |_| Ok(())).optional()).flatten().is_some()
}

pub fn set_six(key: &str, on: bool) {
    if on {
        write(|c| c.execute("INSERT OR REPLACE INTO six_parts (key, at) VALUES (?1, ?2)", params![key, now()]).map(|_| ()));
    } else {
        write(|c| c.execute("DELETE FROM six_parts WHERE key = ?1", params![key]).map(|_| ()));
    }
}

// ------------------------------------------------------------------ two parts

/// The song was asked for in two (Music + Vocals, the fast split, #43), not since in four.
pub fn wants_two(key: &str) -> bool {
    with(|c| c.query_row("SELECT 1 FROM two_parts WHERE key = ?1", params![key], |_| Ok(())).optional()).flatten().is_some()
}

pub fn set_two(key: &str, on: bool) {
    if on {
        write(|c| c.execute("INSERT OR REPLACE INTO two_parts (key, at) VALUES (?1, ?2)", params![key, now()]).map(|_| ()));
    } else {
        write(|c| c.execute("DELETE FROM two_parts WHERE key = ?1", params![key]).map(|_| ()));
    }
}

// ------------------------------------------------------------------ saved music videos

/// A saved music video's file, by its YouTube id (if it's still there).
pub fn video_file(video_id: &str) -> Option<String> {
    with(|c| c.query_row("SELECT file FROM videos WHERE video_id = ?1", params![video_id], |r| r.get::<_, String>(0)).optional())
        .flatten()
        .filter(|f| !f.is_empty() && std::path::Path::new(f).exists())
}

/// The songs (keys) whose music video is saved, or that have none.
pub fn songs_with_video() -> std::collections::HashSet<String> {
    with(|c| {
        let mut q = c.prepare("SELECT song_key, file FROM videos")?;
        let rows = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        // a saved file, or "" for a song that has no official video
        Ok(rows.filter_map(|r| r.ok()).filter(|(_, f)| f.is_empty() || std::path::Path::new(f).exists()).map(|(k, _)| k).collect())
    })
    .unwrap_or_default()
}

pub fn add_video(video_id: &str, song_key: &str, file: &str) {
    write(|c| c.execute("INSERT OR REPLACE INTO videos (video_id, song_key, file, saved_at) VALUES (?1, ?2, ?3, ?4)", params![video_id, song_key, file, now()]).map(|_| ()));
}

// ------------------------------------------------------------------ lyrics checked

/// The song's kept lyrics were checked against its artist (see ui::recheck_lyrics).
pub fn lyrics_checked(key: &str) -> bool {
    with(|c| c.query_row("SELECT 1 FROM lyrics_checked WHERE key = ?1", params![key], |_| Ok(())).optional()).flatten().is_some()
}

pub fn set_lyrics_checked(key: &str) {
    write(|c| c.execute("INSERT OR REPLACE INTO lyrics_checked (key, at) VALUES (?1, ?2)", params![key, now()]).map(|_| ()));
}

// ------------------------------------------------------------------ playlists

/// Your playlists, oldest first: (id, name, how many songs).
pub fn playlists() -> Vec<(i64, String, usize)> {
    with(|c| {
        let mut q = c.prepare("SELECT p.id, p.name, (SELECT COUNT(*) FROM playlist_songs s WHERE s.playlist = p.id) FROM playlists p ORDER BY p.created, p.id")?;
        let rows = q.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)? as usize)))?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    })
    .unwrap_or_default()
}

/// A playlist's songs, in order.
pub fn playlist_songs(id: i64) -> Vec<Track> {
    with(|c| {
        let mut q = c.prepare("SELECT track FROM playlist_songs WHERE playlist = ?1 ORDER BY place")?;
        let rows = q.query_map(params![id], |r| r.get::<_, String>(0))?;
        Ok(rows.filter_map(|r| r.ok().and_then(track)).collect())
    })
    .unwrap_or_default()
}

pub fn create_playlist(name: &str) -> Option<i64> {
    if shot() {
        return None;
    }
    with(|c| create_playlist_in(c, name))
}

fn create_playlist_in(c: &Connection, name: &str) -> rusqlite::Result<i64> {
    c.execute("INSERT INTO playlists (name, created, uid, changed_at, sent) VALUES (?1, ?2, ?3, ?4, 0)", params![name, now(), uuid_v4(), now_ms()])?;
    let id = c.last_insert_rowid();
    changed();
    Ok(id)
}

/// A playlist was changed here: its change time, waiting to be sent (#1757).
fn touch_playlist(c: &Connection, id: i64) -> rusqlite::Result<()> {
    c.execute("UPDATE playlists SET changed_at = MAX(?2, COALESCE(changed_at, 0) + 1), sent = 0 WHERE id = ?1", params![id, now_ms()])?;
    changed();
    Ok(())
}

pub fn rename_playlist(id: i64, name: &str) {
    write(|c| rename_playlist_in(c, id, name));
}

fn rename_playlist_in(c: &Connection, id: i64, name: &str) -> rusqlite::Result<()> {
    c.execute("UPDATE playlists SET name = ?2 WHERE id = ?1", params![id, name])?;
    touch_playlist(c, id)
}

pub fn delete_playlist(id: i64) {
    write(|c| delete_playlist_in(c, id));
}

fn delete_playlist_in(c: &Connection, id: i64) -> rusqlite::Result<()> {
    let tx = c.unchecked_transaction()?;
    tx.execute(
        "INSERT OR REPLACE INTO playlists_gone (uid, name, gone_at, sent) SELECT uid, name, ?2, 0 FROM playlists WHERE id = ?1 AND uid IS NOT NULL",
        params![id, now_ms()],
    )?;
    tx.execute("DELETE FROM playlist_songs WHERE playlist = ?1", params![id])?;
    tx.execute("DELETE FROM playlists WHERE id = ?1", params![id])?;
    tx.commit()?;
    changed();
    Ok(())
}

/// Adds a song at the end (once: a song already there stays where it is). True if added.
pub fn add_to_playlist(id: i64, t: &Track) -> bool {
    if shot() {
        return false;
    }
    with(|c| add_to_playlist_in(c, id, t)).unwrap_or(false)
}

fn add_to_playlist_in(c: &Connection, id: i64, t: &Track) -> rusqlite::Result<bool> {
    let next: i64 = c.query_row("SELECT COALESCE(MAX(place), -1) + 1 FROM playlist_songs WHERE playlist = ?1", params![id], |r| r.get(0))?;
    let n = c.execute("INSERT OR IGNORE INTO playlist_songs (playlist, place, key, track) VALUES (?1, ?2, ?3, ?4)", params![id, next, t.key(), json(t)])?;
    if n > 0 {
        touch_playlist(c, id)?;
    }
    Ok(n > 0)
}

fn remove_from_playlist_in(c: &Connection, id: i64, key: &str) -> rusqlite::Result<()> {
    if c.execute("DELETE FROM playlist_songs WHERE playlist = ?1 AND key = ?2", params![id, key])? > 0 {
        touch_playlist(c, id)?;
    }
    Ok(())
}

pub fn remove_from_playlist(id: i64, key: &str) {
    write(|c| remove_from_playlist_in(c, id, key));
}

// ------------------------------------------------------------------ syncing with the account (#1757)

/// What a song from the account did here.
#[derive(Debug)]
pub enum RemoteLike {
    /// Now in Liked Songs (liked on another device).
    Added(Track),
    /// Taken out of Liked Songs (unliked on another device).
    Removed(Track),
    Same,
}

static ON_CHANGE: Mutex<Option<fn()>> = Mutex::new(None);

/// What to call after a change made here (the sync worker arms its send).
pub fn on_local_change(f: fn()) {
    if let Ok(mut g) = ON_CHANGE.lock() {
        *g = Some(f);
    }
}

fn changed() {
    if let Some(f) = ON_CHANGE.lock().ok().and_then(|g| *g) {
        f();
    }
}

fn songs_of(c: &Connection, id: i64) -> rusqlite::Result<Vec<(String, String)>> {
    let mut q = c.prepare("SELECT key, track FROM playlist_songs WHERE playlist = ?1 ORDER BY place")?;
    let v = q.query_map(params![id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?.filter_map(|r| r.ok()).collect();
    Ok(v)
}

/// A song as the account gave it, made safe to keep here: it must be the song its key says, and nothing that only
/// means something on one device (its saved file) is taken from another.
fn remote_track(key: &str, text: &str) -> Option<Track> {
    let mut t = track(text.to_string())?;
    if t.key() != key {
        return None;
    }
    t.file = None;
    if !(t.art.starts_with("https://") || t.art.starts_with("http://")) {
        t.art.clear();
    }
    Some(t)
}

/// `t` as kept here, with what the account also said about it: which server a server's song is on.
fn kept_text(t: &Track, from: &str) -> String {
    let mut v = t.to_json();
    if let Some(server) = serde_json::from_str::<Value>(from).ok().and_then(|f| f.get("server").cloned()).filter(Value::is_object) {
        v["server"] = server;
    }
    v.to_string()
}

/// Changes made here not sent yet: likes and unlikes; playlists made, changed or deleted.
fn unsent_in(c: &Connection) -> rusqlite::Result<(Vec<LikeRow>, Vec<PlaylistRow>)> {
    let mut likes = Vec::new();
    let mut q = c.prepare("SELECT key, track, liked_at FROM liked WHERE sent = 0 ORDER BY place")?;
    for r in q.query_map([], |r| Ok(LikeRow { key: r.get(0)?, track: r.get(1)?, liked_at_ms: r.get(2)?, gone_at_ms: None }))? {
        likes.push(r?);
    }
    let mut q = c.prepare("SELECT key, track, gone_at FROM liked_gone WHERE sent = 0")?;
    for r in q.query_map([], |r| Ok(LikeRow { key: r.get(0)?, track: r.get(1)?, liked_at_ms: 0, gone_at_ms: Some(r.get(2)?) }))? {
        likes.push(r?);
    }
    let mut lists = Vec::new();
    let rows: Vec<(i64, String, String, i64)> = {
        let mut q = c.prepare("SELECT id, uid, name, changed_at FROM playlists WHERE sent = 0 AND uid IS NOT NULL ORDER BY created, id")?;
        let v = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.filter_map(|r| r.ok()).collect();
        v
    };
    for (id, uid, name, changed_at_ms) in rows {
        lists.push(PlaylistRow { uid, name, songs: songs_of(c, id)?, changed_at_ms, gone_at_ms: None });
    }
    let mut q = c.prepare("SELECT uid, name, gone_at FROM playlists_gone WHERE sent = 0")?;
    for r in q.query_map([], |r| Ok(PlaylistRow { uid: r.get(0)?, name: r.get(1)?, songs: Vec::new(), changed_at_ms: 0, gone_at_ms: Some(r.get(2)?) }))? {
        lists.push(r?);
    }
    Ok((likes, lists))
}

/// Everything here waits to be sent again (signed in to another account: it gets this computer's lists too).
fn resend_all_in(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch("UPDATE liked SET sent = 0; UPDATE liked_gone SET sent = 0; UPDATE playlists SET sent = 0; UPDATE playlists_gone SET sent = 0;")
}

/// False: the database couldn't.
pub fn resend_all() -> bool {
    shot() || with(resend_all_in).is_some()
}

/// The rows the account has kept: sent, unless changed here again since they were read.
fn mark_sent_in(c: &Connection, likes: &[LikeRow], lists: &[PlaylistRow]) -> rusqlite::Result<()> {
    let tx = c.unchecked_transaction()?;
    for l in likes {
        match l.gone_at_ms {
            None => tx.execute("UPDATE liked SET sent = 1 WHERE key = ?1 AND liked_at = ?2", params![l.key, l.liked_at_ms])?,
            Some(g) => tx.execute("UPDATE liked_gone SET sent = 1 WHERE key = ?1 AND gone_at = ?2", params![l.key, g])?,
        };
    }
    for p in lists {
        match p.gone_at_ms {
            None => tx.execute("UPDATE playlists SET sent = 1 WHERE uid = ?1 AND changed_at = ?2", params![p.uid, p.changed_at_ms])?,
            Some(g) => tx.execute("UPDATE playlists_gone SET sent = 1 WHERE uid = ?1 AND gone_at = ?2", params![p.uid, g])?,
        };
    }
    tx.commit()
}

/// A song's state from the account, merged with what's here (the later change wins). Never marks anything unsent.
fn apply_like_in(c: &Connection, remote: &LikeRow) -> rusqlite::Result<RemoteLike> {
    let here: Option<(String, i64)> = c.query_row("SELECT track, liked_at FROM liked WHERE key = ?1", params![remote.key], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
    let gone: Option<(String, i64)> = c.query_row("SELECT track, gone_at FROM liked_gone WHERE key = ?1", params![remote.key], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
    let local = match (&here, &gone) {
        (Some((t, at)), g) => Some(LikeRow { key: remote.key.clone(), track: t.clone(), liked_at_ms: *at, gone_at_ms: g.as_ref().map(|g| g.1) }),
        (None, Some((t, g))) => Some(LikeRow { key: remote.key.clone(), track: t.clone(), liked_at_ms: 0, gone_at_ms: Some(*g) }),
        (None, None) => None,
    };
    let merged = merge_like(local.as_ref(), remote);
    let tx = c.unchecked_transaction()?;
    let done = if merged.is_liked() {
        if let Some((_, at)) = &here {
            if *at != merged.liked_at_ms {
                tx.execute("UPDATE liked SET liked_at = ?2 WHERE key = ?1", params![remote.key, merged.liked_at_ms])?;
            }
            RemoteLike::Same
        } else {
            // the song as kept here if it was here before (its saved file), else as the account has it
            let Some((t, text)) = (match &gone {
                Some((kept, _)) => track(kept.clone()).map(|t| (t, kept.clone())),
                None => remote_track(&remote.key, &remote.track).map(|t| { let text = kept_text(&t, &remote.track); (t, text) }),
            }) else {
                return Ok(RemoteLike::Same);
            };
            let place: i64 = tx.query_row("SELECT COUNT(*) FROM liked WHERE liked_at > ?1", params![merged.liked_at_ms], |r| r.get(0))?;
            tx.execute("UPDATE liked SET place = place + 1 WHERE place >= ?1", params![place])?;
            tx.execute(
                "INSERT INTO liked (key, place, title, artist, album, track, liked_at, sent) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1)",
                params![remote.key, place, t.title, t.artist, t.album, text, merged.liked_at_ms],
            )?;
            tx.execute("DELETE FROM liked_gone WHERE key = ?1", params![remote.key])?;
            RemoteLike::Added(t)
        }
    } else {
        let g = merged.gone_at_ms.unwrap_or(0);
        match &here {
            Some((text, _)) => {
                let t = track(text.clone());
                tx.execute("INSERT OR REPLACE INTO liked_gone (key, track, gone_at, sent) VALUES (?1, ?2, ?3, 1)", params![remote.key, text, g])?;
                let place: i64 = tx.query_row("SELECT place FROM liked WHERE key = ?1", params![remote.key], |r| r.get(0))?;
                tx.execute("DELETE FROM liked WHERE key = ?1", params![remote.key])?;
                tx.execute("UPDATE liked SET place = place - 1 WHERE place > ?1", params![place])?;
                t.map(RemoteLike::Removed).unwrap_or(RemoteLike::Same)
            }
            None => {
                let text = match &gone {
                    Some((kept, _)) => kept.clone(),
                    None => match remote_track(&remote.key, &remote.track) {
                        Some(t) => kept_text(&t, &remote.track),
                        None => return Ok(RemoteLike::Same),
                    },
                };
                tx.execute(
                    "INSERT INTO liked_gone (key, track, gone_at, sent) VALUES (?1, ?2, ?3, 1) ON CONFLICT(key) DO UPDATE SET gone_at = MAX(gone_at, excluded.gone_at)",
                    params![remote.key, text, g],
                )?;
                RemoteLike::Same
            }
        }
    };
    tx.commit()?;
    Ok(done)
}

/// A playlist's state from the account, merged with what's here. True if anything here changed.
fn apply_playlist_in(c: &Connection, remote: &PlaylistRow) -> rusqlite::Result<bool> {
    let here: Option<(i64, String, i64)> = c
        .query_row("SELECT id, name, COALESCE(changed_at, 0) FROM playlists WHERE uid = ?1", params![remote.uid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()?;
    let gone: Option<(String, i64)> = c.query_row("SELECT name, gone_at FROM playlists_gone WHERE uid = ?1", params![remote.uid], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
    let local = match (&here, &gone) {
        (Some((id, name, at)), g) => Some(PlaylistRow { uid: remote.uid.clone(), name: name.clone(), songs: songs_of(c, *id)?, changed_at_ms: *at, gone_at_ms: g.as_ref().map(|g| g.1) }),
        (None, Some((name, g))) => Some(PlaylistRow { uid: remote.uid.clone(), name: name.clone(), songs: Vec::new(), changed_at_ms: 0, gone_at_ms: Some(*g) }),
        (None, None) => None,
    };
    let merged = merge_playlist(local.as_ref(), remote);
    if local.as_ref() == Some(&merged) || (local.is_none() && merged.is_gone()) {
        if local.is_none() {
            c.execute("INSERT OR REPLACE INTO playlists_gone (uid, name, gone_at, sent) VALUES (?1, ?2, ?3, 1)", params![remote.uid, remote.name, remote.gone_at_ms.unwrap_or(0)])?;
        }
        return Ok(false);
    }
    let tx = c.unchecked_transaction()?;
    if merged.is_gone() {
        if let Some((id, _, _)) = &here {
            tx.execute("DELETE FROM playlist_songs WHERE playlist = ?1", params![id])?;
            tx.execute("DELETE FROM playlists WHERE id = ?1", params![id])?;
        }
        // a delete made here and not sent yet (the account only has an older change) still goes
        let theirs = remote.gone_at_ms.is_some_and(|g| Some(g) >= merged.gone_at_ms);
        tx.execute(
            "INSERT INTO playlists_gone (uid, name, gone_at, sent) VALUES (?1, ?2, ?3, ?4) ON CONFLICT(uid) DO UPDATE SET name = excluded.name, gone_at = excluded.gone_at, sent = MAX(sent, excluded.sent)",
            params![merged.uid, merged.name, merged.gone_at_ms.unwrap_or(0), theirs],
        )?;
    } else {
        let id = match &here {
            Some((id, _, _)) => {
                tx.execute("UPDATE playlists SET name = ?2, changed_at = ?3 WHERE id = ?1", params![id, merged.name, merged.changed_at_ms])?;
                *id
            }
            None => {
                tx.execute("INSERT INTO playlists (name, created, uid, changed_at, sent) VALUES (?1, ?2, ?3, ?4, 1)", params![merged.name, merged.changed_at_ms / 1000, merged.uid, merged.changed_at_ms])?;
                tx.last_insert_rowid()
            }
        };
        // a song already in this playlist here keeps how it's kept here; one from the account is made safe first
        let mine: std::collections::HashMap<String, String> = local.as_ref().map(|l| l.songs.iter().cloned().collect()).unwrap_or_default();
        tx.execute("DELETE FROM playlist_songs WHERE playlist = ?1", params![id])?;
        let mut place = 0i64;
        for (key, text) in &merged.songs {
            let Some(kept) = mine.get(key).cloned().or_else(|| remote_track(key, text).map(|t| kept_text(&t, text))) else { continue };
            tx.execute("INSERT OR IGNORE INTO playlist_songs (playlist, place, key, track) VALUES (?1, ?2, ?3, ?4)", params![id, place, key, kept])?;
            place += 1;
        }
        tx.execute("DELETE FROM playlists_gone WHERE uid = ?1 AND gone_at < ?2", params![merged.uid, merged.changed_at_ms])?;
    }
    tx.commit()?;
    Ok(true)
}

/// What of the account's rows would take a song or a playlist out of here.
fn removals_in(c: &Connection, likes: &[LikeRow], lists: &[PlaylistRow]) -> rusqlite::Result<Removals> {
    let count = |sql: &str| c.query_row(sql, [], |r| r.get::<_, i64>(0)).map(|n| n as usize);
    let mut out = Removals { liked: count("SELECT COUNT(*) FROM liked")?, playlists: count("SELECT COUNT(*) FROM playlists")?, ..Default::default() };
    for l in likes.iter().filter(|l| !l.is_liked()) {
        let at: Option<i64> = c.query_row("SELECT COALESCE(liked_at, 0) FROM liked WHERE key = ?1", params![l.key], |r| r.get(0)).optional()?;
        if at.is_some_and(|at| l.gone_at_ms.is_some_and(|g| g >= at.max(l.liked_at_ms))) {
            out.likes.push(l.clone());
        }
    }
    for p in lists.iter().filter(|p| p.is_gone()) {
        let at: Option<i64> = c.query_row("SELECT COALESCE(changed_at, 0) FROM playlists WHERE uid = ?1", params![p.uid], |r| r.get(0)).optional()?;
        if at.is_some_and(|at| p.gone_at_ms.is_some_and(|g| g >= at.max(p.changed_at_ms))) {
            out.lists.push(p.clone());
        }
    }
    // a playlist that stays, but whose newer song list from the account would take much of it out
    for p in lists.iter().filter(|p| !p.is_gone()) {
        let here: Option<(i64, i64)> = c.query_row("SELECT id, COALESCE(changed_at, 0) FROM playlists WHERE uid = ?1", params![p.uid], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        let Some((id, at)) = here else { continue };
        if p.changed_at_ms <= at {
            continue;
        }
        let mine: Vec<String> = songs_of(c, id)?.into_iter().map(|s| s.0).collect();
        let theirs: std::collections::HashSet<&str> = p.songs.iter().filter(|(k, t)| mine.contains(k) || remote_track(k, t).is_some()).map(|s| s.0.as_str()).collect();
        let lost: Vec<String> = mine.iter().filter(|k| !theirs.contains(k.as_str())).cloned().collect();
        let big_cut = big(lost.len(), mine.len(), MOST_SONGS_GONE);
        if big_cut || (!mine.is_empty() && theirs.is_empty()) {
            out.big_cut |= big_cut;
            out.cut.push((p.clone(), lost));
        }
    }
    Ok(out)
}

/// Those stay here: each changed again just after the account took it out, to be sent.
fn keep_removals_in(c: &Connection, r: &Removals) -> rusqlite::Result<()> {
    let tx = c.unchecked_transaction()?;
    for l in &r.likes {
        tx.execute("UPDATE liked SET liked_at = ?2, sent = 0 WHERE key = ?1", params![l.key, now_ms().max(l.gone_at_ms.unwrap_or(0) + 1)])?;
    }
    for p in r.lists.iter().chain(r.cut.iter().map(|c| &c.0)) {
        tx.execute("UPDATE playlists SET changed_at = ?2, sent = 0 WHERE uid = ?1", params![p.uid, now_ms().max(p.gone_at_ms.unwrap_or(0) + 1).max(p.changed_at_ms + 1)])?;
    }
    tx.commit()
}

fn clear_gone_in(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch("DELETE FROM liked_gone; DELETE FROM playlists_gone;")
}

/// None: the database couldn't say (never "nothing would go").
pub fn removals(likes: &[LikeRow], lists: &[PlaylistRow]) -> Option<Removals> {
    with(|c| removals_in(c, likes, lists))
}

pub fn keep_removals(r: &Removals) -> bool {
    shot() || with(|c| keep_removals_in(c, r)).is_some()
}

pub fn clear_gone() -> bool {
    shot() || with(clear_gone_in).is_some()
}

pub fn sync_joined() -> bool {
    meta_i64("sync_joined") != 0
}

pub fn set_sync_joined(joined: bool) {
    set_meta_i64("sync_joined", joined as i64);
}

/// When the lists last matched the account's (ms, this clock).
pub fn sync_at_ms() -> i64 {
    meta_i64("sync_at_ms")
}

pub fn set_sync_at_ms(at: i64) {
    set_meta_i64("sync_at_ms", at);
}

pub fn unsent() -> (Vec<LikeRow>, Vec<PlaylistRow>) {
    with(unsent_in).unwrap_or_default()
}

pub fn mark_sent(likes: &[LikeRow], lists: &[PlaylistRow]) {
    write(|c| mark_sent_in(c, likes, lists));
}

/// None: the database couldn't take it (the round keeps its rev, so it's asked for again).
pub fn apply_remote_like(r: &LikeRow) -> Option<RemoteLike> {
    if shot() {
        return Some(RemoteLike::Same);
    }
    with(|c| apply_like_in(c, r))
}

/// Whether anything here changed; None: the database couldn't take it.
pub fn apply_remote_playlist(r: &PlaylistRow) -> Option<bool> {
    if shot() {
        return Some(false);
    }
    with(|c| apply_playlist_in(c, r))
}

fn meta_i64(name: &str) -> i64 {
    with(|c| c.query_row("SELECT value FROM meta WHERE name = ?1", params![name], |r| r.get::<_, String>(0)).optional())
        .flatten()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

fn set_meta_i64(name: &str, v: i64) {
    write(|c| c.execute("INSERT OR REPLACE INTO meta (name, value) VALUES (?1, ?2)", params![name, v.to_string()]).map(|_| ()));
}

fn meta_text(name: &str) -> String {
    with(|c| c.query_row("SELECT value FROM meta WHERE name = ?1", params![name], |r| r.get::<_, String>(0)).optional()).flatten().unwrap_or_default()
}

/// Which account this computer's sync state (rev, what was sent) belongs to.
pub fn sync_account() -> String {
    meta_text("sync_account")
}

pub fn set_sync_account(who: &str) {
    write(|c| c.execute("INSERT OR REPLACE INTO meta (name, value) VALUES (?1, ?2)", params!["sync_account", who]).map(|_| ()));
}

/// The account's change counter this device has seen everything up to.
pub fn sync_rev() -> i64 {
    meta_i64("sync_rev")
}

pub fn set_sync_rev(rev: i64) {
    set_meta_i64("sync_rev", rev);
}

/// Server time minus this device's clock (ms), from the last sync.
pub fn sync_offset_ms() -> i64 {
    meta_i64("sync_offset_ms")
}

pub fn set_sync_offset_ms(ms: i64) {
    set_meta_i64("sync_offset_ms", ms);
}

// ------------------------------------------------------------------ the library moved

/// Every song's kept path from folder `from` to folder `to` (liked songs,
/// history, the queue, playlists, saved videos).
pub fn relocate(from: &std::path::Path, to: &std::path::Path) {
    let seps: &[char] = if std::path::MAIN_SEPARATOR == '/' { &['/'] } else { &[std::path::MAIN_SEPARATOR, '/'] };
    let pairs = relocations(&from.display().to_string(), &to.display().to_string(), seps);
    write(|c| {
        let tx = c.unchecked_transaction()?;
        for (raw_from, raw_to, json_from, json_to) in &pairs {
            for (table, column) in [("liked", "track"), ("plays", "track"), ("session", "queue"), ("playlist_songs", "track")] {
                tx.execute(&format!("UPDATE {table} SET {column} = replace({column}, ?1, ?2)"), params![json_from, json_to])?;
            }
            tx.execute("UPDATE videos SET file = replace(file, ?1, ?2) WHERE file != ''", params![raw_from, raw_to])?;
        }
        tx.commit()
    });
}

/// What `relocate` replaces: the old folder and the new, each followed by a path separator (as
/// is, for the videos' file column, and as JSON text inside the tracks), for each separator the
/// paths may use. Windows writes `\`: with only `/` it matched nothing there, so a moved library's
/// songs still pointed at the old, empty folder (ribs03, 2026-11-04).
fn relocations(from: &str, to: &str, seps: &[char]) -> Vec<(String, String, String, String)> {
    let esc = |s: &str| serde_json::to_string(s).unwrap_or_default().trim_matches('"').to_string();
    seps.iter()
        .map(|sep| {
            let (rf, rt) = (format!("{from}{sep}"), format!("{to}{sep}"));
            let (jf, jt) = (esc(&rf), esc(&rt));
            (rf, rt, jf, jt)
        })
        .collect()
}

// ------------------------------------------------------------------ plays and skips

/// How many times each song was played, and skipped (moved on from early).
pub fn counts() -> std::collections::HashMap<String, (usize, usize)> {
    let mut out: std::collections::HashMap<String, (usize, usize)> = std::collections::HashMap::new();
    with(|c| {
        let mut q = c.prepare("SELECT key, COUNT(*) FROM plays GROUP BY key")?;
        for r in q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?.flatten() {
            out.entry(r.0).or_default().0 = r.1 as usize;
        }
        let mut q = c.prepare("SELECT key, COUNT(*) FROM skips GROUP BY key")?;
        for r in q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?.flatten() {
            out.entry(r.0).or_default().1 = r.1 as usize;
        }
        Ok(())
    });
    out
}

pub fn add_skip(key: &str) {
    write(|c| c.execute("INSERT INTO skips (key, at) VALUES (?1, ?2)", params![key, now()]).map(|_| ()));
}

/// A song's key for Sing: (root 0–11, minor, fixed by the singer with the key picker). None: not found yet.
pub fn sing_key(key: &str) -> Option<(u8, bool, bool)> {
    with(|c| sing_key_in(c, key)).flatten()
}

fn sing_key_in(c: &Connection, key: &str) -> rusqlite::Result<Option<(u8, bool, bool)>> {
    c.query_row("SELECT root, minor, fixed FROM sing_keys WHERE key = ?1", params![key], |r| Ok((r.get::<_, i64>(0)?.rem_euclid(12) as u8, r.get::<_, i64>(1)? != 0, r.get::<_, i64>(2)? != 0))).optional()
}

/// Keeps a song's key (`fixed`: the singer chose it; a found key never replaces a fixed one).
pub fn set_sing_key(key: &str, root: u8, minor: bool, fixed: bool) {
    write(|c| set_sing_key_in(c, key, root, minor, fixed));
}

fn set_sing_key_in(c: &Connection, key: &str, root: u8, minor: bool, fixed: bool) -> rusqlite::Result<()> {
    if !fixed && sing_key_in(c, key)?.is_some_and(|k| k.2) {
        return Ok(()); // the singer's own choice stays
    }
    c.execute("INSERT OR REPLACE INTO sing_keys (key, root, minor, fixed) VALUES (?1, ?2, ?3, ?4)", params![key, root % 12, minor as i64, fixed as i64]).map(|_| ())
}

/// A song's best score in Sing.
pub fn sing_best(key: &str) -> Option<u8> {
    with(|c| sing_best_in(c, key)).flatten()
}

fn sing_best_in(c: &Connection, key: &str) -> rusqlite::Result<Option<u8>> {
    c.query_row("SELECT score FROM sing_best WHERE key = ?1", params![key], |r| Ok(r.get::<_, i64>(0)?.clamp(0, 100) as u8)).optional()
}

/// A score sung: kept when it's the song's best. True: a new best.
pub fn sing_scored(key: &str, score: u8) -> bool {
    if shot() {
        return false;
    }
    with(|c| sing_scored_in(c, key, score, now())).unwrap_or(false)
}

fn sing_scored_in(c: &Connection, key: &str, score: u8, at: i64) -> rusqlite::Result<bool> {
    if sing_best_in(c, key)?.is_some_and(|b| b >= score) {
        return Ok(false);
    }
    c.execute("INSERT OR REPLACE INTO sing_best (key, score, at) VALUES (?1, ?2, ?3)", params![key, score.min(100), at])?;
    Ok(true)
}

/// A recording made in Sing.
#[derive(Clone, Debug, PartialEq)]
pub struct SingRecording {
    pub file: String,
    pub key: String,
    pub at: i64,
    pub score: u8,
}

pub fn add_sing_recording(r: &SingRecording) {
    write(|c| add_sing_recording_in(c, r));
}

fn add_sing_recording_in(c: &Connection, r: &SingRecording) -> rusqlite::Result<()> {
    c.execute("INSERT OR REPLACE INTO sing_recordings (file, key, at, score) VALUES (?1, ?2, ?3, ?4)", params![r.file, r.key, r.at, r.score.min(100)]).map(|_| ())
}

/// Sing's recordings, newest first (those whose file is gone are left out).
pub fn sing_recordings() -> Vec<SingRecording> {
    with(sing_recordings_in).unwrap_or_default().into_iter().filter(|r| std::path::Path::new(&r.file).exists()).collect()
}

fn sing_recordings_in(c: &Connection) -> rusqlite::Result<Vec<SingRecording>> {
    let mut q = c.prepare("SELECT file, key, at, score FROM sing_recordings ORDER BY at DESC")?;
    let rows = q.query_map([], |r| Ok(SingRecording { file: r.get(0)?, key: r.get(1)?, at: r.get(2)?, score: r.get::<_, i64>(3)?.clamp(0, 100) as u8 }))?;
    rows.collect()
}

pub fn forget_sing_recording(file: &str) {
    write(|c| c.execute("DELETE FROM sing_recordings WHERE file = ?1", params![file]).map(|_| ()));
}

// ------------------------------------------------------------------ a database of its own (tests, two devices)

/// A database apart from the app's own, in memory: what a second device would keep (the sync tests).
pub struct Store(Connection);

impl Store {
    pub fn memory() -> Store {
        let c = Connection::open_in_memory().expect("an in-memory database");
        c.execute_batch(SCHEMA).expect("schema");
        upgrade(&c).expect("upgrade");
        Store(c)
    }
    pub fn set_liked(&self, liked: &[Track]) {
        put_liked(&self.0, liked).expect("liked");
    }
    pub fn liked(&self) -> Vec<Track> {
        let mut q = self.0.prepare("SELECT track FROM liked ORDER BY place").expect("query");
        q.query_map([], |r| r.get::<_, String>(0)).expect("rows").filter_map(|r| r.ok().and_then(track)).collect()
    }
    pub fn create_playlist(&self, name: &str) -> i64 {
        create_playlist_in(&self.0, name).expect("playlist")
    }
    pub fn rename_playlist(&self, id: i64, name: &str) {
        rename_playlist_in(&self.0, id, name).expect("rename");
    }
    pub fn add_to_playlist(&self, id: i64, t: &Track) -> bool {
        add_to_playlist_in(&self.0, id, t).expect("add")
    }
    pub fn remove_from_playlist(&self, id: i64, key: &str) {
        remove_from_playlist_in(&self.0, id, key).expect("remove");
    }
    pub fn delete_playlist(&self, id: i64) {
        delete_playlist_in(&self.0, id).expect("delete");
    }
    /// (uid, name, song keys in order) of each playlist.
    pub fn playlists(&self) -> Vec<(String, String, Vec<String>)> {
        let mut q = self.0.prepare("SELECT id, uid, name FROM playlists ORDER BY created, id").expect("query");
        let rows: Vec<(i64, String, String)> = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).expect("rows").filter_map(|r| r.ok()).collect();
        rows.into_iter().map(|(id, uid, name)| (uid, name, songs_of(&self.0, id).unwrap_or_default().into_iter().map(|s| s.0).collect())).collect()
    }
    pub fn unsent(&self) -> (Vec<LikeRow>, Vec<PlaylistRow>) {
        unsent_in(&self.0).unwrap_or_default()
    }
    pub fn mark_sent(&self, likes: &[LikeRow], lists: &[PlaylistRow]) {
        mark_sent_in(&self.0, likes, lists).expect("mark");
    }
    pub fn apply_like(&self, r: &LikeRow) -> RemoteLike {
        apply_like_in(&self.0, r).expect("apply like")
    }
    pub fn apply_playlist(&self, r: &PlaylistRow) -> bool {
        apply_playlist_in(&self.0, r).expect("apply playlist")
    }
    pub fn meta(&self, name: &str) -> i64 {
        self.0.query_row("SELECT value FROM meta WHERE name = ?1", params![name], |r| r.get::<_, String>(0)).optional().ok().flatten().and_then(|v| v.parse().ok()).unwrap_or(0)
    }
    pub fn meta_text(&self, name: &str) -> String {
        self.0.query_row("SELECT value FROM meta WHERE name = ?1", params![name], |r| r.get::<_, String>(0)).optional().ok().flatten().unwrap_or_default()
    }
    pub fn set_meta_text(&self, name: &str, v: &str) {
        self.0.execute("INSERT OR REPLACE INTO meta (name, value) VALUES (?1, ?2)", params![name, v]).expect("meta");
    }
    pub fn resend_all(&self) {
        resend_all_in(&self.0).expect("resend");
    }
    pub fn removals(&self, likes: &[LikeRow], lists: &[PlaylistRow]) -> Removals {
        removals_in(&self.0, likes, lists).expect("removals")
    }
    pub fn keep_removals(&self, r: &Removals) {
        keep_removals_in(&self.0, r).expect("keep");
    }
    pub fn clear_gone(&self) {
        clear_gone_in(&self.0).expect("clear");
    }
    pub fn set_meta(&self, name: &str, v: i64) {
        self.0.execute("INSERT OR REPLACE INTO meta (name, value) VALUES (?1, ?2)", params![name, v.to_string()]).expect("meta");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use radiance_core::library_sync::{LikeRow, PlaylistRow};

    #[test]
    fn a_moved_library_is_found_with_windows_paths() {
        // ribs03, 2026-11-04: Storage → move to D:, and Liked Songs still pointed at C:
        let pairs = relocations(r"C:\Users\Radiance\Music\Radiance Music", r"D:\Music\Radiance Music", &['\\', '/']);
        let track = r#"{"title":"Song","file":"C:\\Users\\Radiance\\Music\\Radiance Music\\Ana - Song.opus"}"#; // liked.track: JSON text
        let moved = pairs.iter().fold(track.to_string(), |s, (_, _, jf, jt)| s.replace(jf.as_str(), jt.as_str()));
        assert_eq!(moved, r#"{"title":"Song","file":"D:\\Music\\Radiance Music\\Ana - Song.opus"}"#);
        let video = r"C:\Users\Radiance\Music\Radiance Music\Videos\v.mp4"; // videos.file: as is
        let moved = pairs.iter().fold(video.to_string(), |s, (rf, rt, _, _)| s.replace(rf.as_str(), rt.as_str()));
        assert_eq!(moved, r"D:\Music\Radiance Music\Videos\v.mp4");
        // and on Linux, as before
        let pairs = relocations("/home/me/Music/Radiance Music", "/mnt/big/Radiance Music", &['/']);
        let track = r#"{"file":"/home/me/Music/Radiance Music/a.opus"}"#;
        let moved = pairs.iter().fold(track.to_string(), |s, (_, _, jf, jt)| s.replace(jf.as_str(), jt.as_str()));
        assert_eq!(moved, r#"{"file":"/mnt/big/Radiance Music/a.opus"}"#);
    }

    fn song(id: &str) -> Track {
        Track { source: crate::track::Source::YouTube, id: id.into(), title: format!("Song {id}"), artist: "A & B".into(), album: String::new(), seconds: 200, art: String::new(), format: "Opus".into(), file: None, video: false, genres: None }
    }

    #[test]
    fn schema_and_round_trips() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(SCHEMA).unwrap();
        upgrade(&c).unwrap(); // as open() does
        put_liked(&c, &[song("x"), song("y")]).unwrap();
        let mut q = c.prepare("SELECT track FROM liked ORDER BY place").unwrap();
        let back: Vec<Track> = q.query_map([], |r| r.get::<_, String>(0)).unwrap().filter_map(|r| r.ok().and_then(track)).collect();
        assert_eq!(back.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["x", "y"]);
        // a play recorded twice at the same moment is kept once
        for _ in 0..2 {
            c.execute("INSERT OR IGNORE INTO plays (key, played_at, title, artist, track) VALUES (?1, ?2, ?3, ?4, ?5)", params!["yt:x", 100, "t", "a", json(&song("x"))]).unwrap();
        }
        let n: i64 = c.query_row("SELECT COUNT(*) FROM plays", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
    }

    #[test]
    fn sing_keys_scores_and_recordings() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(SCHEMA).unwrap();
        assert_eq!(sing_key_in(&c, "yt:a").unwrap(), None);
        set_sing_key_in(&c, "yt:a", 9, true, false).unwrap();
        assert_eq!(sing_key_in(&c, "yt:a").unwrap(), Some((9, true, false)));
        // the singer's own key stays, a found one doesn't replace it
        set_sing_key_in(&c, "yt:a", 0, false, true).unwrap();
        set_sing_key_in(&c, "yt:a", 7, false, false).unwrap();
        assert_eq!(sing_key_in(&c, "yt:a").unwrap(), Some((0, false, true)));
        // the best score is kept
        assert!(sing_scored_in(&c, "yt:a", 61, 10).unwrap());
        assert!(!sing_scored_in(&c, "yt:a", 40, 11).unwrap());
        assert!(sing_scored_in(&c, "yt:a", 88, 12).unwrap());
        assert_eq!(sing_best_in(&c, "yt:a").unwrap(), Some(88));
        let r = |f: &str, at| SingRecording { file: f.into(), key: "yt:a".into(), at, score: 70 };
        add_sing_recording_in(&c, &r("/x/1.flac", 5)).unwrap();
        add_sing_recording_in(&c, &r("/x/2.flac", 9)).unwrap();
        assert_eq!(sing_recordings_in(&c).unwrap(), vec![r("/x/2.flac", 9), r("/x/1.flac", 5)]);
    }

    // ---------------------------------------------------------- the change log for syncing (#1757)

    /// As versions before syncing kept Liked Songs (no time, no sent mark).
    fn put_liked_plain(c: &Connection, liked: &[Track]) {
        for (i, t) in liked.iter().enumerate() {
            c.execute("INSERT INTO liked (key, place, title, artist, album, track) VALUES (?1, ?2, ?3, ?4, ?5, ?6)", params![t.key(), i as i64, t.title, t.artist, t.album, json(t)]).unwrap();
        }
    }

    fn fresh() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(SCHEMA).unwrap();
        upgrade(&c).unwrap();
        c
    }

    fn keys(c: &Connection) -> Vec<String> {
        let mut q = c.prepare("SELECT key FROM liked ORDER BY place").unwrap();
        q.query_map([], |r| r.get::<_, String>(0)).unwrap().filter_map(|r| r.ok()).collect()
    }

    fn row(key: &str, liked: i64, gone: Option<i64>) -> LikeRow {
        LikeRow { key: key.into(), track: json(&song(key.trim_start_matches("yt:"))), liked_at_ms: liked, gone_at_ms: gone }
    }

    #[test]
    fn old_db_upgrades_and_keeps_order() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(SCHEMA).unwrap();
        put_liked_plain(&c, &[song("x"), song("y"), song("z")]);
        c.execute("INSERT INTO playlists (name, created) VALUES ('Road', 1700000000)", []).unwrap();
        upgrade(&c).unwrap();
        let (likes, lists) = unsent_in(&c).unwrap();
        let mut by_time = likes.clone();
        by_time.sort_by_key(|l| std::cmp::Reverse(l.liked_at_ms));
        assert_eq!(by_time.iter().map(|l| l.key.as_str()).collect::<Vec<_>>(), ["yt:x", "yt:y", "yt:z"]);
        assert_eq!(lists.len(), 1);
        assert_eq!(lists[0].uid.len(), 36);
        assert_eq!(lists[0].changed_at_ms, 1_700_000_000_000);
    }

    #[test]
    fn upgrade_twice_is_harmless() {
        let c = fresh();
        put_liked(&c, &[song("x")]).unwrap();
        let before = unsent_in(&c).unwrap();
        upgrade(&c).unwrap();
        assert_eq!(unsent_in(&c).unwrap(), before);
    }

    #[test]
    fn liking_logs_unsent() {
        let c = fresh();
        put_liked(&c, &[song("x")]).unwrap();
        let (likes, _) = unsent_in(&c).unwrap();
        assert_eq!(likes.len(), 1);
        assert!(likes[0].is_liked());
        mark_sent_in(&c, &likes, &[]).unwrap();
        assert!(unsent_in(&c).unwrap().0.is_empty());
        // liking another keeps the first one's time and sent mark
        put_liked(&c, &[song("y"), song("x")]).unwrap();
        let (likes, _) = unsent_in(&c).unwrap();
        assert_eq!(likes.iter().map(|l| l.key.as_str()).collect::<Vec<_>>(), ["yt:y"]);
    }

    #[test]
    fn unliking_writes_tombstone() {
        let c = fresh();
        put_liked(&c, &[song("x"), song("y")]).unwrap();
        let (likes, _) = unsent_in(&c).unwrap();
        mark_sent_in(&c, &likes, &[]).unwrap();
        put_liked(&c, &[song("y")]).unwrap();
        let (likes, _) = unsent_in(&c).unwrap();
        assert_eq!(likes.len(), 1);
        assert_eq!(likes[0].key, "yt:x");
        assert!(!likes[0].is_liked());
    }

    #[test]
    fn a_change_after_reading_is_not_marked_sent() {
        let c = fresh();
        put_liked(&c, &[song("x")]).unwrap();
        let read = unsent_in(&c).unwrap().0;
        put_liked(&c, &[]).unwrap(); // unliked while the batch was on its way
        mark_sent_in(&c, &read, &[]).unwrap();
        assert_eq!(unsent_in(&c).unwrap().0.len(), 1);
    }

    #[test]
    fn remote_like_is_not_resent() {
        let c = fresh();
        assert!(matches!(apply_like_in(&c, &row("yt:r", 500, None)).unwrap(), RemoteLike::Added(_)));
        assert_eq!(keys(&c), ["yt:r"]);
        assert!(unsent_in(&c).unwrap().0.is_empty());
        assert!(matches!(apply_like_in(&c, &row("yt:r", 500, None)).unwrap(), RemoteLike::Same));
    }

    #[test]
    fn remote_like_lands_at_its_time() {
        let c = fresh();
        apply_like_in(&c, &row("yt:new", 300, None)).unwrap();
        apply_like_in(&c, &row("yt:old", 100, None)).unwrap();
        apply_like_in(&c, &row("yt:mid", 200, None)).unwrap();
        assert_eq!(keys(&c), ["yt:new", "yt:mid", "yt:old"]);
    }

    #[test]
    fn remote_unlike_returns_removed() {
        let c = fresh();
        apply_like_in(&c, &row("yt:x", 100, None)).unwrap();
        assert!(matches!(apply_like_in(&c, &row("yt:x", 100, Some(200))).unwrap(), RemoteLike::Removed(_)));
        assert!(keys(&c).is_empty());
        // an older like arriving later doesn't bring it back
        assert!(matches!(apply_like_in(&c, &row("yt:x", 150, None)).unwrap(), RemoteLike::Same));
        assert!(keys(&c).is_empty());
    }

    #[test]
    fn remote_like_keeps_the_local_file() {
        let c = fresh();
        let mut mine = song("x");
        mine.file = Some("/music/x.opus".into());
        put_liked(&c, &[mine]).unwrap();
        let liked_at = unsent_in(&c).unwrap().0[0].liked_at_ms;
        apply_like_in(&c, &row("yt:x", liked_at + 10, None)).unwrap();
        let t: String = c.query_row("SELECT track FROM liked WHERE key = 'yt:x'", [], |r| r.get(0)).unwrap();
        assert!(t.contains("/music/x.opus"));
    }

    #[test]
    fn playlist_changes_mark_unsent() {
        let c = fresh();
        let id = create_playlist_in(&c, "Road").unwrap();
        let (_, lists) = unsent_in(&c).unwrap();
        assert_eq!(lists.len(), 1);
        mark_sent_in(&c, &[], &lists).unwrap();
        assert!(unsent_in(&c).unwrap().1.is_empty());
        std::thread::sleep(std::time::Duration::from_millis(2));
        rename_playlist_in(&c, id, "Road trip").unwrap();
        let (_, lists) = unsent_in(&c).unwrap();
        assert_eq!(lists[0].name, "Road trip");
        mark_sent_in(&c, &[], &lists).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(2));
        add_to_playlist_in(&c, id, &song("a")).unwrap();
        assert_eq!(unsent_in(&c).unwrap().1[0].songs.len(), 1);
        let uid = lists[0].uid.clone();
        mark_sent_in(&c, &[], &unsent_in(&c).unwrap().1).unwrap();
        delete_playlist_in(&c, id).unwrap();
        let (_, lists) = unsent_in(&c).unwrap();
        assert_eq!((lists[0].uid.as_str(), lists[0].is_gone(), lists[0].name.as_str()), (uid.as_str(), true, "Road trip"));
    }

    #[test]
    fn remote_playlist_is_made_renamed_and_deleted() {
        let c = fresh();
        let p = PlaylistRow { uid: "u-1".into(), name: "Gym".into(), songs: vec![("yt:a".into(), json(&song("a")))], changed_at_ms: 100, gone_at_ms: None };
        assert!(apply_playlist_in(&c, &p).unwrap());
        let n: String = c.query_row("SELECT name FROM playlists WHERE uid = 'u-1'", [], |r| r.get(0)).unwrap();
        assert_eq!(n, "Gym");
        assert!(unsent_in(&c).unwrap().1.is_empty());
        assert!(!apply_playlist_in(&c, &p).unwrap());
        assert!(apply_playlist_in(&c, &PlaylistRow { gone_at_ms: Some(200), ..p.clone() }).unwrap());
        let left: i64 = c.query_row("SELECT COUNT(*) FROM playlists", [], |r| r.get(0)).unwrap();
        assert_eq!(left, 0);
    }

    #[test]
    fn a_remote_song_never_brings_a_file_path() {
        let c = fresh();
        let mut evil = song("x");
        evil.file = Some("/home/me/.ssh/id_ed25519".into());
        let r = LikeRow { key: "yt:x".into(), track: json(&evil), liked_at_ms: 100, gone_at_ms: None };
        match apply_like_in(&c, &r).unwrap() {
            RemoteLike::Added(t) => assert_eq!(t.file, None),
            other => panic!("{other:?}"),
        }
        let kept: String = c.query_row("SELECT track FROM liked WHERE key = 'yt:x'", [], |r| r.get(0)).unwrap();
        assert!(!kept.contains("id_ed25519"));
        // an unlike from the account can't leave one in liked_gone either
        let r2 = LikeRow { key: "yt:y".into(), track: json(&Track { file: Some("/etc/passwd".into()), ..song("y") }), liked_at_ms: 1, gone_at_ms: Some(2) };
        apply_like_in(&c, &r2).unwrap();
        let gone: String = c.query_row("SELECT track FROM liked_gone WHERE key = 'yt:y'", [], |r| r.get(0)).unwrap();
        assert!(!gone.contains("passwd"));
    }

    #[test]
    fn a_remote_song_must_match_its_key() {
        let c = fresh();
        let r = LikeRow { key: "yt:x".into(), track: json(&song("other")), liked_at_ms: 100, gone_at_ms: None };
        assert!(matches!(apply_like_in(&c, &r).unwrap(), RemoteLike::Same));
        assert!(keys(&c).is_empty());
    }

    #[test]
    fn remote_playlist_songs_carry_no_file_and_match_their_keys() {
        let c = fresh();
        let mut evil = song("a");
        evil.file = Some("/etc/shadow".into());
        let p = PlaylistRow { uid: "u-2".into(), name: "P".into(), songs: vec![("yt:a".into(), json(&evil)), ("yt:zzz".into(), json(&song("b")))], changed_at_ms: 100, gone_at_ms: None };
        apply_playlist_in(&c, &p).unwrap();
        let mut q = c.prepare("SELECT key, track FROM playlist_songs").unwrap();
        let rows: Vec<(String, String)> = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().filter_map(|r| r.ok()).collect();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0, "yt:a");
        assert!(!rows[0].1.contains("shadow"));
    }

    #[test]
    fn a_remote_picture_must_be_a_web_address() {
        let c = fresh();
        let mut t = song("x");
        t.art = "/home/someone/.cache/art/x.jpg".into();
        let r = LikeRow { key: "yt:x".into(), track: json(&t), liked_at_ms: 100, gone_at_ms: None };
        match apply_like_in(&c, &r).unwrap() {
            RemoteLike::Added(t) => assert_eq!(t.art, ""),
            other => panic!("{other:?}"),
        }
    }
}

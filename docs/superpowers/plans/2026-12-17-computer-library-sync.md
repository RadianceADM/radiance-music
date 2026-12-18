# Computer app: Liked Songs and playlists synced through your account — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The Linux/Windows app (and the Windows beta through `ffi`) keeps Liked Songs and playlists in step with the account's library on admin.radianceph.com.

**Architecture:** The local DB records every like/unlike/playlist change with a time and a "sent" mark (diffed inside `db::set_liked` and the playlist functions, so every caller is covered). A pure merge in `core` decides each row. `engine/src/sync.rs` pushes unsent rows, pulls rows after the last `rev`, applies them through the same paths a local change uses, on a background thread.

**Tech Stack:** Rust (engine, core, GTK4/libadwaita app, `ffi` for WinUI), rusqlite, ureq (IPv4-only agent already in `feedback.rs`). Builds/tests on ribs02 (`ribs` skill).

**Repo:** `RadianceADM/radiance-music`, branch `feat/library-sync` from `origin/main`. Board #1757. Needs the admin API (plan `2026-12-17-music-library-api.md`) live, or a local admin copy for the end-to-end test.

**Spec:** `docs/superpowers/specs/2026-12-17-account-sync-design.md`.

## Global Constraints

- Run `graphify query "<question>"` before grepping (repo CLAUDE.md); `nice -n 19 graphify update .` after code changes.
- Never delete a liked song because a row is missing; only an explicit unlike (local or synced) removes it.
- Signing in merges (union), signing out keeps local lists. No token in logs or Report a Problem.
- Times sent are server time: device ms + offset learned from the last response's `Date` header.
- Push debounced 2 s after a change; sync on start, on back-online, every 5 min while open, and on "Sync now".
- Copy in English and Filipino (FILIPINO_BLUEPRINT.md); every button has a leading icon.
- FEATURES.md row added: "Account: Liked Songs and playlists on every device".

## Review Focus

1. First sign-in on a computer with 500 likes and an account that already has 300 (overlapping) → union, order by `liked_at` (Task 4 test).
2. Offline for a day with changes on both sides → after reconnect both sides match (Task 4 e2e).
3. A synced unlike of the song playing now → it keeps playing, leaves Liked Songs, file to the Trash after it ends (Task 3).
4. Server answers 401 (token revoked elsewhere) → shows signed out, keeps local lists, stops syncing (Task 4).
5. Server answers 413 → message shown once in the Account row, nothing lost locally (Task 4).

---

### Task 1: Pure merge rules in core

**Files:** Create `core/src/library_sync.rs` (+ `pub mod` in `core/src/lib.rs`); tests in the same file.

**Interfaces (produces):**
```rust
pub struct LikeRow { pub key: String, pub track: String /* Track JSON */, pub liked_at_ms: i64, pub gone_at_ms: Option<i64> }
pub struct PlaylistRow { pub uid: String, pub name: String, pub songs: Vec<(String, String)> /* (key, track JSON) */, pub changed_at_ms: i64, pub gone_at_ms: Option<i64> }
impl LikeRow { pub fn is_liked(&self) -> bool }          // gone_at None or liked_at > gone_at
pub fn merge_like(local: Option<&LikeRow>, remote: &LikeRow) -> LikeRow      // max of each time, track from the newer like
pub fn merge_playlist(local: Option<&PlaylistRow>, remote: &PlaylistRow) -> PlaylistRow // newer changed_at wins whole row; gone_at = max
pub fn backfill_times(count: usize, now_ms: i64) -> Vec<i64>  // place i → now_ms - i (newest first kept)
```

- [ ] **Step 1: Failing tests:** `relike_beats_older_unlike`, `older_like_loses_to_newer_unlike`, `same_row_twice_is_unchanged`, `older_playlist_edit_loses`, `backfill_keeps_order` (`backfill_times(3, 1000) == [1000, 999, 998]`).
- [ ] **Step 2:** `cargo test -p radiance-core library_sync` on ribs02 → FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** → PASS.
- [ ] **Step 5: Commit** `core: library sync merge rules`.

### Task 2: Local change log in the DB

**Files:** Modify `engine/src/db.rs` (schema + `put_liked`, playlist functions 286–347); test in `engine/src/db.rs` tests module (temp dir DB).

**Interfaces (produces):**
- Schema, added by an idempotent `upgrade(c)` called from `open()` after `SCHEMA` (check `PRAGMA table_info` before each `ALTER`): `liked.liked_at INTEGER`, new `liked_gone (key TEXT PRIMARY KEY, track TEXT NOT NULL, gone_at INTEGER NOT NULL)`, `liked.sent INTEGER NOT NULL DEFAULT 0`, `liked_gone.sent …`; `playlists.uid TEXT`, `playlists.changed_at INTEGER`, `playlists.sent INTEGER DEFAULT 0`, new `playlists_gone (uid TEXT PRIMARY KEY, gone_at INTEGER NOT NULL, sent INTEGER DEFAULT 0)`; `meta` rows `sync_rev`, `sync_offset_ms`. Backfill: existing likes get `backfill_times`, playlists get UUID v4 (from getrandom, already a dependency) + `changed_at = created*1000`.
- `put_liked` diffs old vs new keys: new key → `liked_at = now_ms`, remove from `liked_gone`; dropped key → row into `liked_gone(gone_at=now_ms)`; both `sent=0`. Order of `liked` still by `place`, but `place` is rewritten from `liked_at` desc.
- Every playlist function sets `changed_at = now_ms, sent = 0`; `delete_playlist` writes `playlists_gone`.
- `pub fn unsent() -> (Vec<LikeRow>, Vec<PlaylistRow>)`, `pub fn mark_sent(likes: &[String], playlists: &[String])`, `pub fn apply_remote_like(r: &LikeRow) -> RemoteLike` (`enum RemoteLike { Added(Track), Removed(Track), Same }`, writes without marking unsent), `pub fn apply_remote_playlist(r: &PlaylistRow)`, `pub fn sync_rev() -> i64`, `pub fn set_sync_rev(i64)`, `pub fn sync_offset_ms() -> i64`, `pub fn set_sync_offset_ms(i64)`.

- [ ] **Step 1: Failing tests:** `old_db_upgrades_and_keeps_order`, `liking_logs_unsent`, `unliking_writes_tombstone`, `remote_like_is_not_resent`, `remote_unlike_returns_removed`, `playlist_rename_marks_unsent`, `upgrade_twice_is_harmless`.
- [ ] **Step 2–4:** run `cargo test -p radiance-engine db::` FAIL → implement → PASS.
- [ ] **Step 5: Commit** `engine: Liked Songs and playlists remember each change for syncing`.

### Task 3: Sync worker

**Files:** Create `engine/src/sync.rs`; modify `engine/src/lib.rs`, `engine/src/controller.rs` (start the worker; a remote Added goes into the existing "liked not saved yet" save path; Removed goes through the same Trash path as `liking::toggle`'s `Unliked`, deferred while it's the song playing); test `engine/tests/sync_e2e.rs` against a tiny in-test HTTP server (std `TcpListener`) that implements the two routes in memory.

**Interfaces (produces):**
```rust
pub enum SyncState { SignedOut, Waiting /* offline */, Syncing, Synced { at_ms: i64 }, Problem(String) }
pub fn state() -> SyncState
pub fn changed()                 // called by db after a local change: arms the 2 s debounce
pub fn sync_now()                // UI button
pub fn start(on_remote: Box<dyn Fn(RemoteLike) + Send>)   // controller passes its handler
fn round(base: &str, token: &str) -> Result<(), Failure>  // POST unsent (≤ 1 MB per POST, split if bigger) → GET since rev, following `next` pages until null → apply → set rev/offset
// A song's track JSON over 2 KB is trimmed (art URL, genres dropped first) before sending; the admin refuses > 2 KB.
```
A server's song (`rms:` key) is sent with `"server": {"id", "name"}` added to its track JSON (from `servers::Joined`); a pulled `rms:` song whose server isn't joined here shows "On NAME's server", greyed, and plays only if rule 1's title/artist lookup finds it (test `unjoined_server_song_is_kept_greyed`).
Base URL = `feedback::base()`; token = `feedback::signed_in()`. 401 → `feedback::forget()`, state `SignedOut`. 413 → `Problem(message)`.

- [ ] **Step 1: Failing tests:** `two_devices_end_up_equal` (two temp DBs, likes/unlikes/playlist edits on each, offline interleaving, then rounds → same `liked()` order and same playlists), `first_sign_in_is_union`, `revoked_token_signs_out_keeps_lists`, `too_big_keeps_local`.
- [ ] **Step 2–4:** `cargo test -p radiance-engine --test sync_e2e` FAIL → implement → PASS.
- [ ] **Step 5: Commit** `engine: sync Liked Songs and playlists with your account`.

### Task 4: Account row in the GTK app

**Files:** Create `src/ui/account.rs` (an `adw::PreferencesDialog` "Account", same pattern as `src/ui/splitting.rs:9`); modify `core/src/menu.rs` (menu item "Account", icon `avatar-default-symbolic`), `src/ui.rs` sidebar footer (name + sync line), `src/ui/feedback.rs` (reuse its sign-in; ratings use the same token).

States and copy: signed out → "Sign in to keep your Liked Songs and playlists on every device" + **Sign in with Google**; signed in → name, email, "Synced 2 min ago" / "Waiting for internet" / problem text, **Sync now**, **Sign out**. Filipino copy beside it.

- [ ] **Step 1:** Screenshot test the way the repo's `RADIANCE_SHOT` shots work: signed out, signed in synced, waiting, problem — at laptop and small-window sizes.
- [ ] **Step 2:** Implement; run shots on ribs02; look at them.
- [ ] **Step 3: Commit** `app: Account in the menu: sign in, sync now, sign out`.

### Task 5: Windows beta through ffi

**Files:** Modify `ffi/src/lib.rs` (expose `sync_state() -> SyncStateView`, `sync_now()`, sign-in reuses `sign_in_url`), `windows/RadianceMusic.Windows/Pages/SettingsPage.xaml(.cs)` (an Account section, same states and copy), FEATURES.md column.

- [ ] **Step 1:** ffi unit test `sync_state_view_maps_every_state`.
- [ ] **Step 2:** Build in the ribs02 Windows VM (`/srv/data/winvm/vm.sh`), screenshot the Settings page; stop the VM.
- [ ] **Step 3: Commit** `beta: Account on the Settings page`.

### Finish

- [ ] FEATURES.md row + CHANGELOG entry; regular PR (never draft); Board #1757 comment.
- [ ] Device check: like on Linux (laptop) → shows in the Windows app on ribs03 (GUI rules) within a minute; screenshots.
- [ ] Release only by the `app-release` skill's dialog.
- [ ] Android and iPhone: each their own card + session (the sessions write their own plans from the same spec; the phone also gains Playlists). Create those cards on boards 9 and 12, related to #1757.

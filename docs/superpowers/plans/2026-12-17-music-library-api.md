# Radiance Music library sync API (admin) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A signed-in Radiance Music user's Liked Songs and playlists are kept on admin.radianceph.com and handed to each of their devices, merged by last change wins.

**Architecture:** Two new tables keyed by `music_user_id`; one action applies a device's batch (one transaction, per-user `rev` counter); one query action returns rows changed after a `rev`. Routes sit behind the existing `auth:music` token guard, not behind the ratings switch.

**Tech Stack:** Laravel (radianceph `admin/`), MySQL in production / SQLite in tests, Pest. Builds and tests on ribs02 only (`ribs` skill).

**Repo:** `Radiance-Philippines/radianceph`, folder `admin/`. Branch from `origin/main`: `feat/music-library-sync`. Board card #1757.

**Spec:** `radiance-music` repo, `docs/superpowers/specs/2026-12-17-account-sync-design.md` (branch `design/accounts-sync-karaoke`).

## Global Constraints

- Code shape: `~/Github/blueprints/ENGINEERING_BLUEPRINT.md` (request → DTO → action → event; `final`, `__invoke`, `declare(strict_types=1)`).
- Limits: 20 000 likes, 500 playlists, 5 000 songs a playlist, 1 MB a request → 413 `{error:"too_big", message}`.
- `song_key` ≤ 80 chars; `track` JSON ≤ 8 KB; playlist `uid` = UUID; playlist `name` ≤ 100 chars after trimming.
- Change times are ms since epoch (server time); the server clamps any time to ≤ its now + 60 000 ms.
- Never cached (`NoStore`), own throttle `music-library` (60/min per person).
- Sign-in, `me`, sign-out and the library routes are **not** behind `MusicFeedbackOn`; only `POST api/music/feedback` stays behind it.
- Deploy only through the site-deploy path, after a dialog (owner rules).

## Review Focus

1. A device resends the same batch after a timeout → nothing changes, `rev` doesn't move (test in Task 2).
2. Like and unlike of the same song arrive in the wrong order → the later time wins whatever order they came (Task 2).
3. Another user's token never sees or changes this user's rows (Task 3).
4. A device with a clock years ahead → its times are clamped, it can't lock a row forever (Task 2).
5. Account deletion or ban → the library rows go / can't be read (Task 3).

---

### Task 1: Tables and models

**Files:**
- Create: `admin/database/migrations/2026_12_17_000100_music_library.php`
- Create: `admin/app/Models/MusicLike.php`, `admin/app/Models/MusicPlaylist.php`
- Modify: `admin/app/Models/MusicUser.php` (relations `likes()`, `playlists()`; column `library_rev`)
- Test: `admin/tests/Feature/Music/MusicLibraryModelTest.php`

**Interfaces:**
- Produces: tables `music_likes` (`id`, `music_user_id` FK cascade, `song_key` string 80, `track` json, `liked_at_ms` bigint, `gone_at_ms` bigint null, `rev` bigint, timestamps; unique (`music_user_id`,`song_key`), index (`music_user_id`,`rev`)); `music_playlists` (`id`, `music_user_id` FK cascade, `uid` uuid, `name` string 100, `songs` json, `changed_at_ms` bigint, `gone_at_ms` bigint null, `rev` bigint, timestamps; unique (`music_user_id`,`uid`), index (`music_user_id`,`rev`)); `music_users.library_rev` bigint default 0.
- `MusicLike::isLiked(): bool` = `gone_at_ms === null || liked_at_ms > gone_at_ms`.

- [ ] **Step 1: Write the failing test** `it('deletes a user’s library with the user')`: create user, one like, one playlist; delete user; assert both tables empty. And `it('knows a re-like beats an older unlike')`: `liked_at_ms=200, gone_at_ms=100` → `isLiked()` true; `liked_at_ms=100, gone_at_ms=200` → false.
- [ ] **Step 2: Run on ribs02** `php artisan test --filter=MusicLibraryModelTest` → FAIL (no table).
- [ ] **Step 3: Write the migration and models** (casts: `track`/`songs` → array).
- [ ] **Step 4: Run again** → PASS.
- [ ] **Step 5: Commit** `feat(music): library tables for Liked Songs and playlists`.

### Task 2: Apply a device's changes (action)

**Files:**
- Create: `admin/app/DTOs/Music/LibraryChangesDTO.php`, `admin/app/Actions/Music/ApplyLibraryChanges.php`, `admin/app/Events/Music/LibraryChanged.php`
- Test: `admin/tests/Feature/Music/ApplyLibraryChangesTest.php`

**Interfaces:**
- `LibraryChangesDTO(int $userId, int $nowMs, array $likes, array $playlists)`; `@param list<array{key:string, track:array, liked_at_ms:int, gone_at_ms:?int}> $likes`, `@param list<array{uid:string, name:string, songs:list<array{key:string, track:array}>, changed_at_ms:int, gone_at_ms:?int}> $playlists`; `fromRequest(Request $r, MusicUser $u): self` validates the shapes and limits above.
- `ApplyLibraryChanges::__invoke(LibraryChangesDTO $d): int` returns the user's new `library_rev`.
- `LibraryChanged(int $userId, int $rev)` dispatched after commit only when `rev` moved (for a later live push; no listener now).

Merge rule (the part the signature doesn't decide):
```
like row:   stored.liked_at = max(stored.liked_at, in.liked_at)
            stored.gone_at  = max(stored.gone_at,  in.gone_at)   (null = -inf)
            track replaced only when in.liked_at > old stored.liked_at
playlist:   whole row replaced when in.changed_at > stored.changed_at;
            gone_at = max(stored.gone_at, in.gone_at)
every time first clamped to ≤ nowMs + 60000
a row whose stored values didn't change keeps its rev; changed rows take ++library_rev (one transaction, user row locked)
```

- [ ] **Step 1: Write failing tests:**
  - `it('stores new likes and moves rev')` → 2 likes in, returns 1, both rows `rev=1`.
  - `it('changes nothing on the same batch again')` → apply twice, second returns same rev, `updated_at` unchanged.
  - `it('lets the later time win whatever order they arrive')` → unlike@300 then like@200 → `isLiked()` false; like@400 → true.
  - `it('clamps a clock far ahead')` → `liked_at_ms = now + 10 years` stored as `now + 60000`.
  - `it('replaces a playlist only with a newer change')` → `changed_at` 100 then 50 → name from 100 kept.
  - `it('refuses more than 20000 likes')` → `ValidationException` from `fromRequest` mapped to 413 in Task 3.
- [ ] **Step 2: Run** `php artisan test --filter=ApplyLibraryChangesTest` → FAIL.
- [ ] **Step 3: Implement DTO, action, event.**
- [ ] **Step 4: Run** → PASS.
- [ ] **Step 5: Commit** `feat(music): apply a device's library changes (last change wins)`.

### Task 3: Routes, controller, gate change

**Files:**
- Create: `admin/app/Http/Controllers/Api/MusicLibraryController.php`, `admin/app/Actions/Music/LibrarySince.php`
- Modify: `admin/routes/api.php:80-95` (new group; move `MusicFeedbackOn` off `token`, `google`, `me`), `admin/app/Providers/AppServiceProvider.php:~265` (`music-library` limiter), `admin/routes/music.php` (the `/music/sign-in` browser page must not be behind the ratings switch either: check and move if it is)
- Modify: `admin/tests/Feature/Music/MusicFeedbackSwitchTest.php` (sign-in/me now 200 with ratings off; feedback still 503)
- Test: `admin/tests/Feature/Music/MusicLibraryApiTest.php`

**Interfaces:**
- `GET api/music/library?since=<int ≥0>` → `200 {rev:int, likes:[{key,track,liked_at_ms,gone_at_ms}], playlists:[{uid,name,songs,changed_at_ms,gone_at_ms}]}` (rows with `rev > since`, ordered by rev).
- `POST api/music/library` body `{likes:[…], playlists:[…]}` → `200 {rev, likes:[…stored rows sent…], playlists:[…]}`; 413 `{error:"too_big", message:"Your library is bigger than Radiance Music keeps (20 000 liked songs, 500 playlists, 5 000 songs a playlist)."}`; 401 without token.
- `LibrarySince::__invoke(int $userId, int $since): array` (the GET body).

- [ ] **Step 1: Write failing tests** (use `musicSignedIn()` from `MusicFeedbackApiTest.php`; move it to `tests/Pest.php` helpers if Pest can't share it):
  - `it('gives everything from since=0 and nothing after the last rev')`.
  - `it('never shows another person’s library')` → user B's GET has none of A's rows; B's POST with A's song keys creates B's own rows.
  - `it('answers 401 without a token')`, `it('answers 413 for a body over 1 MB')`.
  - `it('keeps working when ratings are switched off')` → `MusicFeedbackOn` off: library GET/POST 200, `me` 200, feedback 503.
  - `it('refuses a banned user’s token')` → `Bans` set for `music_user:<id>` → 401.
- [ ] **Step 2: Run** → FAIL.
- [ ] **Step 3: Implement controller (thin: DTO → action → JSON), routes, limiter, gate move.**
- [ ] **Step 4: Run whole Music suite** `php artisan test tests/Feature/Music` → PASS; then the full suite → PASS (no other test broken by the gate move).
- [ ] **Step 5: Commit** `feat(music): GET/POST api/music/library; sign-in no longer behind the ratings switch`. Update `docs/IAM.md §1.6` (Music users now also keep a library) and `infra` ROUTES list in blueprints is the owner's: note it in the PR body only.

### Task 4: iPhone sign-in callback (only if the iPhone plan picks the browser flow)

**Files:** Modify the `/music/sign-in` page controller (`routes/music.php` handler) to accept `redirect_uri=radiancemusic://signed-in` besides loopback `http://127.0.0.1:<port>/…`; test in `MusicSignInTest.php`: `it('hands the code to the app’s own address')`, `it('refuses any other custom address')`.
Skip this task if the iPhone session chooses Google Sign-In; say so on card #1757.

### Finish

- [ ] Regular PR (never draft) to `main` with the stage ladder; Board #1757 comment with the PR link.
- [ ] Deploy: one batched dialog to the owner (merge + site-deploy). Nothing goes live without it.
- [ ] After deploy: `curl` the live `GET api/music/library` with a test account's token → 200.

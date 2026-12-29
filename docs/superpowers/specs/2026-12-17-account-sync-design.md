# Your Radiance account keeps Liked Songs and playlists on every device

Owner, 2026-12-17: "gumawa ng accounts and save playlist para pag lumilipat ng device makukuha paren ang list
ng liked songs." Dialog the same day: **Radiance ID** (one login for every Radiance app, lists kept on our own
server, no new monthly cost), on every app.

## Why

Liked Songs and playlists live only in each device's own database (`engine/src/db.rs` on the computer,
the phone's and iPhone's own stores). A new computer, a reinstalled phone or a second device starts empty.
Success: sign in on a new device and, within a minute online, the same Liked Songs (same order) and the same
playlists are there, and they keep matching as you like, unlike and edit on any device.

## What exists today (found 2026-12-17)

- **Accounts already exist.** The admin (`radianceph` repo, `admin/`, admin.radianceph.com) has Radiance Music
  users: `music_users` (Google, keyed by Google's `sub`) and `music_tokens` (one opaque token per device, never
  expires), copied into Radiance ID's one store (IAM.md §1.6, §4.7). API: `POST api/music/token` (computer:
  one-time code from its loopback + PKCE), `POST api/music/google` (phone: Credential Manager ID token),
  `GET api/music/me`, `DELETE api/music/token`. Used today only for the ratings (Feedback).
- **Sign-in in the apps:** computer `engine/src/feedback.rs` (browser → `/music/sign-in` → loopback); phone
  `feedback/Feedback.kt` (Google Credential Manager); **iPhone: none**.
- **Gate to remove for sync:** these routes sit behind `MusicFeedbackOn` (ratings switched off → 503). Sync must
  work whatever the ratings switch says.
- **Song identity is already shared:** `Track::key()` = `ia:<id>`, `yt:<id>`, `rms:<16 hex of sha256(address)>`,
  the same on the computer (`core/src/track.rs`) and phone (`model/Track.kt`).
- **Playlists:** computer has them (`playlists`, `playlist_songs` tables); **phone and iPhone have none**
  (FEATURES.md row "Playlists": ❌ phone).

## Goals

1. One account per person across Linux, Windows, Windows beta, Android, iPhone: the existing Radiance Music
   account (Radiance ID store), Google sign-in as today.
2. Liked Songs synced: likes, unlikes and their order (newest first).
3. Playlists synced: make, rename, delete, add/remove/reorder songs.
4. Works offline: changes wait and go up when back online (the app's existing "Offline sign, retry" pattern).
5. Signing in on a device that already has likes **merges**, never replaces.
6. A song liked on another device is then saved/split here by the existing "liked songs not saved yet" path.

## Non-goals (now)

- Syncing the song files, splits, lyrics edits, history, settings or play position.
- Email/password or passkey sign-in for Music (Radiance ID's full OIDC is a later, separate step).
- Sharing playlists with other people.

## Anti-goals (a failure even if it "works")

- A liked song disappears that nobody unliked. Never delete on a missing row; only an explicit unlike does.
- A device's lists are wiped by signing in, signing out or a server error.
- The sync slows the player or the app's start, or ships a token in a log or report.
- A new monthly cost.

## Approaches considered

| Approach | Trade-off | Pick |
|---|---|---|
| **A. Admin API on admin.radianceph.com** (Laravel, Hostinger shared, MySQL), behind the existing `auth:music` token | accounts, tokens, ban/sign-out already there; already paid hosting; one new table set | **picked** (owner chose Radiance ID; this is where Radiance ID's Music users live) |
| B. Each RMS server keeps its people's lists | only people invited to a server get sync | rejected in the dialog |
| C. Cloud KV (Firebase, Supabase) | fast to build, but a monthly cost and accounts outside Radiance ID | against the owner's cost rule |

## Design

### Server (radianceph `admin/`)

Tables (names are the builder's):
- `music_likes`: `music_user_id`, `song_key` (≤ 80), `track` (JSON, ≤ 2 KB: title, artist, album, duration,
  source, id, art url: enough to show and find the song), `liked_at_ms`, `gone_at_ms` (null = liked),
  `rev`. Unique (`music_user_id`, `song_key`).
- `music_playlists`: `music_user_id`, `uid` (made on the device, UUID), `name`, `songs` (JSON list of
  `{key, track}` in order), `changed_at_ms`, `gone_at_ms`, `rev`. Unique (`music_user_id`, `uid`).
- A per-user `rev` counter: every stored change takes the next number.

API (Bearer music token, JSON, never cached, its own throttle, **not** behind `MusicFeedbackOn`):
- `GET api/music/library?since=<rev>[&page=<next>]` → like and playlist rows changed after `since` (tombstones
  included), in pages of 1 000 songs / 3 playlists with `next`; the device asks again with `page=next` until `next`
  is null, then keeps `rev`. `since=0` = everything. (Paging added after the admin review, 2026-12-17.)
- `POST api/music/library` `{likes:[…], playlists:[…]}` → applies each row by **last change wins on the
  device's change time** (`liked_at_ms`/`gone_at_ms`, `changed_at_ms`); returns the rows as stored and the new
  `rev`. Idempotent: sending the same change twice changes nothing.
- Limits: 20 000 liked songs (unliked rows don't count), 500 playlists, 5 000 songs a playlist, 1 MB a request; over that → 413 with a plain
  message the app shows.
- Signing out a device (`DELETE api/music/token`) keeps the lists. Deleting the account (and a ban) removes
  them; IAM's account deletion covers the new tables.
- Device clocks: the server clamps a change time to at most its own now + 1 min.

### Apps (same rules everywhere)

- **Account row in Settings** (and the sidebar's footer on the computer): signed out → "Sign in to keep your
  Liked Songs and playlists on every device" + Sign in (leading icon); signed in → name, email, "Synced 2 min
  ago" / "Waiting for internet", Sync now, Sign out. The ratings reuse the same sign-in (one token per device).
- **Local change log:** each like/unlike/playlist change is written to the local DB with its time and a
  "not sent" mark, then sent in a batch (debounced ~2 s, on start, on back-online, every 5 min while open).
- **Pull:** `since` = last `rev` seen; apply rows by the same last-change-wins rule as the server. A like from
  elsewhere goes into Liked Songs at its `liked_at` place and into the existing save/split queue. An unlike
  from elsewhere takes the song out the way a local unlike does (its saved files to the Trash, recoverable).
- **First sign-in on a device:** send every local like and playlist (their own times), then pull everything:
  the union. Two playlists with the same name from two devices stay two (no guessing); the user can delete one.
- **Signing out:** the local lists stay as they are; sync just stops.
- **Playlist song order:** the whole song list is one value (last change wins per playlist). Editing the same
  playlist on two devices while both are offline keeps the later edit; accepted for now, said in the guide.
- **A server's song (`rms:`) on a device not joined to that server:** shown with "On NAME's server" and
  greyed, not played from YouTube unless the same title/artist is found (rule 1 already does that lookup).
- **Phone and iPhone get Playlists** (make, rename, delete, add from a song's menu, reorder), since synced
  playlists must be seen there. Phone patterns per platform (Material 3 on Android, iOS patterns on iPhone).
- **iPhone sign-in:** the computer's browser flow through `ASWebAuthenticationSession` with a
  `radiancemusic://` callback, or Google Sign-In for iOS: the builder picks the one that works with the free
  Apple ID signing, and says which.

### Order of work (one Board card each, one session each)

1. Admin API + tables + tests (radianceph). Deploy by the site-deploy path, dialog first.
2. Computer app (engine sync + GTK account row) → Windows beta through `ffi` (its Settings page).
3. Android: sync + Playlists.
4. iPhone: sign-in + sync + Playlists.
5. FEATURES.md rows: "Account: Liked Songs and playlists on every device", "Playlists" phone/iPhone.

## Checks

- Server: Pest tests for merge rules (later change wins, tombstones, idempotent resend, clamped clocks,
  limits, other user's rows never visible), run on ribs02.
- Engine: unit tests for the local log and merge; a two-device test against a local admin copy.
- On devices: like on the computer → appears on the tablet within a minute; unlike on the tablet → gone on the
  computer; playlist made offline on the phone → appears after Wi-Fi returns; screenshots at laptop, tablet,
  phone sizes.

## Calls made after the builder check (mine, 2026-12-17; the owner can overrule)

- **Old likes get times on first sync:** the local `liked` table has only a place. A one-off local migration
  gives each existing like `liked_at_ms` = migration time − its place (ms), so newest-first order is kept;
  `set_liked`'s rewrite of the whole list becomes per-row changes. Same on the phone and iPhone.
- **Order and re-likes:** Liked Songs order = `liked_at_ms` descending on every device. A re-like takes a fresh
  time. A row's state is decided by its latest event: liked if `liked_at_ms` > `gone_at_ms`, else gone.
- **Device clocks:** each sync reads the server's `Date` and keeps the device's offset; change times are sent in
  server time (device time + offset). The server still clamps to its now + 1 min. A device whose clock is wrong
  in the past can't make an old like beat a newer unlike.
- **Local playlists get `uid` + `changed_at`** in a one-off migration (UUIDs for the existing ones).
- **Windows beta:** its sign-in already comes from the engine through `ffi` (`sign_in_url`), so sync is one Rust
  implementation; the beta adds only its Settings row.
- **The ratings switch:** sign-in, `me`, sign-out and the new library routes come out from behind
  `MusicFeedbackOn`; only sending ratings stays behind it.
- **iPhone sign-in:** if it uses a `radiancemusic://` callback, the admin card also lets `/music/sign-in` hand
  its one-time code to that address (PKCE as the computer).
- **A server's song:** the synced track JSON carries the server's id and name, so another device can say
  "On NAME's server".

## Left to the builder

Table/column names, batch sizes, retry timing, exact copy (English + Filipino), the iPhone sign-in choice.

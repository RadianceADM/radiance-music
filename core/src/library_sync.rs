//! Liked Songs and playlists kept in step with the account (radiance-music #1757): the rules that decide each
//! song's and playlist's state when two devices changed it. The later change wins, whatever order the changes
//! arrive in; the admin applies the same rules (radianceph `ApplyLibraryChanges`).
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

/// A song in Liked Songs on the account, or taken out of it. Times are ms since the epoch, server time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LikeRow {
    pub key: String,
    /// The song as the app keeps it (Track JSON).
    pub track: String,
    pub liked_at_ms: i64,
    pub gone_at_ms: Option<i64>,
}

impl LikeRow {
    /// Liked now: never unliked, or liked again after the last unlike.
    pub fn is_liked(&self) -> bool {
        self.gone_at_ms.is_none_or(|g| self.liked_at_ms > g)
    }
}

/// A playlist on the account; its id (`uid`) made on the device that made it. The name and songs change together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaylistRow {
    pub uid: String,
    pub name: String,
    /// (song key, Track JSON), in order.
    pub songs: Vec<(String, String)>,
    pub changed_at_ms: i64,
    pub gone_at_ms: Option<i64>,
}

impl PlaylistRow {
    /// Deleted, and not changed since.
    pub fn is_gone(&self) -> bool {
        self.gone_at_ms.is_some_and(|g| g >= self.changed_at_ms)
    }
}

fn later(a: Option<i64>, b: Option<i64>) -> Option<i64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    }
}

/// A song's state after `remote`: each time at its latest; the song's details from the newer like.
pub fn merge_like(local: Option<&LikeRow>, remote: &LikeRow) -> LikeRow {
    let Some(l) = local else { return remote.clone() };
    LikeRow {
        key: l.key.clone(),
        track: if remote.liked_at_ms > l.liked_at_ms { remote.track.clone() } else { l.track.clone() },
        liked_at_ms: l.liked_at_ms.max(remote.liked_at_ms),
        gone_at_ms: later(l.gone_at_ms, remote.gone_at_ms),
    }
}

/// A playlist's state after `remote`: the newer change's name and songs; deleted at the latest delete.
pub fn merge_playlist(local: Option<&PlaylistRow>, remote: &PlaylistRow) -> PlaylistRow {
    let Some(l) = local else { return remote.clone() };
    let base = if remote.changed_at_ms > l.changed_at_ms { remote } else { l };
    PlaylistRow { gone_at_ms: later(l.gone_at_ms, remote.gone_at_ms), ..base.clone() }
}

/// Times for likes kept before syncing existed, newest first: place `i` → `now_ms - i`, so their order holds.
pub fn backfill_times(count: usize, now_ms: i64) -> Vec<i64> {
    (0..count as i64).map(|i| now_ms - i).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn like(liked: i64, gone: Option<i64>, track: &str) -> LikeRow {
        LikeRow { key: "yt:a".into(), track: track.into(), liked_at_ms: liked, gone_at_ms: gone }
    }

    fn list(name: &str, changed: i64, gone: Option<i64>) -> PlaylistRow {
        PlaylistRow { uid: "u1".into(), name: name.into(), songs: vec![("yt:a".into(), "{}".into())], changed_at_ms: changed, gone_at_ms: gone }
    }

    #[test]
    fn relike_beats_older_unlike() {
        let m = merge_like(Some(&like(100, Some(200), "{}")), &like(300, None, "{}"));
        assert!(m.is_liked());
        assert_eq!((m.liked_at_ms, m.gone_at_ms), (300, Some(200)));
    }

    #[test]
    fn older_like_loses_to_newer_unlike() {
        let m = merge_like(Some(&like(100, Some(300), "{}")), &like(200, None, "{}"));
        assert!(!m.is_liked());
    }

    #[test]
    fn same_row_twice_is_unchanged() {
        let a = like(100, Some(50), "{\"title\":\"A\"}");
        assert_eq!(merge_like(Some(&a), &a), a);
        let p = list("Road", 100, None);
        assert_eq!(merge_playlist(Some(&p), &p), p);
    }

    #[test]
    fn newer_like_brings_its_track() {
        let m = merge_like(Some(&like(100, None, "old")), &like(200, None, "new"));
        assert_eq!(m.track, "new");
        let m = merge_like(Some(&like(200, None, "new")), &like(100, None, "old"));
        assert_eq!(m.track, "new");
    }

    #[test]
    fn older_playlist_edit_loses() {
        let m = merge_playlist(Some(&list("Newer", 100, None)), &list("Older", 50, None));
        assert_eq!(m.name, "Newer");
        let m = merge_playlist(Some(&list("Road", 100, Some(300))), &list("Road trip", 200, None));
        assert!(m.is_gone());
    }

    #[test]
    fn unknown_row_is_taken_as_is() {
        assert_eq!(merge_like(None, &like(5, None, "x")), like(5, None, "x"));
    }

    #[test]
    fn backfill_keeps_order() {
        assert_eq!(backfill_times(3, 1000), vec![1000, 999, 998]);
        assert!(backfill_times(0, 1000).is_empty());
    }
}

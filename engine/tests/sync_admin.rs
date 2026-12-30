//! The computer's sync against the real admin code (radianceph `admin/`), two databases playing two devices
//! (radiance-music #1757). Only when RADIANCE_SYNC_ADMIN (its address, a local copy with a throwaway database: never
//! the live one) and RADIANCE_SYNC_TOKEN (a music token made there) are set; else nothing runs.

use radiance_core::library_sync::{LikeRow, PlaylistRow};
use radiance_core::track::{Source, Track};
use radiance_engine::db::Store;
use radiance_engine::feedback::Failure;
use radiance_engine::sync::{self, Asking, Decision, Local, Removals};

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
    fn server_of(&self, t: &Track) -> Option<(String, String)> {
        (t.source == Source::Server).then(|| ("srv-1".into(), "Juan's server".into()))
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

fn song(id: &str) -> Track {
    Track { source: Source::YouTube, id: id.into(), title: format!("Song {id}"), artist: "A & B".into(), album: String::new(), seconds: 200, art: String::new(), format: "Opus".into(), file: Some(format!("/music/{id}.opus")), video: false, genres: None }
}

fn keys(d: &Device) -> Vec<String> {
    d.0.liked().iter().map(|t| t.key()).collect()
}

fn lists(d: &Device) -> Vec<String> {
    let mut v: Vec<String> = d.0.playlists().into_iter().map(|p| format!("{}:{}", p.1, p.2.join(","))).collect();
    v.sort();
    v
}

fn pause() {
    std::thread::sleep(std::time::Duration::from_millis(20));
}

#[test]
fn two_computers_on_the_real_admin() {
    let (Ok(base), Ok(token)) = (std::env::var("RADIANCE_SYNC_ADMIN"), std::env::var("RADIANCE_SYNC_TOKEN")) else { return };
    assert!(base.starts_with("http://127.0.0.1:"), "a local copy only");
    let (a, b) = (Device(Store::memory()), Device(Store::memory()));
    let run = |d: &Device| sync::round(&base, &token, "juan@example.com", d).expect("a round");

    // join: a server song, an Archive song with a long address, a long title in another script
    let mut server = song("s");
    server.source = Source::Server;
    server.id = "https://music.example.com/files/Ana%20-%20Song.flac".into();
    let mut archive = song("i");
    archive.source = Source::Archive;
    archive.id = format!("https://archive.org/download/x/{}.flac", "a".repeat(500));
    let mut long = song("j");
    long.title = "歌".repeat(400);
    long.artist = "手/".repeat(200);
    let mut first = vec![song("1"), song("2"), server.clone(), archive.clone(), long.clone()];
    a.0.set_liked(&first);
    let road = a.0.create_playlist("Road  trip /2");
    a.0.add_to_playlist(road, &song("1"));
    a.0.add_to_playlist(road, &server);
    run(&a);
    assert!(a.0.unsent().0.is_empty() && a.0.unsent().1.is_empty(), "all taken");
    run(&b);
    assert_eq!(keys(&b), keys(&a));
    assert!(b.0.liked().iter().all(|t| t.file.is_none()));
    assert_eq!(lists(&b).len(), 1);
    assert_eq!(run(&a), None);
    assert_eq!(run(&b), None);

    // both change the same things: the later one wins on both
    pause();
    a.0.set_liked(&first[1..]); // unlike song 1
    a.0.rename_playlist(road, "From A");
    pause();
    first.insert(0, song("3"));
    b.0.set_liked(&first);
    let theirs = 1; // b's copy of the playlist
    b.0.rename_playlist(theirs, "From B");
    run(&a);
    run(&b);
    run(&a);
    run(&b);
    assert_eq!(keys(&a), keys(&b));
    assert!(keys(&a).contains(&"yt:3".to_string()));
    assert_eq!(lists(&a), lists(&b));
    assert!(lists(&a)[0].starts_with("From B:"), "{:?}", lists(&a));

    // a delete, offline on one, then in
    pause();
    let gym = a.0.create_playlist("Gym");
    a.0.add_to_playlist(gym, &song("2"));
    run(&a);
    run(&b);
    a.0.delete_playlist(gym);
    run(&a);
    run(&b);
    assert_eq!(lists(&b).len(), 1);

    // 1 200 songs: sent in parts, read in pages (the admin's 1 000 a page)
    let many: Vec<Track> = (0..1200).map(|i| song(&format!("m{i}"))).collect();
    let before = a.0.liked();
    let mut all = many.clone();
    all.extend(before.clone());
    a.0.set_liked(&all);
    run(&a);
    assert!(a.0.unsent().0.is_empty());
    let c = Device(Store::memory());
    run(&c);
    assert_eq!(c.0.liked().len(), all.len());
    run(&b);
    assert_eq!(b.0.liked().len(), all.len());

    // all of them taken out on one: the other waits to be asked, keeps them, and they're back everywhere
    pause();
    a.0.set_liked(&before);
    run(&a);
    let held = run(&b).expect("held");
    assert_eq!((held.songs, b.0.liked().len()), (1200, all.len()));
    pause();
    let mut asking = Asking::default();
    asking.said = Some((Decision::Keep, held.set));
    sync::round_decided(&base, &token, "juan@example.com", &b, &mut asking).expect("kept");
    assert_eq!(run(&a), None);
    assert_eq!(a.0.liked().len(), all.len());

    // a token the admin doesn't know
    assert_eq!(sync::round(&base, "rmu_not_a_token", "juan@example.com", &a), Err(Failure::SignInAgain));
    assert_eq!(a.0.liked().len(), all.len());
}

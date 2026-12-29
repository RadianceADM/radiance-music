//! The public web version's screens (site/app, card #1816): the apps' own rules from `core` (queue,
//! song menu, library groups, mix, split queue, words, effects) as the page calls them. Songs cross
//! as `Track` JSON or as ids. Logic only, so it's tested natively; `site_bindings` exposes it.

use std::collections::HashMap;

use radiance_core::library::{self, GroupKind};
use radiance_core::menu::{self, Action, Place, SplitAbility};
use radiance_core::queue::{self, Queue, Removed, Repeat, Step};
use radiance_core::suggest;
use radiance_core::track::{self, Source, Track};
use radiance_core::words;
use serde_json::{json, Value};

fn parse(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or(Value::Null)
}

/// A song known only by its id (the queue and the mix need nothing else).
fn bare(id: &str) -> Track {
    Track { source: Source::Archive, id: id.into(), title: String::new(), artist: String::new(), album: String::new(), seconds: 0, art: String::new(), format: String::new(), file: None, video: false, genres: None }
}

fn ids_of(tracks: &[Track]) -> Vec<String> {
    tracks.iter().map(|t| t.id.clone()).collect()
}

/// `{id: [plays, skips]}`, as the page keeps them.
pub fn counts(text: &str) -> HashMap<String, (u32, u32)> {
    serde_json::from_str(text).unwrap_or_default()
}

/// Shuffle that leans on what you play, core's own.
fn weighted(v: Vec<Track>, counts: &HashMap<String, (u32, u32)>, seed: u64) -> Vec<Track> {
    queue::shuffled(v, |t| counts.get(&t.id).map_or(1.0, |&(p, s)| queue::liking(p, s)), seed)
}

pub fn shuffle_ids(ids: &[String], counts_json: &str, seed: u64) -> Vec<String> {
    ids_of(&weighted(ids.iter().map(|i| bare(i)).collect(), &counts(counts_json), seed))
}

/// "Made for you": the desktop's seeds (your likes, the most played first, none you keep skipping).
pub fn mix_ids(liked: &[String], history: &[String], counts_json: &str) -> Vec<String> {
    let c = counts(counts_json);
    let liked: Vec<Track> = liked.iter().map(|i| bare(i)).collect();
    let history: Vec<(Track, i64)> = history.iter().map(|i| (bare(i), 0)).collect();
    let (seeds, _) = queue::mix_seeds(&liked, &history, |t| c.get(&t.id).copied().unwrap_or_default());
    ids_of(&seeds)
}

/// Core's queue over ids, with the order before Shuffle kept across a reload.
#[derive(Default)]
pub struct SiteQueue {
    q: Queue,
    original: Option<Vec<Track>>,
}

impl SiteQueue {
    pub fn play_list(&mut self, ids: &[String], i: usize, counts_json: &str, seed: u64) {
        let c = counts(counts_json);
        let list: Vec<Track> = ids.iter().map(|i| bare(i)).collect();
        self.original = (self.q.shuffle() && list.len() > 1).then(|| list.clone());
        if list.is_empty() {
            self.q.set_tracks(vec![], 0);
        } else {
            let i = i.min(list.len() - 1);
            self.q.play_list(list, i, |rest| weighted(rest, &c, seed));
        }
    }

    pub fn set_shuffle(&mut self, on: bool, counts_json: &str, seed: u64) {
        let key = self.q.at_index().map(|t| t.key());
        let c = counts(counts_json);
        if on {
            if !self.q.shuffle() {
                self.original = Some(self.q.tracks().to_vec());
            }
            self.q.set_shuffle(true, key.as_deref(), |rest| weighted(rest, &c, seed));
        } else {
            // core keeps its own order only since the last reload: ours is the one that survives
            self.q.set_shuffle(false, key.as_deref(), |rest| rest);
            if let Some(orig) = self.original.take() {
                let at = key.and_then(|k| orig.iter().position(|t| t.key() == k)).unwrap_or(0);
                self.q.restore(orig, at);
            }
        }
    }

    pub fn insert_next(&mut self, id: &str) {
        if let Some(orig) = self.original.as_mut() {
            let at = self.q.at_index().and_then(|c| orig.iter().position(|o| o.id == c.id));
            orig.insert(at.map_or(orig.len(), |i| i + 1), bare(id));
        }
        self.q.insert_next(bare(id));
    }

    pub fn push(&mut self, id: &str) {
        if let Some(orig) = self.original.as_mut() {
            orig.push(bare(id));
        }
        self.q.push(bare(id));
    }

    /// `{"play": bool, "stop": bool}`: what removing the song at `i` asks of the player.
    pub fn remove(&mut self, i: usize) -> String {
        let id = self.q.get(i).map(|t| t.id.clone());
        let removed = self.q.remove(i);
        if let (Some(_), Some(orig), Some(id)) = (removed, self.original.as_mut(), id) {
            if let Some(at) = orig.iter().position(|t| t.id == id) {
                orig.remove(at);
            }
        }
        let (play, stop) = match removed {
            Some(Removed::Current { play }) => (play, !play),
            _ => (false, false),
        };
        json!({ "play": play, "stop": stop }).to_string()
    }

    /// A song gone from the library leaves the queue, every place it's in.
    pub fn forget(&mut self, id: &str) -> String {
        let (mut play, mut stop) = (false, false);
        while let Some(i) = self.q.iter().position(|t| t.id == id) {
            let r = parse(&self.remove(i));
            play |= r["play"] == true;
            stop |= r["stop"] == true;
        }
        json!({ "play": play && !stop, "stop": stop }).to_string()
    }

    pub fn move_item(&mut self, from: usize, to: usize, playing: bool) -> bool {
        self.q.move_item(from, to, playing)
    }

    /// Next (1) or back (-1): "restart", "play" or "end".
    pub fn skip(&mut self, by: i32, at: f64) -> &'static str {
        match self.q.skip(by, at) {
            Step::Restart => "restart",
            Step::Play(_) => "play",
            Step::End => "end",
        }
    }

    pub fn set_index(&mut self, i: usize) {
        self.q.set_index(i.min(self.q.len().saturating_sub(1)));
    }

    pub fn current(&self) -> Option<String> {
        self.q.at_index().map(|t| t.id.clone())
    }

    pub fn next(&self) -> Option<String> {
        self.q.next().map(|t| t.id.clone())
    }

    pub fn can_next(&self) -> bool {
        self.q.can_next()
    }

    pub fn ids(&self) -> Vec<String> {
        ids_of(self.q.tracks())
    }

    pub fn index(&self) -> usize {
        self.q.index()
    }

    pub fn shuffle(&self) -> bool {
        self.q.shuffle()
    }

    pub fn repeat(&self) -> &'static str {
        match self.q.repeat() {
            Repeat::Off => "off",
            Repeat::All => "all",
            Repeat::One => "one",
        }
    }

    pub fn cycle_repeat(&mut self) -> &'static str {
        self.q.cycle_repeat();
        self.repeat()
    }

    pub fn to_json(&self) -> String {
        let original = self.original.as_ref().map(|o| ids_of(o));
        json!({ "ids": self.ids(), "index": self.index(), "shuffle": self.shuffle(), "original": original, "repeat": self.repeat() }).to_string()
    }

    /// As `to_json` kept it, without the songs `have` doesn't know; anything else: an empty queue.
    pub fn from_json(text: &str, have: &[String]) -> SiteQueue {
        let v = parse(text);
        let have: std::collections::HashSet<&str> = have.iter().map(String::as_str).collect();
        let list = |v: &Value| -> Vec<Track> { v.as_array().map(|a| a.iter().filter_map(Value::as_str).filter(|i| have.contains(i)).map(bare).collect()).unwrap_or_default() };
        let all: Vec<&str> = v["ids"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        let index = v["index"].as_u64().unwrap_or(0) as usize;
        // the songs gone from before the current one move its place up
        let gone = all.iter().take(index).filter(|i| !have.contains(**i)).count();
        let tracks = list(&v["ids"]);
        let mut q = SiteQueue::default();
        let at = (index.saturating_sub(gone)).min(tracks.len().saturating_sub(1));
        q.q.restore(tracks, at);
        if v["shuffle"] == true {
            // only core's flag: the order is already the shuffled one
            q.q.set_shuffle(true, None, |rest| rest);
            q.original = v["original"].is_array().then(|| list(&v["original"]));
        }
        match v["repeat"].as_str() {
            Some("all") => q.q.set_repeat(Repeat::All),
            Some("one") => q.q.set_repeat(Repeat::One),
            _ => {}
        }
        q
    }
}

/// The library's songs, for core's grouping, search and A to Z.
#[derive(Default)]
pub struct SiteLibrary {
    songs: Vec<Track>,
    at: HashMap<String, usize>,
}

impl SiteLibrary {
    /// `tracks`: a JSON array of `Track`s. Answers each one's `{id, credit, byline, artists}`.
    pub fn set(&mut self, tracks: &str) -> String {
        self.songs = parse(tracks).as_array().map(|a| a.iter().filter_map(Track::from_json).collect()).unwrap_or_default();
        self.at = self.songs.iter().enumerate().map(|(i, t)| (t.id.clone(), i)).collect();
        let out: Vec<Value> = self.songs.iter().map(|t| json!({ "id": t.id, "credit": t.credit(), "byline": t.byline(), "artists": t.artists() })).collect();
        Value::Array(out).to_string()
    }

    fn pick<'a>(&'a self, ids: &'a [String]) -> impl Iterator<Item = &'a Track> {
        ids.iter().filter_map(|i| self.at.get(i).map(|&i| &self.songs[i]))
    }

    /// Those of `ids` that answer `q`, in the order given.
    pub fn search(&self, ids: &[String], q: &str) -> Vec<String> {
        self.pick(ids).filter(|t| track::matches(t, q)).map(|t| t.id.clone()).collect()
    }

    /// `ids` A to Z, as Liked Songs lists them.
    pub fn az(&self, ids: &[String]) -> Vec<String> {
        let mut songs: Vec<&Track> = self.pick(ids).collect();
        songs.sort_by_cached_key(|t| track::file_key(&t.title));
        songs.iter().map(|t| t.id.clone()).collect()
    }

    /// The rail: `[[letter, first row or null], ...]` for `ids` as shown.
    pub fn letters(&self, ids: &[String]) -> String {
        let shown: Vec<Track> = self.pick(ids).cloned().collect();
        let out: Vec<Value> = library::letters(&shown).into_iter().map(|(l, i)| json!([l.to_string(), i])).collect();
        Value::Array(out).to_string()
    }

    /// "albums", "artists" or "genres": `[{name, ids}]`, A to Z.
    pub fn groups(&self, ids: &[String], kind: &str) -> String {
        let songs: Vec<Track> = self.pick(ids).cloned().collect();
        let kind = match kind {
            "albums" => GroupKind::Albums,
            "artists" => GroupKind::Artists,
            _ => GroupKind::Genres,
        };
        let out: Vec<Value> = library::groups(&songs, kind).into_iter().map(|g| json!({ "name": g.name, "ids": ids_of(&g.songs) })).collect();
        Value::Array(out).to_string()
    }

    /// Search's chips while typing: the liked songs' artists and titles.
    pub fn suggest(&self, liked: &[String], typed: &str) -> Vec<String> {
        let songs: Vec<Track> = self.pick(liked).cloned().collect();
        suggest::mine(&songs, typed).into_iter().map(|c| c.text).collect()
    }

    /// A song's menu, core's, less what only a computer app does: `[[{label, action, arg}]]`.
    /// `place`: "row", "queue", "history" or "playlist:ID". `parts`: 0 or 2.
    pub fn menu(&self, id: &str, place: &str, liked: bool, playlists: &str, parts: usize, busy: bool) -> String {
        let Some(t) = self.pick(&[id.to_string()]).next().cloned() else { return "[]".into() };
        let mut t = t;
        t.file = Some("this browser".into()); // saved here: it splits without the internet
        let place = match place {
            "queue" => Place::Queue,
            "history" => Place::History,
            p => p.strip_prefix("playlist:").and_then(|i| i.parse().ok()).map_or(Place::Row, Place::Playlist),
        };
        let lists: Vec<(i64, String)> = serde_json::from_str(playlists).unwrap_or_default();
        let split = SplitAbility { online: true, parts, can_two: true, can_four: false, busy_two: busy, busy_four: false };
        let out: Vec<Value> = menu::song_menu(&t, place, liked, false, &lists, &split)
            .into_iter()
            .map(|section| {
                section
                    .into_iter()
                    .filter_map(|item| {
                        let (action, arg) = match item.action {
                            Action::Play => ("play", Value::Null),
                            Action::PlayNext => ("playNext", Value::Null),
                            Action::AddToQueue => ("enqueue", Value::Null),
                            Action::RemoveFromQueue => ("unqueue", Value::Null),
                            Action::RemoveFromPlaylist(p) => ("removeFromPlaylist", json!(p)),
                            Action::AddToPlaylist(p) => ("addToPlaylist", json!(p)),
                            Action::NewPlaylistWith => ("newPlaylist", Value::Null),
                            Action::Like => ("like", Value::Null),
                            // the desktop's "Remove from library" unlikes; here every song added is the
                            // library, so unliking says so and removing is its own item (the page's)
                            Action::Unlike => ("unlike", Value::Null),
                            Action::SplitTwo => ("split", Value::Null),
                            Action::GoToArtist(q) => ("goArtist", json!(q)),
                            Action::GoToAlbum(q) => ("goAlbum", json!(q)),
                            Action::ShowLyrics => ("lyrics", Value::Null),
                            Action::EditLyrics => ("editLyrics", Value::Null),
                            // online, or the computer's own: not in the web version
                            Action::Radio | Action::ShowInFiles | Action::SplitFour | Action::FindLyricsAgain | Action::CopyLink | Action::AddToServer(_) | Action::SplitOnServer => return None,
                        };
                        Some(json!({ "label": item.label, "action": action, "arg": arg }))
                    })
                    .collect::<Vec<_>>()
            })
            .filter(|s| !s.is_empty())
            .map(Value::Array)
            .collect();
        Value::Array(out).to_string()
    }
}

/// The words the desktop says that the page says too.
pub fn words_json() -> String {
    json!({
        "historyEmpty": library::HISTORY_EMPTY, "historyRows": library::HISTORY_ROWS, "playedBeforeNote": library::PLAYED_BEFORE_NOTE,
        "recentRows": library::RECENT_ROWS, "rowCards": words::ROW_CARDS,
        "playlistEmpty": words::PLAYLIST_EMPTY, "playlistDeleteBody": words::PLAYLIST_DELETE_BODY, "playlistDeleteTip": words::PLAYLIST_DELETE_TIP,
        "playlistNameHint": words::PLAYLIST_NAME_HINT, "removeFromLibrary": words::REMOVE_FROM_LIBRARY, "removeFromLibraryBody": words::REMOVE_FROM_LIBRARY_BODY,
        "addToPlaylist": menu::ADD_TO_PLAYLIST, "splitWaiting": words::SPLIT_WAITING, "splittingNow": words::SPLITTING_NOW,
        "splitDoneTitle": words::SPLIT_DONE.0, "splitDoneBody": words::SPLIT_DONE.1, "splittingTwo": words::SPLITTING_TWO,
        "fullUntilSplit": words::FULL_UNTIL_SPLIT, "splitsTab": words::SPLITS_TAB, "splittingNowHeading": words::SPLITTING_NOW_HEADING,
        "nothingToSplit": words::NOTHING_TO_SPLIT, "showLyrics": words::SHOW_LYRICS, "tryAgain": words::TRY_AGAIN,
        "editLyrics": words::EDIT_LYRICS, "lyricsSaved": words::LYRICS_SAVED, "lyricsNotSaved": words::LYRICS_NOT_SAVED,
    })
    .to_string()
}

/// The words with something in them: `name` and its arguments.
pub fn say(name: &str, text: &str, n: f64, m: f64) -> String {
    let count = n.max(0.0) as usize;
    match name {
        "greeting" => words::greeting(count as u32, text),
        "songs" => library::songs_count(count),
        "counts" => library::counts_text(count, m.max(0.0) as usize),
        "queueNote" => library::queue_note(n < 0.0, count, false),
        "nextPlaylist" => words::next_playlist_name(count),
        "addedTo" => words::added_to(text),
        "alreadyIn" => words::already_in(text),
        "playlistTip" => words::playlist_tip(text, count),
        "removeTitle" => words::remove_from_library_title(text),
        "deletePlaylistTitle" => words::delete_playlist_title(text),
        "splitPlace" => words::split_place(count),
        "splitWaiting" => words::split_waiting(count),
        "splitProgress" => words::split_progress(n),
        "splitFailed" => words::split_failed(text),
        "splittingFor" => words::splitting_for(text),
        "likedMatches" => words::liked_matches(count),
        "likedToast" => words::liked_toast(text),
        "unlikedToast" => words::unliked_toast(text, false),
        "dayLabel" => library::day_label(count as i64, m as i64, text.split('|').next().unwrap_or_default(), text.split('|').nth(1).unwrap_or_default()),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("s{i}")).collect()
    }

    #[test]
    fn the_queue_survives_a_reload_with_shuffle_and_repeat() {
        let mut q = SiteQueue::default();
        q.play_list(&ids(8), 2, "{}", 7);
        q.set_shuffle(true, "{}", 7);
        q.cycle_repeat();
        let mut back = SiteQueue::from_json(&q.to_json(), &ids(8));
        assert_eq!((back.ids(), back.index(), back.repeat()), (q.ids(), q.index(), "all"));
        back.set_shuffle(false, "{}", 7);
        assert_eq!(back.ids(), ids(8), "the order before Shuffle");
        assert_eq!(back.current(), q.current(), "carrying on from the same song");
    }

    #[test]
    fn a_song_gone_from_the_library_leaves_the_queue() {
        let mut q = SiteQueue::default();
        q.play_list(&ids(3), 1, "{}", 1);
        assert_eq!(parse(&q.forget("s1")), json!({ "play": true, "stop": false }));
        assert_eq!(q.current().as_deref(), Some("s2"));
        assert_eq!(parse(&q.forget("s2")), json!({ "play": false, "stop": true }));
        let mut q = SiteQueue::default();
        q.play_list(&ids(3), 2, "{}", 1);
        let left = vec!["s1".to_string(), "s2".to_string()];
        let back = SiteQueue::from_json(&q.to_json(), &left);
        assert_eq!(back.current().as_deref(), Some("s2"), "the current song keeps its place");
    }

    #[test]
    fn the_library_groups_searches_and_files_a_to_z() {
        let mut l = SiteLibrary::default();
        let t = |id: &str, title: &str, artist: &str| json!({ "source": "archive", "id": id, "title": title, "artist": artist, "album": "One" });
        l.set(&json!([t("a", "Zebra", "Ann & Bo"), t("b", "Ápple", "Bo")]).to_string());
        let all = vec!["a".to_string(), "b".to_string()];
        assert_eq!(l.az(&all), ["b", "a"]);
        assert_eq!(l.search(&all, "apple bo"), ["b"]);
        assert_eq!(parse(&l.groups(&all, "artists")), json!([{ "name": "Ann", "ids": ["a"] }, { "name": "Bo", "ids": ["a", "b"] }]));
    }

    #[test]
    fn the_menu_offers_only_what_the_web_can_do() {
        let mut l = SiteLibrary::default();
        l.set(&json!([{ "source": "archive", "id": "a", "title": "T", "artist": "Ann", "album": "B" }]).to_string());
        let menu = parse(&l.menu("a", "queue", false, "[[1,\"Road\"]]", 0, false));
        let labels: Vec<&str> = menu.as_array().unwrap().iter().flat_map(|s| s.as_array().unwrap().iter().map(|i| i["label"].as_str().unwrap())).collect();
        assert_eq!(labels, ["Remove from Queue", "Play", "Play Next", "Add to Queue", "Road", "New Playlist…", "Like", "Split: Music + Vocals (Fast)", "Go to Artist", "Go to Album", "Show Lyrics", "Edit Lyrics…"]);
    }

    #[test]
    fn made_for_you_leaves_out_what_you_keep_skipping() {
        let liked = ids(3);
        assert_eq!(mix_ids(&liked, &liked, r#"{"s0":[0,3],"s2":[9,0]}"#), ["s2", "s1"]);
    }
}

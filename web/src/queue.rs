//! The page's queue: the apps' own `core::queue::Queue` over server songs, kept as JSON in the
//! browser's localStorage (ids and details only, never files).

use radiance_core::queue::{shuffled, Removed, Repeat, Step};
use radiance_core::track::{Source, Track};
use serde_json::{json, Value};

/// A library song as the page gets it: `{"server", "id", "title", "artist", "seconds"}`.
fn track_of(song: &Value) -> Option<Track> {
    let s = |k: &str| song[k].as_str().unwrap_or_default().to_string();
    let (server, id) = (song["server"].as_str()?, song["id"].as_str()?);
    Some(Track {
        source: Source::Server,
        id: format!("{server}/{id}"),
        title: s("title"),
        artist: s("artist"),
        album: s("album"),
        seconds: song["seconds"].as_f64().unwrap_or(0.0).max(0.0) as u32,
        art: String::new(),
        format: String::new(),
        file: None,
        video: false,
        genres: None,
    })
}

fn parse(text: &str) -> Option<Value> {
    serde_json::from_str(text).ok()
}

fn repeat_name(r: Repeat) -> &'static str {
    match r {
        Repeat::Off => "off",
        Repeat::All => "all",
        Repeat::One => "one",
    }
}

#[derive(Default)]
pub struct PageQueue {
    queue: radiance_core::queue::Queue,
    /// The order before Shuffle (core's own copy does not survive a reload, so the page keeps one).
    original: Option<Vec<Track>>,
}

/// What removing a song asks of the page.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Removal {
    /// The id to play now: the song playing was removed and another follows it.
    pub play: Option<String>,
    /// The song playing was removed and nothing follows: playback must stop.
    pub stop: bool,
}

impl PageQueue {
    pub fn new() -> PageQueue {
        PageQueue::default()
    }

    /// Plays `list_json` (an array of songs) from `index`, in the order it is (or shuffled, if on).
    pub fn set(&mut self, list_json: &str, index: usize) {
        let list: Vec<Track> = parse(list_json).and_then(|v| v.as_array().map(|a| a.iter().filter_map(track_of).collect())).unwrap_or_default();
        self.original = (self.queue.shuffle() && list.len() > 1).then(|| list.clone());
        if list.is_empty() {
            self.queue.set_tracks(vec![], 0);
        } else {
            self.queue.play_list(list, index, |rest| shuffled(rest, |_| 1.0, 0x9e37_79b9_7f4a_7c15));
        }
    }

    pub fn insert_next(&mut self, song_json: &str) {
        if let Some(t) = parse(song_json).as_ref().and_then(track_of) {
            if let Some(orig) = self.original.as_mut() {
                let at = self.queue.at_index().and_then(|c| orig.iter().position(|o| o.key() == c.key()));
                orig.insert(at.map_or(orig.len(), |i| i + 1), t.clone());
            }
            self.queue.insert_next(t);
        }
    }

    pub fn push(&mut self, song_json: &str) {
        if let Some(t) = parse(song_json).as_ref().and_then(track_of) {
            if let Some(orig) = self.original.as_mut() {
                orig.push(t.clone());
            }
            self.queue.push(t);
        }
    }

    /// Takes the song at `i` out; says what the page must do about the song playing.
    pub fn remove(&mut self, i: usize) -> Removal {
        let key = self.queue.get(i).map(|t| t.key());
        let Some(removed) = self.queue.remove(i) else { return Removal::default() };
        if let (Some(orig), Some(key)) = (self.original.as_mut(), key) {
            if let Some(at) = orig.iter().position(|t| t.key() == key) {
                orig.remove(at);
            }
        }
        match removed {
            Removed::Current { play: true } => Removal { play: self.queue.at_index().map(|t| t.id.clone()), stop: false },
            Removed::Current { play: false } => Removal { play: None, stop: true },
            _ => Removal::default(),
        }
    }

    /// A song dragged from `from` to before `to`; false when it can't go there.
    pub fn move_item(&mut self, from: usize, to: usize) -> bool {
        self.queue.move_item(from, to, true)
    }

    /// Next (`by` 1) or back (-1), `at` seconds into the song: the id to play (the same one for a
    /// restart), or None when there is none.
    pub fn skip(&mut self, by: i32, at: f64) -> Option<String> {
        match self.queue.skip(by, at) {
            Step::Restart => self.queue.at_index().map(|t| t.id.clone()),
            Step::Play(i) => self.queue.get(i).map(|t| t.id.clone()),
            Step::End => None,
        }
    }

    /// Shuffle on or off; the order after the song playing comes from `seed`, the same every time.
    pub fn set_shuffle(&mut self, on: bool, seed: u64) {
        let key = self.queue.at_index().map(|t| t.key());
        if on {
            if !self.queue.shuffle() {
                self.original = Some(self.queue.tracks().to_vec());
            }
            self.queue.set_shuffle(true, key.as_deref(), |rest| shuffled(rest, |_| 1.0, seed));
        } else {
            self.queue.set_shuffle(false, key.as_deref(), |rest| rest);
            if let Some(orig) = self.original.take() {
                let at = key.and_then(|k| orig.iter().position(|t| t.key() == k)).unwrap_or(0);
                self.queue.restore(orig, at);
            }
        }
    }

    /// Off, then the whole queue, then this song; returns the new setting's name.
    pub fn cycle_repeat(&mut self) -> String {
        repeat_name(self.queue.cycle_repeat()).into()
    }

    pub fn ids(&self) -> Vec<String> {
        self.queue.iter().map(|t| t.id.clone()).collect()
    }

    pub fn index(&self) -> usize {
        self.queue.index()
    }

    /// What localStorage keeps: the songs (ids and details) and where we are.
    pub fn to_json(&self) -> String {
        json!({
            "tracks": self.queue.iter().map(|t| t.to_json()).collect::<Vec<_>>(),
            "index": self.queue.index(),
            "shuffle": self.queue.shuffle(),
            "original": self.original.as_ref().map(|o| o.iter().map(|t| t.to_json()).collect::<Vec<_>>()),
            "repeat": repeat_name(self.queue.repeat()),
        })
        .to_string()
    }

    /// The queue as `to_json` kept it; text that isn't one gives an empty queue.
    pub fn from_json(text: &str) -> PageQueue {
        let mut q = PageQueue::new();
        if let Some(v) = parse(text) {
            let tracks: Vec<Track> = v["tracks"].as_array().map(|a| a.iter().filter_map(Track::from_json).collect()).unwrap_or_default();
            let index = (v["index"].as_u64().unwrap_or(0) as usize).min(tracks.len().saturating_sub(1));
            q.queue.restore(tracks, index);
            if v["shuffle"].as_bool().unwrap_or(false) {
                // only sets core's flag: the order is already the shuffled one
                q.queue.set_shuffle(true, None, |rest| rest);
                q.original = v["original"].as_array().map(|a| a.iter().filter_map(Track::from_json).collect());
            }
            match v["repeat"].as_str() {
                Some("all") => q.queue.set_repeat(Repeat::All),
                Some("one") => q.queue.set_repeat(Repeat::One),
                _ => {}
            }
        }
        q
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(n: usize) -> String {
        let songs: Vec<Value> = (0..n).map(|i| json!({"server": "srv", "id": format!("s{i}"), "title": format!("T{i}"), "artist": "A", "seconds": 100 + i})).collect();
        Value::Array(songs).to_string()
    }

    #[test]
    fn the_queue_survives_its_json() {
        let mut q = PageQueue::new();
        q.set(&list(4), 0);
        assert_eq!(q.skip(1, 0.0).as_deref(), Some("srv/s1"));
        let back = PageQueue::from_json(&q.to_json());
        assert_eq!(back.index(), 1);
        assert_eq!(back.ids(), q.ids());
        assert_eq!(back.ids()[0], "srv/s0");
    }

    #[test]
    fn shuffle_is_seeded() {
        let order = |seed| {
            let mut q = PageQueue::new();
            q.set(&list(12), 0);
            q.set_shuffle(true, seed);
            q.ids()
        };
        assert_eq!(order(7), order(7));
        assert_ne!(order(7), order(8));
        assert_eq!(order(7)[0], "srv/s0", "the song playing stays first");
    }

    #[test]
    fn repeat_cycles_and_the_end_is_none() {
        let mut q = PageQueue::new();
        q.set(&list(2), 1);
        assert_eq!(q.skip(1, 0.0), None);
        assert_eq!(q.cycle_repeat(), "all");
        assert_eq!(q.skip(1, 0.0).as_deref(), Some("srv/s0"));
    }

    #[test]
    fn shuffle_survives_a_reload() {
        let mut q = PageQueue::new();
        q.set(&list(8), 2);
        q.set_shuffle(true, 5);
        let current = q.ids()[q.index()].clone();
        let mut back = PageQueue::from_json(&q.to_json());
        assert_eq!(back.ids(), q.ids());
        back.set_shuffle(false, 0);
        let want: Vec<String> = (0..8).map(|i| format!("srv/s{i}")).collect();
        assert_eq!(back.ids(), want, "the original order is back");
        assert_eq!(back.ids()[back.index()], current, "the same song is playing");
        assert!(!PageQueue::from_json(&back.to_json()).queue.shuffle());
    }

    #[test]
    fn removing_the_current_song_plays_the_next() {
        let mut q = PageQueue::new();
        q.set(&list(3), 1);
        let r = q.remove(1);
        assert_eq!(r, Removal { play: Some("srv/s2".into()), stop: false });
        assert_eq!(q.ids(), ["srv/s0", "srv/s2"]);
        assert_eq!(q.remove(0), Removal::default(), "a song before the current one asks nothing");
    }

    #[test]
    fn removing_the_last_current_song_stops() {
        let mut q = PageQueue::new();
        q.set(&list(2), 1);
        assert_eq!(q.remove(1), Removal { play: None, stop: true });
        assert_eq!(q.ids(), ["srv/s0"]);
    }

    #[test]
    fn songs_added_while_shuffled_stay_when_shuffle_goes_off() {
        let mut q = PageQueue::new();
        q.set(&list(5), 1);
        q.set_shuffle(true, 3);
        let current = q.ids()[q.index()].clone();
        q.push(r#"{"server":"srv","id":"pushed","title":"P","artist":"A","seconds":1}"#);
        q.insert_next(r#"{"server":"srv","id":"next","title":"N","artist":"A","seconds":1}"#);
        q.set_shuffle(false, 0);
        assert_eq!(q.ids(), ["srv/s0", "srv/s1", "srv/next", "srv/s2", "srv/s3", "srv/s4", "srv/pushed"]);
        assert_eq!(q.ids()[q.index()], current, "the current song is unchanged");
    }
}

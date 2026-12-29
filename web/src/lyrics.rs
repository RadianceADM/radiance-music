//! A song's lyrics for the page, lit word by word as the apps light them: read with the core's own
//! parsers (a line with only its time gets its words spread over it, as the apps do), prepared with
//! `sing::prepare` and lit with `sing::sung`.

use radiance_core::lyrics::{from_edited, parse_lrc, parse_lyricsfile, to_file, Lyrics, HAND_NOTE};
use radiance_core::track::Track;
use serde_json::{json, Value};
use radiance_core::sing::{self, SungLine};

/// The text of a Lyricsfile (`"yaml"`) or of classic synced lyrics (`"lrc"`); `"auto"`: whichever of
/// the two the text is (the page keeps one string a song). Anything else, or text that holds no lyrics,
/// is `Lyrics::None`.
pub fn lyrics_from(text: &str, kind: &str) -> Lyrics {
    let kind = if kind != "auto" { kind } else if text.starts_with("version:") { "yaml" } else { "lrc" };
    match kind {
        "yaml" => parse_lyricsfile(text).unwrap_or(Lyrics::None),
        "lrc" => {
            let lines = parse_lrc(text);
            if lines.is_empty() && !text.trim().is_empty() {
                Lyrics::Plain(text.to_string())
            } else if lines.is_empty() {
                Lyrics::None
            } else {
                Lyrics::Timed { lines, exact: false }
            }
        }
        _ => Lyrics::None,
    }
}

/// Edit Lyrics' rows for `text`, as the desktop's editor starts: `[[start or null, words, singer or null]]`.
pub fn editor_rows(text: &str) -> String {
    let rows: Vec<Value> = match lyrics_from(text, "auto") {
        Lyrics::Timed { lines, .. } => lines.into_iter().map(|l| json!([l.start, l.text, l.singer])).collect(),
        Lyrics::Plain(p) => p.lines().map(str::trim).filter(|x| !x.is_empty() && !(x.starts_with('[') && x.ends_with(']'))).map(|x| json!([Value::Null, x, Value::Null])).collect(),
        Lyrics::None => vec![],
    };
    Value::Array(rows).to_string()
}

/// Edit Lyrics' Save: the rows as a Lyricsfile marked hand-made ("" when no row has words), by the
/// desktop's own rules. `track`: the song's `Track` JSON, for the file's details.
pub fn save_rows(rows: &str, track: &str) -> String {
    let rows: Vec<(Option<f64>, String, Option<String>)> = serde_json::from_str(rows).unwrap_or_default();
    if rows.iter().all(|r| r.1.trim().is_empty()) {
        return String::new();
    }
    let song = serde_json::from_str::<Value>(track).ok().and_then(|v| Track::from_json(&v));
    to_file(&from_edited(&rows), song.as_ref(), &[HAND_NOTE]).map(|(_, text)| text).unwrap_or_default()
}

/// Lyrics ready to light: timed lines prepared the way both apps show them.
pub struct LitLyrics {
    lines: Vec<SungLine>,
    plain: Option<String>,
}

impl LitLyrics {
    pub fn new(lyrics: Lyrics) -> LitLyrics {
        match lyrics {
            Lyrics::Timed { lines, .. } => LitLyrics { lines: sing::prepare(lines), plain: None },
            Lyrics::Plain(text) => LitLyrics { lines: vec![], plain: Some(text) },
            Lyrics::None => LitLyrics { lines: vec![], plain: None },
        }
    }

    /// Each line's text and start (seconds).
    pub fn lines(&self) -> Vec<(String, f64)> {
        self.lines.iter().map(|l| (l.line.text.clone(), l.line.start)).collect()
    }

    /// Who sings each line, only where the voice changes (core's `prepare`).
    pub fn heads(&self) -> Vec<Option<String>> {
        self.lines.iter().map(|l| l.head.clone()).collect()
    }

    /// Plain lyrics (no times), shown as they are.
    pub fn plain(&self) -> Option<&str> {
        self.plain.as_deref()
    }

    /// The lines lit at `at` seconds, each with how many of its characters are sung.
    pub fn lit(&self, at: f64) -> Vec<(usize, usize)> {
        sing::sung(&self.lines, at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const YAML: &str = "lines:
  - text: one two
    start_ms: 1000
    end_ms: 3000
    words:
      - {text: 'one ', start_ms: 1000, end_ms: 1800}
      - {text: two, start_ms: 2000, end_ms: 3000}
  - text: three four
    start_ms: 4000
    end_ms: 6000
    words:
      - {text: 'three ', start_ms: 4000, end_ms: 4800}
      - {text: four, start_ms: 5000, end_ms: 6000}
";

    #[test]
    fn word_lyrics_light_word_by_word() {
        let lit = LitLyrics::new(lyrics_from(YAML, "yaml"));
        assert_eq!(lit.lines()[1], ("three four".to_string(), 4.0));
        // "two" starts at 2.0: lit 0.08 before it, not 0.1 before
        assert_eq!(lit.lit(2.0 - 0.08 + 0.001)[0], (0, 7), "word 2 lit by the lead");
        assert_eq!(lit.lit(2.0 - 0.1)[0], (0, 3), "only word 1 before the lead");
    }

    #[test]
    fn line_only_lyrics_light_spread_words() {
        let lit = LitLyrics::new(lyrics_from("[00:01.00]one two\n[00:03.00]three\n", "lrc"));
        let first = lit.lit(1.0);
        assert_eq!(first, vec![(0, 3)], "\"one\" is lit at 1.0");
        let before = lit.lit(2.5);
        assert!(before.contains(&(0, 7)), "\"two\" is lit before 3.0 (at 2.5): {before:?}");
    }

    #[test]
    fn edited_lyrics_are_kept_and_read_again() {
        let saved = save_rows(r#"[[1.0, "one two", "Ann"], [null, "three", null], [5.0, "four", "Bo"]]"#, r#"{"source":"archive","id":"a","title":"T","artist":"Ann"}"#);
        assert!(saved.starts_with("version:") && saved.contains(HAND_NOTE), "{saved}");
        let lit = LitLyrics::new(lyrics_from(&saved, "auto"));
        assert_eq!(lit.lines().iter().map(|l| l.1).collect::<Vec<_>>(), [1.0, 3.0, 5.0], "a line without a time sits between");
        assert_eq!(lit.heads(), [Some("Ann".to_string()), None, Some("Bo".to_string())]);
        assert_eq!(editor_rows(&saved), r#"[[1.0,"one two","Ann"],[3.0,"three",null],[5.0,"four","Bo"]]"#);
        // no times at all: plain text, still known as typed by hand
        let plain = save_rows(r#"[[null, "a", null], [null, "b", null]]"#, "");
        assert_eq!(LitLyrics::new(lyrics_from(&plain, "auto")).plain(), Some("a\nb\n"));
        assert_eq!(editor_rows(&plain), r#"[[null,"a",null],[null,"b",null]]"#);
        assert_eq!(save_rows(r#"[[1.0, "  ", null]]"#, ""), "");
    }

    #[test]
    fn plain_text_lrc_shows_as_plain() {
        let lit = LitLyrics::new(lyrics_from("just words\nno times", "lrc"));
        assert_eq!(lit.plain(), Some("just words\nno times"));
        assert!(lit.lines().is_empty());
        assert_eq!(LitLyrics::new(lyrics_from("  \n", "lrc")).plain(), None);
    }
}

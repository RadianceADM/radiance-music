//! A song's lyrics for the page, lit word by word as the apps light them: read with the core's own
//! parsers (a line with only its time gets its words spread over it, as the apps do), prepared with
//! `sing::prepare` and lit with `sing::sung`.

use radiance_core::lyrics::{parse_lrc, parse_lyricsfile, Lyrics};
use radiance_core::sing::{self, SungLine};

/// The text of a Lyricsfile (`"yaml"`) or of classic synced lyrics (`"lrc"`); anything else, or text
/// that holds no lyrics, is `Lyrics::None`.
pub fn lyrics_from(text: &str, kind: &str) -> Lyrics {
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
    fn plain_text_lrc_shows_as_plain() {
        let lit = LitLyrics::new(lyrics_from("just words\nno times", "lrc"));
        assert_eq!(lit.plain(), Some("just words\nno times"));
        assert!(lit.lines().is_empty());
        assert_eq!(LitLyrics::new(lyrics_from("  \n", "lrc")).plain(), None);
    }
}

//! Asking the lyrics sources, on a background thread.

use crate::chinese::to_traditional;
use crate::http::Http;
use crate::lyrics_service::{Lrclib, LyricsService};
use crate::mv_sync::MvSync;
use crate::types::{Cancel, Error, Lyrics, Track};
use crate::word_lyrics::{WordLyrics, WordLyricsService};
use std::path::Path;
use std::sync::Arc;

pub struct Sources {
    lyrics: LyricsService,
    words: WordLyricsService,
    pub mv: MvSync,
}

fn converter(convert: bool) -> impl Fn(&str) -> String {
    move |text| if convert { to_traditional(text) } else { text.to_string() }
}

/// The lyrics database first, then the subtitles of the video, then the word-by-word collections.
fn in_order(
    database: impl FnOnce() -> Result<Option<Lyrics>, Error>,
    captions: impl FnOnce() -> Result<Option<Lyrics>, Error>,
    words: impl FnOnce() -> Result<Option<WordLyrics>, Error>,
) -> Result<Option<Lyrics>, Error> {
    let is_down = match database() {
        Ok(Some(found)) => return Ok(Some(found)),
        Ok(None) => false,
        Err(Error::Unavailable) => true, // so "not found" is not certain
        Err(err) => return Err(err),
    };
    // Not when the database could not be asked: it may well have the lyrics
    if !is_down {
        if let Some(found) = captions()? {
            return Ok(Some(found));
        }
    }
    match words()? {
        Some(words) => Ok(Some(Lyrics { synced_lines: words.lines, word_credit: words.credit, has_word_timing: true, ..Lyrics::default() })),
        None if is_down => Err(Error::Unavailable),
        None => Ok(None),
    }
}

impl Sources {
    pub fn new(http: Arc<dyn Http>, data_dir: &Path) -> Self {
        let lrclib = Arc::new(Lrclib::new(http.clone()));
        let cache = data_dir.join("lyrics-cache");
        Self {
            lyrics: LyricsService::new(lrclib.clone(), Some(cache.clone())),
            words: WordLyricsService::new(http.clone(), lrclib, Some(cache)),
            mv: MvSync::new(http, Some(data_dir.join("mv-sync-cache")), Some(data_dir.join("bin"))),
        }
    }

    pub fn find_lyrics(&self, track: &Track, convert: bool, bypass_cache: bool, with_captions: bool, cancel: &Cancel) -> Result<Option<Lyrics>, Error> {
        in_order(
            || self.lyrics.fetch(track, convert, bypass_cache, cancel),
            || if with_captions { self.mv.captions_fallback(track, cancel, &converter(convert)) } else { Ok(None) },
            || self.find_words(track, None, convert, bypass_cache, cancel),
        )
    }

    pub fn find_words(&self, track: &Track, base: Option<&Lyrics>, convert: bool, bypass_cache: bool, cancel: &Cancel) -> Result<Option<WordLyrics>, Error> {
        self.words.find(track, base, bypass_cache, &converter(convert), cancel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Line;

    #[test]
    fn every_source_is_asked_before_a_song_counts_as_unknown() {
        let lyrics = |name: &str| Lyrics { track_name: name.into(), ..Lyrics::default() };
        let words = || WordLyrics { lines: vec![Line::default()], credit: None, source: "amll".into() };
        let none = || Ok(None);
        let no_words = || Ok(None);
        assert_eq!(in_order(|| Ok(Some(lyrics("db"))), || panic!(), || panic!()), Ok(Some(lyrics("db"))));
        assert_eq!(in_order(none, || Ok(Some(lyrics("cc"))), || panic!()), Ok(Some(lyrics("cc"))));
        assert_eq!(in_order(none, none, no_words), Ok(None));
        let found = in_order(none, none, || Ok(Some(words()))).unwrap().unwrap();
        assert!(found.has_synced() && found.has_word_timing);
        // The database is down: the captions are not asked, the collections are
        assert!(in_order(|| Err(Error::Unavailable), || panic!(), || Ok(Some(words()))).unwrap().is_some());
        assert_eq!(in_order(|| Err(Error::Unavailable), || panic!(), no_words), Err(Error::Unavailable));
        assert_eq!(in_order(none, none, || Err(Error::Unavailable)), Err(Error::Unavailable));
        assert_eq!(in_order(|| Err(Error::Failed("x".into())), || panic!(), || panic!()), Err(Error::Failed("x".into())));
    }
}

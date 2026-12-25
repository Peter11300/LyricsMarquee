//! Asking the lyrics sources, on a background thread.

use crate::chinese::{lyrics_to_traditional, to_traditional_in};
use crate::http::Http;
use crate::lyrics_service::{Lrclib, LyricsService};
use crate::mv_sync::MvSync;
use crate::types::{Cancel, Error, Lyrics, Reading, Track};
use crate::word_lyrics::{WordLyrics, WordLyricsService};
use std::cell::RefCell;
use std::path::Path;
use std::sync::Arc;

pub struct Sources {
    lyrics: LyricsService,
    words: WordLyricsService,
    pub mv: MvSync,
}

fn converter(convert: bool) -> impl Fn(&str) -> String {
    move |text| if convert { lyrics_to_traditional(text) } else { text.to_string() }
}

/// The lyrics database first, then the subtitles of the video, then the word-by-word collections.
fn in_order(
    database: impl FnOnce() -> Result<Option<Lyrics>, Error>,
    captions: impl FnOnce() -> Result<Option<Lyrics>, Error>,
    words: impl FnOnce() -> Result<Option<WordLyrics>, Error>,
) -> Result<Option<Lyrics>, Error> {
    let mut is_down = match database() {
        Ok(Some(found)) => return Ok(Some(found)),
        Ok(None) => false,
        Err(Error::Unavailable) => true, // so "not found" is not certain
        Err(err) => return Err(err),
    };
    // Not when the database could not be asked: it may well have the lyrics
    if !is_down {
        match captions() {
            Ok(Some(found)) => return Ok(Some(found)),
            Ok(None) => {}
            Err(Error::Unavailable) => is_down = true,
            Err(err) => return Err(err),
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
        // The singer may turn out to be another one on the way
        let singer = RefCell::new(track.clone());
        in_order(
            || self.lyrics.fetch(track, convert, bypass_cache, cancel),
            || if with_captions { self.ask_video(&singer, convert, bypass_cache, cancel) } else { Ok(None) },
            || self.find_words(&singer.borrow(), None, convert, bypass_cache, cancel),
        )
    }

    pub fn find_versions(&self, track: &Track, cancel: &Cancel) -> Result<Vec<serde_json::Value>, Error> {
        self.lyrics.versions(track, cancel)
    }

    fn ask_video(&self, singer: &RefCell<Track>, convert: bool, bypass_cache: bool, cancel: &Cancel) -> Result<Option<Lyrics>, Error> {
        let track = singer.borrow().clone();
        if !MvSync::is_without_singer(&track) {
            return self.mv.captions_fallback(&track, cancel, &converter(convert));
        }
        let named = match self.mv.with_singer(&track, cancel) {
            Ok(named) => named,
            Err(Error::Cancelled) => return Err(Error::Cancelled),
            Err(Error::NoEngine) => None,
            Err(_) => return Err(Error::Unavailable),
        };
        let Some(named) = named else { return Ok(None) };
        singer.replace(named.clone());
        let found = self.lyrics.fetch(&named, convert, bypass_cache, cancel)?;
        let say = |text: &str| converter(convert)(text);
        Ok(found.map(|l| Lyrics { reading: l.reading.clone().or_else(|| Some(Reading { artist: say(&named.artist), title: say(&named.title) })), ..l }))
    }

    pub fn find_words(&self, track: &Track, base: Option<&Lyrics>, convert: bool, bypass_cache: bool, cancel: &Cancel) -> Result<Option<WordLyrics>, Error> {
        self.words.find(track, base, bypass_cache, &|text, is_japanese| if convert { to_traditional_in(text, is_japanese) } else { text.to_string() }, cancel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::Response;
    use crate::mv_sync::{Programs, Run, RunError};
    use crate::testing::{answer, FakeHttp};
    use crate::types::Line;
    use serde_json::json;

    struct Description(&'static str);
    impl Programs for Description {
        fn run(&self, _: &Run, _: &dyn Fn() -> bool) -> Result<Vec<u8>, RunError> {
            Ok(json!({ "description": self.0 }).to_string().into_bytes())
        }
    }

    /// The record 果实 on "Release - Topic", sung by 陳粒 as YouTube says. `lrclib` answers when she is asked for.
    fn look(lrclib: impl Fn() -> Result<Response, Error> + Send + Sync + 'static, youtube_works: bool) -> (Result<Option<Lyrics>, Error>, Arc<FakeHttp>) {
        let http = FakeHttp::new(move |url| {
            if url.contains("youtube.com/results") {
                let video = json!({ "videoRenderer": { "videoId": "v", "title": { "runs": [{ "text": "果实" }] }, "lengthText": { "simpleText": "4:22" } } });
                let data = json!({ "contents": { "twoColumnSearchResultsRenderer": { "primaryContents": { "sectionListRenderer": { "contents": [{ "itemSectionRenderer": { "contents": [video] } }] } } } } });
                answer(if youtube_works { 200 } else { 429 }, format!("<script>var ytInitialData = {data};</script>"))
            } else if url.contains("lrclib.net/api/search?q=") && url.contains(&crate::util::encode_component("粒")) {
                lrclib()
            } else if url.contains("lrclib.net/api/search") {
                answer(200, "[]")
            } else if url.contains("raw-lyrics-index") {
                answer(200, json!({ "metadata": [["musicName", ["晴天"]], ["artists", ["周杰倫"]]], "rawLyricFile": "1.ttml" }).to_string())
            } else {
                answer(404, "")
            }
        });
        let shared = Arc::new(Lrclib::new(http.clone()));
        let sources = Sources {
            lyrics: LyricsService::new(shared.clone(), None),
            words: WordLyricsService::new(http.clone(), shared, None),
            mv: MvSync::with_programs(http.clone(), None, None, Arc::new(Description("Provided to YouTube by Label\n\n果实 · 陳粒\n\nAlbum"))),
        };
        let track = Track { title: "果实".into(), artist: "Release".into(), raw_title: "果实".into(), raw_artist: "Release - Topic".into(), duration: Some(262.0), source: "Chrome".into(), ..Track::default() };
        (sources.find_lyrics(&track, true, false, true, &Cancel::new()), http)
    }

    #[test]
    fn a_record_without_a_singer_is_looked_up_with_the_one_youtube_names() {
        let record = || answer(200, json!([{ "trackName": "果实", "artistName": "陈粒", "duration": 262, "plainLyrics": "甲\n乙" }]).to_string());
        let found = look(record, true).0.unwrap().unwrap();
        assert_eq!((found.plain_lines.len(), found.reading), (2, Some(Reading { artist: "陳粒".into(), title: "果實".into() })));

        let nothing = || answer(200, "[]");
        let (found, http) = look(nothing, true);
        assert_eq!(found, Ok(None));
        assert!(http.calls.lock().unwrap().iter().any(|url| url.contains("unison") && url.contains(&crate::util::encode_component("陳粒"))), "the word-by-word collections are asked for the singer too");
        assert_eq!(look(record, false).0, Err(Error::Unavailable), "YouTube is down");
        assert_eq!(look(|| answer(500, ""), true).0, Err(Error::Unavailable), "asked again later");
    }

    #[test]
    fn a_job_says_when_the_engine_gets_nothing() {
        use crate::app::{jobs, Event, Job};
        use std::sync::atomic::{AtomicUsize, Ordering};
        static HEARD: std::sync::Mutex<Vec<Option<String>>> = std::sync::Mutex::new(Vec::new());
        struct Refused;
        impl Programs for Refused {
            fn run(&self, _: &Run, _: &dyn Fn() -> bool) -> Result<Vec<u8>, RunError> {
                Err(RunError::Failed("refused".into()))
            }
        }
        let video = AtomicUsize::new(0);
        let http = FakeHttp::new(move |url| {
            if !url.contains("youtube.com/results") {
                return answer(404, "");
            }
            let id = format!("video{}", video.fetch_add(1, Ordering::SeqCst));
            let found = json!({ "videoRenderer": { "videoId": id, "title": { "runs": [{ "text": "果实" }] }, "lengthText": { "simpleText": "4:22" } } });
            let data = json!({ "contents": { "twoColumnSearchResultsRenderer": { "primaryContents": { "sectionListRenderer": { "contents": [{ "itemSectionRenderer": { "contents": [found] } }] } } } } });
            answer(200, format!("<script>var ytInitialData = {data};</script>"))
        });
        let shared = Arc::new(Lrclib::new(http.clone()));
        let sources = Arc::new(Sources { lyrics: LyricsService::new(shared.clone(), None), words: WordLyricsService::new(http.clone(), shared, None), mv: MvSync::with_programs(http, None, None, Arc::new(Refused)) });
        let track = Track { title: "果实".into(), artist: "陳粒".into(), raw_title: "果实".into(), duration: Some(262.0), source: "Chrome".into(), ..Track::default() };
        for n in 1..=3 {
            let job = Job::Lyrics { id: n, cancel: Cancel::new(), track: track.clone(), convert: true, bypass_cache: true, captions: true, picked: None };
            jobs::start(job, sources.clone(), |event| if let Event::EngineTrouble(reason) = event { HEARD.lock().unwrap().push(reason) });
            let started = std::time::Instant::now();
            while HEARD.lock().unwrap().len() < n as usize {
                assert!(started.elapsed().as_secs() < 20, "nothing was said");
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
        assert_eq!(*HEARD.lock().unwrap(), [None, None, Some("refused".to_string())]);
    }

    /// Subtitles, descriptions and word-by-word lyrics all go through this one.
    #[test]
    fn japanese_is_converted_nowhere_and_nothing_is_when_it_is_switched_off() {
        for (written, converted) in [("声が聞こえる\n国境 永遠\n会いたい\n桜の下で", "声が聞こえる\n国境 永遠\n会いたい\n桜の下で"), ("我们的声音", "我們的聲音")] {
            assert_eq!(converter(true)(written), converted);
            assert_eq!(converter(false)(written), written);
        }
    }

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
        assert!(in_order(none, || Err(Error::Unavailable), || Ok(Some(words()))).unwrap().is_some());
        assert_eq!(in_order(none, || Err(Error::Unavailable), no_words), Err(Error::Unavailable));
        assert_eq!(in_order(none, || Err(Error::Cancelled), || panic!()), Err(Error::Cancelled));
        assert_eq!(in_order(|| Err(Error::Failed("x".into())), || panic!(), || panic!()), Err(Error::Failed("x".into())));
    }
}

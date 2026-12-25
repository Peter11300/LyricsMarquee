//! Lyrics that say when every single word is sung, for colouring them one after another.
//!
//! Sources, in this order (all three allow use by an open-source app; see SECURITY.md):
//!   amll    github.com/amll-dev/amll-ttml-db   the index is downloaded and searched on this computer
//!   lrclib  lrclib.net                         `lyricsfile` of records marked hasWordSync
//!   unison  unison.betterlyrics.org            must be credited together with the submitter

pub mod files;
pub mod fit;
#[cfg(test)]
mod tests;

use crate::chinese::is_japanese;
use crate::http::{Http, Request, Response};
use crate::lyrics_service::{normalize_for_compare, regex, score_candidate, Candidate, Lrclib, Query};
use crate::track_parser::name_variants;
use crate::types::{Cancel, Credit, Error, Line, Lyrics, Reading, Track};
use crate::util::{clock_ms, encode_component, is_fresh, js_round, now_ms, query_string, sha1_hex};
use files::{parse_lyricsfile, parse_ttml};
use fit::{convert_line, fit_lines, with_breaks};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const AMLL_BASE: &str = "https://raw.githubusercontent.com/amll-dev/amll-ttml-db/main";
const UNISON_BASE: &str = "https://unison.betterlyrics.org";
const TIMEOUT: Duration = Duration::from_secs(10);
const INDEX_FILE: &str = "amll-index.json";
const INDEX_MAX_AGE_MS: f64 = 24.0 * 3600e3;
const INDEX_RETRY_MS: f64 = 15.0 * 60e3; // when it could not be downloaded
const INDEX_MAX_BYTES: u64 = 20 * 1024 * 1024; // 2 MB in 2026
const LYRICS_MAX_BYTES: u64 = 1024 * 1024; // the longest seen are 0.1 MB
const LOOKUP_BUDGET: Duration = Duration::from_secs(12); // all sources together
const CACHE_MAX_AGE_MS: f64 = 7.0 * 24.0 * 3600e3; // corrections and removals at the sources must reach us
const MIN_SCORE: f64 = 70.0;
const MAX_TRIES: usize = 3; // versions of one song looked at per source

/// One entry of the AMLL song list: file, names, artists.
type Song = (String, Vec<String>, Vec<String>);

#[derive(Serialize, Deserialize)]
struct StoredIndex {
    #[serde(rename = "checkedAt")]
    checked_at: f64,
    #[serde(default)]
    etag: String,
    songs: Vec<Song>,
}

struct Index {
    checked_at: f64,
    songs: Vec<Song>,
    by_name: HashMap<String, Vec<usize>>,
}

#[derive(Default)]
struct IndexState {
    index: Option<Arc<Index>>,
    failed_at: f64,
}

#[derive(Clone, Serialize, Deserialize)]
struct Found {
    lines: Vec<Line>,
    credit: Option<Credit>,
    source: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WordLyrics {
    pub lines: Vec<Line>,
    pub credit: Option<Credit>,
    pub source: String,
}

/// `None` when the row is not a song: one unreadable entry does not spoil the list.
fn read_index_row(row: &str) -> Option<Song> {
    let row: Value = serde_json::from_str(row).ok()?;
    let texts = |name: &str| {
        let entry = row["metadata"].as_array()?.iter().rfind(|pair| pair[0] == name)?;
        let list: Option<Vec<String>> = entry[1].as_array()?.iter().map(|x| x.as_str().map(String::from)).collect();
        list.filter(|l| !l.is_empty())
    };
    let file = row["rawLyricFile"].as_str().filter(|f| regex!(r"^[0-9A-Za-z_-]+\.ttml$").is_match(f))?;
    Some((file.into(), texts("musicName")?, texts("artists")?))
}

fn normalized_names<'a>(names: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut seen = HashSet::new();
    names.flat_map(name_variants).map(|n| normalize_for_compare(&n)).filter(|n| !n.is_empty() && seen.insert(n.clone())).collect()
}

pub struct WordLyricsService {
    http: Arc<dyn Http>,
    lrclib: Arc<Lrclib>,
    cache_dir: Option<PathBuf>,
    index: Mutex<IndexState>,
}

/// One lookup.
struct Search<'a> {
    query: Query,
    cancel: &'a Cancel,
    deadline: Instant,
}

impl Search<'_> {
    fn time_left(&self) -> Result<Duration, Error> {
        self.cancel.check()?;
        let left = self.deadline.saturating_duration_since(Instant::now());
        if left.is_zero() { Err(Error::Failed("Took too long".into())) } else { Ok(left.min(TIMEOUT)) }
    }
}

impl WordLyricsService {
    pub fn new(http: Arc<dyn Http>, lrclib: Arc<Lrclib>, cache_dir: Option<PathBuf>) -> Self {
        Self { http, lrclib, cache_dir, index: Mutex::new(IndexState { index: None, failed_at: f64::NEG_INFINITY }) }
    }

    fn get(&self, request: Request, cancel: &Cancel) -> Result<Response, Error> {
        let answer = self.http.send(&request, cancel)?;
        if !answer.ok() && answer.status != 404 && answer.status != 304 {
            return Err(Error::Failed(format!("HTTP {}", answer.status)));
        }
        Ok(answer)
    }

    fn get_lyrics(&self, url: String, search: &Search) -> Result<Option<String>, Error> {
        let answer = self.get(Request::get(url).max_bytes(LYRICS_MAX_BYTES).timeout(search.time_left()?), search.cancel)?;
        Ok(answer.ok().then(|| answer.text()))
    }

    /// `None`: not there yet, or damaged, so it is downloaded again.
    fn read_json<T: serde::de::DeserializeOwned>(&self, name: &str) -> Option<T> {
        serde_json::from_slice(&std::fs::read(self.cache_dir.as_ref()?.join(name)).ok()?).ok()
    }

    fn write_json(&self, name: &str, value: &impl Serialize) {
        if let (Some(dir), Ok(text)) = (&self.cache_dir, serde_json::to_vec(value)) {
            let _ = std::fs::create_dir_all(dir).and_then(|_| std::fs::write(dir.join(name), text)); // only a cache
        }
    }

    /// The list of all AMLL songs, about a day old. Not tied to one song, so changing the song does not cancel it; the
    /// next lookup waits at the lock for the download that is already going on.
    fn load_index(&self) -> Result<Arc<Index>, Error> {
        let mut state = self.index.lock().unwrap_or_else(|e| e.into_inner());
        let failed_lately = now_ms() - state.failed_at < INDEX_RETRY_MS;
        match &state.index {
            Some(index) if failed_lately || is_fresh(index.checked_at, INDEX_MAX_AGE_MS) => return Ok(index.clone()),
            None if failed_lately => return Err(Error::Failed("The AMLL song list could not be downloaded".into())),
            _ => {}
        }
        let old = self.read_json::<StoredIndex>(INDEX_FILE).filter(|s| !s.songs.is_empty());
        let list = match old {
            Some(old) if is_fresh(old.checked_at, INDEX_MAX_AGE_MS) => old,
            old => match self.download_index(old.as_ref()) {
                Ok(fresh) => {
                    self.write_json(INDEX_FILE, &fresh);
                    fresh
                }
                Err(err) => {
                    state.failed_at = now_ms();
                    old.ok_or(err)? // an older list is better than none
                }
            },
        };
        let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, song) in list.songs.iter().enumerate() {
            for name in normalized_names(song.1.iter().map(String::as_str)) {
                by_name.entry(name).or_default().push(i);
            }
        }
        let index = Arc::new(Index { checked_at: list.checked_at, songs: list.songs, by_name });
        state.index = Some(index.clone());
        Ok(index)
    }

    fn download_index(&self, old: Option<&StoredIndex>) -> Result<StoredIndex, Error> {
        let mut request = Request::get(format!("{AMLL_BASE}/metadata/raw-lyrics-index.jsonl")).max_bytes(INDEX_MAX_BYTES).timeout(TIMEOUT);
        if let Some(old) = old.filter(|o| !o.etag.is_empty()) {
            request = request.header("If-None-Match", &old.etag);
        }
        let answer = self.get(request, &Cancel::new())?;
        if let (304, Some(old)) = (answer.status, old) {
            return Ok(StoredIndex { checked_at: clock_ms(), etag: old.etag.clone(), songs: old.songs.clone() });
        }
        let songs: Vec<Song> = if answer.ok() { answer.text().split('\n').filter_map(read_index_row).collect() } else { Vec::new() };
        // A login page, an error page or half a file
        if songs.is_empty() || old.is_some_and(|o| songs.len() * 2 < o.songs.len()) {
            return Err(Error::Failed("Not the AMLL song list".into()));
        }
        Ok(StoredIndex { checked_at: clock_ms(), etag: answer.header("etag").unwrap_or("").into(), songs })
    }

    fn from_amll(&self, search: &Search) -> Result<Vec<Found>, Error> {
        let index = self.load_index()?;
        search.cancel.check()?;
        let query = &search.query;
        let titles = normalized_names(std::iter::once(query.title.as_str()).chain(query.alternates.iter().map(|a| a.title.as_str())));
        let mut seen = HashSet::new();
        let songs = titles.iter().filter_map(|name| index.by_name.get(name)).flatten().filter(|i| seen.insert(**i)).map(|i| &index.songs[*i]);
        let mut ranked: Vec<(&str, f64)> = songs.map(|(file, names, artists)| {
            let candidates = names.iter().flat_map(|track_name| artists.iter().map(move |artist_name| Candidate { track_name, artist_name, has_synced: true, ..Candidate::default() }));
            (file.as_str(), candidates.map(|c| score_candidate(&c, query)).fold(f64::NEG_INFINITY, f64::max))
        }).filter(|(_, score)| *score >= MIN_SCORE).collect();
        let submitted_at = |file: &str| file.split(|c: char| !c.is_ascii_digit()).next().and_then(|n| n.parse::<f64>().ok()).unwrap_or(0.0);
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(submitted_at(b.0).total_cmp(&submitted_at(a.0))));
        ranked.truncate(MAX_TRIES);
        let files: Vec<Result<Option<String>, Error>> = std::thread::scope(|scope| {
            let running: Vec<_> = ranked.iter().map(|(file, _)| scope.spawn(move || self.get_lyrics(format!("{AMLL_BASE}/raw-lyrics/{file}"), search))).collect();
            running.into_iter().map(|t| t.join().unwrap_or(Err(Error::Failed("panic".into())))).collect()
        });
        files.into_iter().map(|text| Ok(Found { lines: parse_ttml(&text?.unwrap_or_default()), credit: None, source: "amll".into() })).collect()
    }

    fn from_lrclib(&self, search: &Search) -> Result<Vec<Found>, Error> {
        let query = &search.query;
        let params = query_string(&[("track_name", &query.title), ("artist_name", &query.artist)]);
        let records = self.lrclib.fetch(&format!("search?{params}"), search.time_left()?, search.cancel)?;
        let records = records.as_ref().and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
        Ok(records.iter().filter(|r| r["hasWordSync"].as_bool() == Some(true))
            .filter(|r| score_candidate(&Candidate { has_synced: true, ..Candidate::from_record(r) }, query) >= MIN_SCORE)
            .map(|r| Found { lines: parse_lyricsfile(r["lyricsfile"].as_str().unwrap_or("")), credit: None, source: "lrclib".into() }).collect())
    }

    fn from_unison(&self, search: &Search) -> Result<Vec<Found>, Error> {
        let query = &search.query;
        let params = query_string(&[("song", &query.title), ("artist", &query.artist)]);
        let Some(text) = self.get_lyrics(format!("{UNISON_BASE}/lyrics?{params}"), search)? else { return Ok(Vec::new()) };
        let answer: Value = serde_json::from_str(&text)?;
        let data = &answer["data"];
        let text_of = |value: &Value| value.as_str().unwrap_or("").to_string();
        let (song, artist) = (text_of(&data["song"]), text_of(&data["artist"]));
        let candidate = Candidate { track_name: &song, artist_name: &artist, has_synced: true, ..Candidate::default() };
        if data["format"] != "ttml" || score_candidate(&candidate, query) < MIN_SCORE {
            return Ok(Vec::new());
        }
        let (name, key) = (text_of(&data["submitter"]["displayName"]), text_of(&data["submitter"]["keyId"]));
        // Wording and links as their terms ask for
        let credit = Credit {
            text: if name.is_empty() { "Lyrics from Unison".into() } else { format!("Lyrics from Unison · submitted by {name}") },
            url: format!("{UNISON_BASE}/song/{}", encode_component(&text_of(&data["videoId"]))),
            submitter_url: if key.is_empty() { String::new() } else { format!("{UNISON_BASE}/curator/{}", encode_component(&key)) },
        };
        Ok(vec![Found { lines: parse_ttml(&text_of(&data["lyrics"])), credit: Some(credit), source: "unison".into() }])
    }

    /// `convert` is told whether the song is Japanese. `base` = the line lyrics that were found, if any. `None` = no source has the words; `Error::Unavailable` = none
    /// found, but a source could not be asked.
    pub fn find(&self, track: &Track, base: Option<&Lyrics>, bypass_cache: bool, convert: &dyn Fn(&str, bool) -> String, cancel: &Cancel) -> Result<Option<WordLyrics>, Error> {
        let mut query = Query::new(track);
        if let Some(base) = base.filter(|b| !b.track_name.is_empty()) {
            let reading = Reading { title: base.track_name.clone(), artist: base.artist_name.clone() };
            if !query.alternates.contains(&reading) {
                query.alternates.push(reading);
            }
        }
        if query.title.is_empty() || query.artist.is_empty() {
            return Ok(None);
        }

        let present = |found: &Found| {
            // Not every line of a Japanese song shows that it is Japanese
            let is_japanese = is_japanese(&found.lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n"));
            let convert: &dyn Fn(&str) -> String = &|text| convert(text, is_japanese);
            let mut lines: Vec<Line> = with_breaks(fit_lines(&found.lines, base, query.duration)?).iter().map(|l| convert_line(l, convert)).collect();
            if let (Some(credit), Some(end)) = (&found.credit, lines.last().and_then(|l| l.end)) {
                lines.push(Line { time: end + 0.5, end: Some(end + 5.0), text: credit.text.clone(), words: None });
            }
            Some(WordLyrics { lines, credit: found.credit.clone(), source: found.source.clone() })
        };

        let id = format!("{}::{}::{}", query.artist, query.title, js_round(query.duration.unwrap_or(0.0) / 10.0)).to_lowercase();
        let cache_name = format!("words-v1-{}.json", sha1_hex(&id));
        // "None" may only mean that nothing fits these line lyrics; with better ones it is worth asking again
        let checked_with = sha1_hex(&serde_json::to_string(base.map_or(&[][..], |b| &b.synced_lines))?);
        let cached = if bypass_cache { None } else { self.read_json::<Value>(&cache_name) };
        if let Some(cached) = cached.filter(|c| c["savedAt"].as_f64().is_some_and(|at| is_fresh(at, CACHE_MAX_AGE_MS))) {
            if cached["found"].is_null() && cached["checkedWith"] == checked_with.as_str() {
                return Ok(None);
            }
            // Written by another version, or damaged: asked for again
            if let Some(shown) = serde_json::from_value::<Found>(cached["found"].clone()).ok().as_ref().and_then(present) {
                return Ok(Some(shown));
            }
        }

        let search = Search { query: query.clone(), cancel, deadline: Instant::now() + LOOKUP_BUDGET };
        let mut is_complete = true;
        for ask in [Self::from_amll, Self::from_lrclib, Self::from_unison] {
            let answer = ask(self, &search);
            cancel.check()?;
            let Ok(candidates) = answer else {
                is_complete = false; // a source that is down only means: ask the next one
                continue;
            };
            for found in candidates {
                if let Some(shown) = present(&found) {
                    self.write_json(&cache_name, &json!({ "savedAt": clock_ms(), "found": found }));
                    return Ok(Some(shown));
                }
            }
        }
        if !is_complete {
            return Err(Error::Unavailable);
        }
        self.write_json(&cache_name, &json!({ "savedAt": clock_ms(), "found": null, "checkedWith": checked_with }));
        Ok(None)
    }
}

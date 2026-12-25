//! Lyrics from LRCLIB: asks for the readings of a video title and picks the record that fits.
//!
//! Only add another source when its terms allow it: NetEase Cloud Music and QQ Music, used up to 1.3.0, do not.

use crate::chinese::{is_japanese, to_simplified, to_traditional_chars, to_traditional_in};
use crate::http::{Http, Request};
use crate::picks::has_lyrics;
use crate::title_cleaner::strip_noise;
use crate::track_parser::{artist_variants, is_cover_title, is_label_channel, name_variants};
use crate::types::{Cancel, Error, Line, Lyrics, Reading, Track};
use crate::util::{first_chars, js_len, js_round, js_trim, now_ms, query_string, sha1_hex};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use unicode_normalization::UnicodeNormalization;

const LRCLIB_BASE: &str = "https://lrclib.net/api";
const LRCLIB_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_LRCLIB_FAILURES: u32 = 2; // then it is treated as down for this song
const LRCLIB_AT_ONCE: usize = 4; // for the last resort, when the song is probably nowhere
const MAX_LRCLIB_SEARCHES: usize = 12;
const QUICK_PAIRS: usize = 2; // readings of the title asked for one after the other; the rest goes out LRCLIB_AT_ONCE
const MAX_SHORT_SEARCHES: usize = 4; // the other readings need their turn
const COMMON_NAME: usize = 3; // letters
const CONFIDENT_SCORE: f64 = 95.0;
const GOOD_SCORE: f64 = 70.0;
const MIN_SCORE: f64 = 30.0;
/// Far more than any song has. Anybody can send lyrics to LRCLIB.
pub(crate) const MAX_LINES: usize = 2000;
const MAX_LINE_CHARS: usize = 500;
const MAX_VERSIONS: usize = 20; // for the user to choose from
const MAX_PICKED_BYTES: usize = 512 * 1024;

macro_rules! regex {
    ($pattern:expr) => {{
        static RE: ::std::sync::LazyLock<::regex::Regex> = ::std::sync::LazyLock::new(|| ::regex::Regex::new($pattern).expect("fixed pattern"));
        &*RE
    }};
}
pub(crate) use regex;

fn shortened(text: &str) -> String {
    text.chars().take(MAX_LINE_CHARS).collect()
}

/// LRC text -> lines sorted by time.
pub fn parse_lrc(text: &str) -> Vec<Line> {
    let tag = regex!(r"\[([0-9]{1,3}):([0-9]{2})(?:[.:]([0-9]{1,3}))?\]");
    let word_tag = regex!(r"<[0-9]{1,3}:[0-9]{2}(?:[.:][0-9]{1,3})?>");
    let mut entries: Vec<Line> = Vec::new();
    for row in text.split('\n').map(js_trim) {
        let times: Vec<f64> = tag.captures_iter(row).map(|m| {
            let number = |i: usize| m.get(i).map_or(0.0, |d| d.as_str().parse::<f64>().unwrap_or(0.0));
            let fraction = m.get(3).map_or(0.0, |d| number(3) / 10f64.powi(d.len() as i32));
            number(1) * 60.0 + number(2) + fraction
        }).collect();
        if times.is_empty() {
            continue;
        }
        let plain = tag.replace_all(row, "");
        let plain = word_tag.replace_all(&plain, "");
        let text = shortened(js_trim(&plain));
        entries.extend(times.into_iter().take(MAX_LINES - entries.len()).map(|time| Line { time, text: text.clone(), ..Line::default() }));
    }
    entries.sort_by(|a, b| a.time.total_cmp(&b.time));
    entries.dedup_by(|next, kept| next.text.is_empty() && kept.text.is_empty());
    entries
}

/// Only what makes two names different: no case, no spaces, no punctuation, no 簡體／繁體.
pub fn normalize_for_compare(text: &str) -> String {
    to_simplified(text).nfkc().collect::<String>().to_lowercase().chars()
        .map(|c| if c == '妳' { '你' } else { c })
        .filter(|c| !is_js_space_or_mark(*c)).collect()
}

fn is_js_space_or_mark(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_whitespace() || c == '\u{b}' || c.is_ascii_punctuation();
    }
    crate::util::is_js_space(c) || (!c.is_alphanumeric() && regex!(r"^[\p{P}\p{S}]").is_match(c.encode_utf8(&mut [0; 4])))
}

fn best_similarity(candidates: &[String], queries: &[String]) -> f64 {
    let mut best = 0.0f64;
    for c in candidates {
        for q in queries {
            if c == q {
                return 1.0;
            }
            let (a, b) = (js_len(c), js_len(q));
            if a >= 2 && b >= 2 && (c.contains(q.as_str()) || q.contains(c.as_str())) {
                best = best.max(0.55 + a.min(b) as f64 / a.max(b) as f64 * 0.35);
            }
        }
    }
    best
}

fn normalize_all(names: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    names.iter().map(|n| normalize_for_compare(n)).filter(|n| !n.is_empty() && seen.insert(n.clone())).collect()
}

fn title_similarity(candidate: &str, query: &str) -> f64 {
    best_similarity(&normalize_all(&name_variants(candidate)), &normalize_all(&name_variants(query)))
}

fn artist_similarity(candidate: &str, query: &str) -> f64 {
    best_similarity(&normalize_all(&artist_variants(candidate)), &normalize_all(&artist_variants(query)))
}

/// Long enough to be meaningful when found inside a longer text.
fn is_distinctive(norm: &str) -> bool {
    js_len(norm) >= if norm.is_ascii() { 4 } else { 2 }
}

/// Is this singer / song written somewhere in the video title or channel name?
fn is_in_context(names: &[String], context: &str) -> bool {
    !context.is_empty() && normalize_all(names).iter().any(|n| is_distinctive(n) && context.contains(n.as_str()))
}

const SAME_RECORDING_SEC: f64 = 4.0;
const COVER_TOLERANCE_SEC: f64 = 12.0; // a cover keeps the song but rarely the exact length

/// What a lookup knows about the track.
#[derive(Clone, Debug, Default)]
pub struct Query {
    pub title: String,
    pub artist: String,
    pub duration: Option<f64>,
    pub alternates: Vec<Reading>,
    /// What the video itself says, to check candidates against.
    pub context: String,
    pub search_text: String,
    pub is_cover: bool,
    pub uploader: String,
}

impl Query {
    pub fn new(track: &Track) -> Self {
        let has_raw = !track.raw_title.is_empty();
        Self {
            title: track.title.clone(),
            artist: track.artist.clone(),
            duration: track.duration.filter(|d| *d > 0.0),
            alternates: track.alternates.clone(),
            // A manual search is the user's own words: typing only the song name must accept any singer
            context: if has_raw && !track.is_manual { normalize_for_compare(&format!("{} {}", track.raw_title, track.raw_artist)) } else { String::new() },
            search_text: if has_raw { first_chars(&strip_noise(&track.raw_title), 60).into() } else { String::new() },
            is_cover: is_cover_title(&track.raw_title),
            uploader: if track.is_manual { String::new() } else { track.raw_artist.clone() },
        }
    }

    /// The first reading of the title, then the others.
    fn pairs(&self) -> Vec<Reading> {
        let first = Reading { artist: self.artist.clone(), title: self.title.clone() };
        std::iter::once(first).chain(self.alternates.iter().cloned()).filter(|p| !p.title.is_empty()).collect()
    }
}

/// A record from a lyrics database, as far as it matters for judging it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Candidate<'a> {
    pub track_name: &'a str,
    pub artist_name: &'a str,
    pub duration: Option<f64>,
    pub has_synced: bool,
    pub has_plain: bool,
    pub instrumental: bool,
}

fn text_of<'a>(record: &'a Value, key: &str) -> &'a str {
    record[key].as_str().unwrap_or("")
}

fn duration_of(record: &Value) -> Option<f64> {
    record["duration"].as_f64().filter(|d| *d > 0.0)
}

impl<'a> Candidate<'a> {
    pub fn from_record(record: &'a Value) -> Self {
        Self {
            track_name: text_of(record, "trackName"),
            artist_name: text_of(record, "artistName"),
            duration: duration_of(record),
            has_synced: !js_trim(text_of(record, "syncedLyrics")).is_empty(),
            has_plain: !js_trim(text_of(record, "plainLyrics")).is_empty(),
            instrumental: record["instrumental"].as_bool().unwrap_or(false),
        }
    }
}

/// How well one reading of the title fits the names of the record, `None` when it is another song.
fn score_pair(candidate: &Candidate, query: &Query, pair: &Reading, pairs: &[Reading], artist_in_context: bool, duration_diff: Option<f64>) -> Option<f64> {
    let title_sim = title_similarity(candidate.track_name, &pair.title);
    if title_sim < 0.5 {
        return None;
    }
    // The "title" is this singer's name: we misread the video title, so any of their songs would seem to match
    if artist_similarity(candidate.artist_name, &pair.title) >= 0.9 && normalize_for_compare(candidate.track_name) != normalize_for_compare(candidate.artist_name) {
        return None;
    }
    // "我們" inside "如果我們不曾相遇" is another song unless the length says otherwise
    if title_sim < 0.73 && duration_diff.is_none_or(|d| d > SAME_RECORDING_SEC) {
        return None;
    }
    let score = js_round(title_sim * 50.0);
    let artist = if pair.artist.is_empty() { &query.artist } else { &pair.artist };
    let artist_sim = if artist.is_empty() { 0.0 } else { artist_similarity(candidate.artist_name, artist) };
    if artist_sim >= 0.9 || artist_in_context {
        return Some(score + 35.0);
    }
    if artist_sim >= 0.5 {
        return Some(score + 20.0);
    }
    if artist.is_empty() && query.context.is_empty() {
        return Some(score);
    }
    // Another singer: only the same, distinctive title with the same length (or an unknown one)
    let title_is_a_singer = pairs.iter().any(|p| !p.artist.is_empty() && artist_similarity(&p.artist, &pair.title) >= 0.9);
    let same_length = match duration_diff {
        None => query.duration.is_none(),
        Some(diff) => diff <= if query.is_cover { COVER_TOLERANCE_SEC } else { SAME_RECORDING_SEC },
    };
    let fits = title_sim >= 0.95 && js_len(&normalize_for_compare(&pair.title)) >= 4 && !title_is_a_singer && same_length;
    Some(if fits { score - 15.0 } else { -50.0 })
}

/// Judges strictly: a wrong lyric is worse than none. The title must match one of the readings of the video title, and
/// the singer must match that reading, be written in the video title / channel, or the recording must be equally long
/// (a cover uploaded by someone else). Below zero = another song.
pub fn score_candidate(candidate: &Candidate, query: &Query) -> f64 {
    if !candidate.has_synced && !candidate.has_plain && !candidate.instrumental {
        return -100.0;
    }
    let pairs = query.pairs();
    let duration_diff = query.duration.zip(candidate.duration).map(|(a, b)| (a - b).abs());
    let artist_in_context = is_in_context(&artist_variants(candidate.artist_name), &query.context);
    let mut score = pairs.iter().filter_map(|pair| score_pair(candidate, query, pair, &pairs, artist_in_context, duration_diff)).fold(-100.0, f64::max);

    // Titles we could not take apart: both names are written in the title, in whatever order
    if score < 0.0 && artist_in_context && is_in_context(&[candidate.track_name.into()], &query.context) && artist_similarity(candidate.artist_name, candidate.track_name) < 0.5 {
        score = 70.0;
    }
    if score < 0.0 {
        return score;
    }
    score += if candidate.has_synced { 30.0 } else if candidate.has_plain { 12.0 } else { 0.0 };

    let version = regex!(r"(?i)live|remix|instrumental|karaoke|伴奏|现场|現場|纯音乐|純音樂|dj[\s\x{FEFF}]|sped\s*up|slowed|acoustic");
    if let Some(note) = version.find(candidate.track_name) {
        if !query.context.is_empty() && !query.context.contains(&normalize_for_compare(note.as_str())) {
            score -= 12.0;
        }
    }
    // A big difference is no bad sign: music videos often have intros and outros
    score + match duration_diff {
        Some(d) if d <= 4.0 => 20.0,
        Some(d) if d <= 12.0 => 10.0,
        Some(d) if d <= 30.0 => 4.0,
        _ => 0.0,
    }
}

type Convert<'a> = &'a dyn Fn(&str) -> String;

/// "A - B" does not say which one is the singer, and some titles cannot be taken apart at all, but the record that was
/// found knows both names. `None` when the first reading was right.
pub fn correct_reading(record: &Value, query: &Query, convert: Convert) -> Option<Reading> {
    let (track_name, artist_name) = (text_of(record, "trackName"), text_of(record, "artistName"));
    if js_trim(track_name).is_empty() || js_trim(artist_name).is_empty() {
        return None; // a file of the user may have only one of them
    }
    let all_singers = normalize_for_compare(artist_name);
    // Some records are copied from a video title themselves: "RADWIMPS - KANATAHALUKA [Official Music Video]"
    let stripped = strip_noise(track_name);
    let found = if stripped.is_empty() { track_name } else { &stripped };
    let song = match found.split_once(" - ") {
        Some((singer, rest)) if is_in_context(&[singer.into()], &all_singers) => rest,
        _ => found,
    };
    let song_start = regex!(r"[\s\x{FEFF}]+-[\s\x{FEFF}]+").split(song).next().unwrap_or(song);
    let title_fits = |title: &str| [song, track_name, song_start].iter().any(|s| title_similarity(s, title) >= 0.9);
    let singer_fits = |artist: &str| artist_similarity(artist_name, artist) >= 0.9 || is_in_context(&artist_variants(artist), &all_singers);
    let same_singer = singer_fits(&query.artist);
    let same_title = title_fits(&query.title);
    if same_title && same_singer {
        return None;
    }

    // Another singer but the right song is a cover, unless the "singer" is only the label that uploaded it
    let is_uploader = normalize_for_compare(&query.artist) == normalize_for_compare(&query.uploader) && is_label_channel(&query.uploader);
    let named_in_title = is_in_context(&artist_variants(artist_name), &query.context);
    if same_title && !query.artist.is_empty() && !is_uploader && (query.is_cover || !named_in_title) {
        return None;
    }

    // As written in the video title when one of the other readings fits, otherwise as the database writes it
    if let Some(right) = query.alternates.iter().find(|p| !p.artist.is_empty() && title_fits(&p.title) && singer_fits(&p.artist)) {
        return Some(right.clone());
    }
    if !same_singer && !named_in_title {
        // "《動畫名》 AIZO 中文翻唱 Cover by 計畫通行": the uploader sings, the record knows which words are the song
        let is_cover_of_it = query.is_cover && !query.artist.is_empty() && is_in_context(&[song.into()], &query.context);
        return is_cover_of_it.then(|| Reading { artist: query.artist.clone(), title: convert(song) });
    }
    let names = name_variants(song);
    let written = names.iter().find(|name| is_in_context(std::slice::from_ref(name), &query.context)).or(names.first()).map_or("", String::as_str);
    Some(Reading {
        artist: if same_singer { query.artist.clone() } else { convert(artist_name) },
        title: if same_title { query.title.clone() } else { convert(written) },
    })
}

pub fn format_lyrics(record: &Value, convert: Convert) -> Lyrics {
    let converted = |key| Some(text_of(record, key)).filter(|t| !t.is_empty()).map(convert).unwrap_or_default();
    Lyrics {
        track_name: converted("trackName"),
        artist_name: converted("artistName"),
        duration: duration_of(record),
        instrumental: record["instrumental"].as_bool().unwrap_or(false),
        synced_lines: parse_lrc(&converted("syncedLyrics")),
        plain_lines: converted("plainLyrics").split('\n').map(js_trim).filter(|l| !l.is_empty()).take(MAX_LINES).map(shortened).collect(),
        ..Lyrics::default()
    }
}

fn present(record: &Value, query: &Query, convert_traditional: bool) -> Lyrics {
    // The names of a Japanese song do not show that they are Japanese
    let has_translation = record["isJapanese"] == true; // " / " and Chinese behind the lines, see `lrc_file`
    let is_japanese = has_translation || ["syncedLyrics", "plainLyrics"].iter().any(|key| is_japanese(text_of(record, key)));
    let convert: Convert = &|s| match convert_traditional {
        true if has_translation => s.split(" / ").map(|part| to_traditional_in(part, true)).collect::<Vec<_>>().join(" / "),
        true => to_traditional_in(s, is_japanese),
        false => s.to_string(),
    };
    Lyrics { reading: correct_reading(record, query, convert), ..format_lyrics(record, convert) }
}

/// What the user chose for this song, a version of `versions` or a file.
pub fn present_picked(record: &Value, track: &Track, convert_traditional: bool) -> Lyrics {
    Lyrics { is_picked: true, ..present(record, &Query::new(track), convert_traditional) }
}

/// Only what is needed to show it, as it is kept when the user chooses it. `None` when there is nothing to show.
fn reduced(record: &Value) -> Option<Value> {
    let has_times = !parse_lrc(text_of(record, "syncedLyrics")).is_empty();
    let lyrics = if has_times { "syncedLyrics" } else { "plainLyrics" };
    let small = json!({
        "id": record["id"], "trackName": record["trackName"], "artistName": record["artistName"], "albumName": record["albumName"],
        "duration": record["duration"], "instrumental": record["instrumental"].as_bool().unwrap_or(false), lyrics: text_of(record, lyrics),
    });
    (has_lyrics(&small) && text_of(record, lyrics).len() <= MAX_PICKED_BYTES).then_some(small)
}

/// LRCLIB itself. Shared by everything that asks it, because it limits how often one computer may ask.
pub struct Lrclib {
    http: Arc<dyn Http>,
    rate_limit_until: Mutex<f64>,
}

impl Lrclib {
    pub fn new(http: Arc<dyn Http>) -> Self {
        Self { http, rate_limit_until: Mutex::new(0.0) }
    }

    /// `None` = LRCLIB does not have it.
    pub fn fetch(&self, path_and_query: &str, timeout: Duration, cancel: &Cancel) -> Result<Option<Value>, Error> {
        if now_ms() < *self.rate_limit_until.lock().unwrap() {
            return Err(Error::RateLimited);
        }
        let request = Request::get(format!("{LRCLIB_BASE}/{path_and_query}")).header("Accept", "application/json").timeout(timeout.min(LRCLIB_TIMEOUT));
        let answer = self.http.send(&request, cancel)?;
        match answer.status {
            404 => Ok(None),
            429 => {
                let wait = answer.header("retry-after").and_then(|h| h.trim().parse::<f64>().ok()).unwrap_or(15.0).clamp(5.0, 60.0);
                *self.rate_limit_until.lock().unwrap() = now_ms() + wait * 1000.0;
                Err(Error::RateLimited)
            }
            _ if !answer.ok() => Err(Error::Failed(format!("LRCLIB HTTP {}", answer.status))),
            _ => answer.json().map(Some),
        }
    }
}

pub struct LyricsService {
    lrclib: Arc<Lrclib>,
    cache_dir: Option<PathBuf>,
    /// Songs that no source has. Forgotten when the program ends: they may be added any day.
    not_found: Mutex<HashSet<String>>,
}

/// One lookup: what was asked so far and the best answer.
struct Lookup<'a> {
    lrclib: &'a Lrclib,
    cancel: &'a Cancel,
    query: Query,
    best: Option<Value>,
    best_score: f64,
    searches: usize,
    failures: u32,
    /// LRCLIB is worth asking.
    is_reachable: bool,
}

impl Lookup<'_> {
    fn note_failure(&mut self, err: Error) -> Result<(), Error> {
        self.cancel.check()?;
        self.failures += 1;
        if err == Error::RateLimited || self.failures >= MAX_LRCLIB_FAILURES {
            self.is_reachable = false;
        }
        Ok(())
    }

    fn consider(&mut self, record: &Value, bonus: f64) {
        let score = score_candidate(&Candidate::from_record(record), &self.query) + bonus;
        if score > self.best_score {
            self.best_score = score;
            self.best = Some(record.clone());
        }
    }

    fn has_synced_of(&self, score: f64) -> bool {
        self.best_score >= score && self.best.as_ref().is_some_and(|r| !text_of(r, "syncedLyrics").is_empty())
    }

    fn take_answer(&mut self, answer: Result<Option<Value>, Error>) -> Result<(), Error> {
        let items = match answer {
            Ok(value) => value.and_then(|v| v.as_array().cloned()).unwrap_or_default(),
            Err(err) => return self.note_failure(err),
        };
        // Same name and length, different singers: the singer most records agree on
        let names: Vec<(String, String)> = items.iter().map(|r| (normalize_for_compare(text_of(r, "artistName")), normalize_for_compare(text_of(r, "trackName")))).collect();
        for (item, name) in items.iter().zip(&names) {
            let agreeing = names.iter().filter(|other| *other == name).count();
            self.consider(item, agreeing.min(5) as f64 / 10.0);
        }
        Ok(())
    }

    fn search(&mut self, texts: &[String], good_enough: f64, at_once: usize) -> Result<(), Error> {
        let mut rest = texts;
        while !rest.is_empty() && self.is_reachable && self.searches < MAX_LRCLIB_SEARCHES {
            let (batch, later) = rest.split_at(at_once.min(MAX_LRCLIB_SEARCHES - self.searches).min(rest.len()));
            rest = later;
            self.searches += batch.len();
            for answer in ask_all(self.lrclib, batch, self.cancel) {
                self.take_answer(answer)?;
            }
            if self.has_synced_of(good_enough) {
                break;
            }
        }
        Ok(())
    }
}

fn ask_all(lrclib: &Lrclib, texts: &[String], cancel: &Cancel) -> Vec<Result<Option<Value>, Error>> {
    let ask = |q: &str| lrclib.fetch(&format!("search?{}", query_string(&[("q", q)])), LRCLIB_TIMEOUT, cancel);
    std::thread::scope(|scope| {
        let running: Vec<_> = texts.iter().map(|q| scope.spawn(move || ask(q))).collect();
        running.into_iter().map(|t| t.join().unwrap_or(Err(Error::Failed("panic".into())))).collect()
    })
}

/// LRCLIB looks for records with all the words, so their order and the signs between them make no other question.
fn words_of(text: &str) -> String {
    let lower = text.to_lowercase();
    let mut words: Vec<&str> = lower.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    words.sort_unstable();
    words.join(" ")
}

/// One search per reading of the title, in both scripts (LRCLIB does not match 簡體 with 繁體).
fn search_texts(pairs: &[Reading], seen: &mut HashSet<String>) -> Vec<String> {
    pairs.iter().filter(|p| !p.title.is_empty()).flat_map(|p| {
        let text = js_trim(&format!("{} {}", p.artist, p.title)).to_string();
        [to_simplified(&text), to_traditional_chars(&text)].into_iter().fold(vec![text], |mut all, t| { all.push(t); all })
    }).filter(|q| !q.is_empty() && seen.insert(words_of(q))).collect()
}

/// "多年後 Years Later - 緯來戲劇台": a record has only one of the names, and LRCLIB does not find it when asked for more
/// words than it has. So the Chinese or Japanese name alone, as far as the first space ("起風了 以愛之名"), and without
/// spaces ("無情人 請你離開"). What comes back is judged against the whole title.
fn short_titles(title: &str) -> Vec<String> {
    let name = regex!(r"[\x{3005}\x{3400}-\x{9fff}\x{3040}-\x{30ff}]+(?:\s+[\x{3005}\x{3400}-\x{9fff}\x{3040}-\x{30ff}]+)*");
    let parts = regex!(r"\s+[-–—]\s+").split(title).filter_map(|part| name.find(part));
    let names = parts.flat_map(|found| {
        let words: Vec<&str> = found.as_str().split_whitespace().collect();
        [words[0].to_string(), words.concat()]
    });
    names.filter(|n| js_len(n) >= 2 && n != title).collect()
}

/// The questions for the short names. Many songs are called "朋友" and LRCLIB answers with twenty, so those need the
/// singer; the record of a longer name may write the singer in another way.
fn short_pairs(pairs: &[Reading]) -> Vec<Reading> {
    let ask = |singer: &str, title: String| {
        let is_common = js_len(&title) <= COMMON_NAME;
        Reading { artist: artist_variants(singer).into_iter().next().filter(|_| is_common).unwrap_or_default(), title }
    };
    pairs.iter().flat_map(|p| short_titles(&p.title).into_iter().map(move |title| ask(&p.artist, title))).collect()
}

fn distinct(pairs: Vec<Reading>) -> Vec<Reading> {
    let mut seen = HashSet::new();
    pairs.into_iter().filter(|p| seen.insert(format!("{}|{}", p.artist, p.title))).collect()
}

impl LyricsService {
    pub fn new(lrclib: Arc<Lrclib>, cache_dir: Option<PathBuf>) -> Self {
        if let Some(dir) = &cache_dir {
            let _ = std::fs::create_dir_all(dir); // only a cache
        }
        Self { lrclib, cache_dir, not_found: Mutex::default() }
    }

    /// The same names as in the Electron version, so what it stored stays useful.
    fn cache_key(track: &Track) -> String {
        sha1_hex(&format!("v4::{}::{}::{}", track.artist.to_lowercase(), track.title.to_lowercase(), js_round(track.duration.unwrap_or(0.0) / 10.0)))
    }

    fn cache_file(&self, key: &str) -> Option<PathBuf> {
        Some(self.cache_dir.as_ref()?.join(format!("{key}.json")))
    }

    fn read_cache(&self, key: &str) -> Option<Value> {
        serde_json::from_slice::<Value>(&std::fs::read(self.cache_file(key)?).ok()?).ok().filter(Value::is_object)
    }

    fn exact_path(track: &Track) -> String {
        let duration = track.duration.map(|d| js_round(d).to_string());
        let mut params = vec![("track_name", track.title.as_str()), ("artist_name", track.artist.as_str())];
        if !track.album.is_empty() {
            params.push(("album_name", &track.album));
        }
        if let Some(duration) = &duration {
            params.push(("duration", duration));
        }
        format!("get?{}", query_string(&params))
    }

    /// `None` when every source answered and none has the song. `Error::Unavailable`: nothing found, but a source was
    /// down or refused, so it is worth asking again later.
    pub fn fetch(&self, track: &Track, convert_traditional: bool, bypass_cache: bool, cancel: &Cancel) -> Result<Option<Lyrics>, Error> {
        let query = Query::new(track);
        let present = |record: &Value| present(record, &query, convert_traditional);
        let key = Self::cache_key(track);
        if !bypass_cache {
            if self.not_found.lock().unwrap().contains(&key) {
                return Ok(None);
            }
            if let Some(record) = self.read_cache(&key) {
                return Ok(Some(present(&record)));
            }
        }

        let mut lookup = Lookup { lrclib: &self.lrclib, cancel, query: query.clone(), best: None, best_score: f64::NEG_INFINITY, searches: 0, failures: 0, is_reachable: true };
        let found = lookup.run(track)?;
        cancel.check()?;
        let is_complete = lookup.failures == 0;
        let Some(record) = found else {
            if !is_complete {
                return Err(Error::Unavailable);
            }
            self.not_found.lock().unwrap().insert(key);
            return Ok(None);
        };
        self.not_found.lock().unwrap().remove(&key);
        // Remembered for good only when it is certain: every source answered, or it is synced and of the right length
        let is_right_length = query.duration.zip(duration_of(&record)).is_none_or(|(a, b)| (a - b).abs() <= COVER_TOLERANCE_SEC);
        if is_complete || (!text_of(&record, "syncedLyrics").is_empty() && is_right_length) {
            if let Some(file) = self.cache_file(&key) {
                let _ = std::fs::write(file, record.to_string()); // only a cache
            }
        }
        Ok(Some(present(&record)))
    }

    /// What LRCLIB has under these names, the most likely first, for the user to choose from. Not judged as strictly as
    /// in `fetch`: the user sees the names. `Error::Unavailable` when nothing was found and LRCLIB could not be asked.
    pub fn versions(&self, track: &Track, cancel: &Cancel) -> Result<Vec<Value>, Error> {
        let query = Query::new(track);
        let pairs = distinct(query.pairs());
        let mut seen = HashSet::new();
        let as_written = search_texts(&pairs[..pairs.len().min(QUICK_PAIRS)], &mut seen);
        let mut short = short_pairs(&pairs);
        short.push(Reading { artist: String::new(), title: query.title.clone() });
        let (mut found, mut is_complete) = (Vec::new(), true);
        for texts in [as_written, search_texts(&short, &mut seen)] {
            for answer in ask_all(&self.lrclib, &texts[..texts.len().min(LRCLIB_AT_ONCE)], cancel) {
                match answer {
                    Ok(records) => found.extend(records.iter().filter_map(Value::as_array).flatten().filter_map(reduced)),
                    Err(_) => is_complete = false,
                }
            }
            cancel.check()?;
            if !found.is_empty() {
                break;
            }
        }
        if found.is_empty() && !is_complete {
            return Err(Error::Unavailable);
        }
        let mut ranked: Vec<(f64, Value)> = found.into_iter().map(|record| (score_candidate(&Candidate::from_record(&record), &query), record)).collect();
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
        // Many records only differ in the name of the album
        let mut known = HashSet::new();
        let same = |r: &Value| (js_round(duration_of(r).unwrap_or(0.0)) as i64, text_of(r, "syncedLyrics").to_string(), text_of(r, "plainLyrics").to_string(), r["instrumental"] == true);
        Ok(ranked.into_iter().map(|(_, record)| record).filter(|record| known.insert(same(record))).take(MAX_VERSIONS).collect())
    }
}

impl Lookup<'_> {
    fn run(&mut self, track: &Track) -> Result<Option<Value>, Error> {
        let pairs = distinct(self.query.pairs());
        let mut seen = HashSet::new();
        let mut quick = search_texts(&pairs[..pairs.len().min(QUICK_PAIRS)], &mut seen);
        if !self.query.title.is_empty() && !self.query.artist.is_empty() {
            if let Some(exact) = self.ask_exact(track, &mut quick)? {
                return Ok(Some(exact));
            }
        }
        if !self.has_synced_of(CONFIDENT_SCORE) {
            self.search(&quick, CONFIDENT_SCORE, 1)?;
        }
        let is_instrumental = self.best.as_ref().is_some_and(|r| r["instrumental"].as_bool() == Some(true));
        if self.has_synced_of(GOOD_SCORE) || (self.best_score >= GOOD_SCORE && is_instrumental) {
            return Ok(self.best.take());
        }

        let mut texts = search_texts(&short_pairs(&pairs), &mut seen);
        texts.truncate(MAX_SHORT_SEARCHES);
        let mut others = pairs[pairs.len().min(QUICK_PAIRS)..].to_vec();
        others.extend([&self.query.title, &self.query.search_text].map(|title| Reading { artist: String::new(), title: title.clone() }));
        texts.extend(search_texts(&others, &mut seen));
        self.search(&texts, GOOD_SCORE, LRCLIB_AT_ONCE)?;
        Ok(if self.best_score >= MIN_SCORE { self.best.take() } else { None })
    }

    /// The record of exactly this name, when it can be trusted by itself.
    fn ask_exact(&mut self, track: &Track, quick: &mut Vec<String>) -> Result<Option<Value>, Error> {
        // "A - B" may be read either way, and some records have the two names swapped: then the exact lookup alone is
        // not trusted, and the first search goes out together with it so that it costs no extra waiting
        let q = &self.query;
        let either_way = normalize_for_compare(&q.artist) != normalize_for_compare(&q.uploader) && q.alternates.iter().any(|alt| alt.artist == q.title && alt.title == q.artist);
        let first: Vec<String> = if either_way { quick.drain(..quick.len().min(1)).collect() } else { Vec::new() };
        self.searches += first.len();
        let (lrclib, cancel) = (self.lrclib, self.cancel);
        let (exact, searched) = std::thread::scope(|scope| {
            let searching = scope.spawn(|| ask_all(lrclib, &first, cancel));
            let exact = lrclib.fetch(&LyricsService::exact_path(track), LRCLIB_TIMEOUT, cancel);
            (exact, searching.join().unwrap_or_default())
        });
        let exact = match exact {
            Ok(record) => record.filter(Value::is_object),
            Err(err) => {
                self.note_failure(err)?;
                None
            }
        };
        for answer in searched {
            self.take_answer(answer)?;
        }
        let Some(exact) = exact else { return Ok(None) };
        if !either_way && !text_of(&exact, "syncedLyrics").is_empty() {
            return Ok(Some(exact));
        }
        self.consider(&exact, 0.0);
        Ok(None)
    }
}

#[cfg(test)]
#[path = "lyrics_service_tests.rs"]
mod tests;

//! Asking YouTube, YouTube Music and SponsorBlock. Everything that comes back is untrusted.

use super::engine::Asked;
use super::programs::RunError;
use super::text::{collapse_spaces, compute_title_overlap};
use super::MvSync;
use crate::http::{Request, Response};
use crate::types::{Cancel, Error, Line};
use crate::util::{encode_component, round_to};
use regex::Regex;
use serde_json::{json, Value};
use std::sync::LazyLock;
use std::time::Duration;

pub(super) const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36";
const TIMEOUT: Duration = Duration::from_secs(30);
/// yt-dlp.exe alone needs up to 19 seconds to start while the computer is busy.
const METADATA_TIMEOUT: Duration = Duration::from_secs(40);
const PREFERRED_LANGS: [&str; 7] = ["zh-Hant", "zh-TW", "zh", "zh-Hans", "en", "ja", "ko"];

/// `.` of JavaScript does not cross any of these line ends.
static INITIAL_DATA: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"var ytInitialData = (\{[^\n\r\x{2028}\x{2029}]+?\});</script>").expect("fixed pattern"));
static DURATION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?-u:\b)([0-9]{1,2}:[0-9]{2}(?::[0-9]{2})?)(?-u:\b)").expect("fixed pattern"));

pub(super) struct Video {
    pub id: String,
    pub title: String,
    pub duration: Option<f64>,
}

pub(super) struct Captions {
    pub lines: Vec<Line>,
}

/// An id ends up in addresses and program arguments, so only the characters YouTube uses are accepted.
fn video_id(value: Option<&Value>) -> Option<&str> {
    let id = value?.as_str()?;
    let fits = (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    fits.then_some(id)
}

fn text_at<'a>(value: &'a Value, pointer: &str) -> Option<&'a str> {
    value.pointer(pointer)?.as_str()
}

fn array_at<'a>(value: &'a Value, pointer: &str) -> &'a [Value] {
    value.pointer(pointer).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

/// The texts of `runs`, joined.
fn runs_text(value: &Value, pointer: &str) -> String {
    array_at(value, pointer).iter().filter_map(|run| run.get("text")?.as_str()).collect()
}

/// "4:05" or "1:02:03" in seconds.
fn parse_duration(text: &str) -> Option<f64> {
    if text.is_empty() {
        return None;
    }
    let parts: Option<Vec<f64>> = text
        .trim()
        .split(':')
        .map(|part| match part.trim() {
            "" => Some(0.0),
            part => part.parse().ok().filter(|n: &f64| n.is_finite()),
        })
        .collect();
    match parts?.as_slice() {
        [m, s] => Some(m * 60.0 + s),
        [h, m, s] => Some(h * 3600.0 + m * 60.0 + s),
        _ => None,
    }
}

/// Scored by title similarity and closeness of the length, so songs of one artist with equal length do not collide.
fn best_video(videos: Vec<Video>, title: &str, target: f64, min_similarity: f64) -> Option<Video> {
    let target = (target != 0.0 && !target.is_nan()).then_some(target);
    videos
        .into_iter()
        .filter_map(|video| {
            let similarity = compute_title_overlap(&video.title, title);
            let difference = match (target, video.duration) {
                (Some(target), Some(duration)) => (duration - target).abs(),
                _ => 0.0,
            };
            (similarity >= min_similarity && difference <= 5.0).then(|| (similarity * 100.0 - difference * 5.0, video))
        })
        // The first of equal scores wins
        .fold(None::<(f64, Video)>, |best, next| match best {
            Some(best) if next.0 <= best.0 => Some(best),
            _ => Some(next),
        })
        .map(|(_, video)| video)
}

fn search_results(data: &Value) -> Vec<Video> {
    array_at(data, "/contents/twoColumnSearchResultsRenderer/primaryContents/sectionListRenderer/contents")
        .iter()
        .flat_map(|section| array_at(section, "/itemSectionRenderer/contents"))
        .filter_map(|item| {
            let video = item.get("videoRenderer")?;
            Some(Video {
                id: video_id(video.get("videoId"))?.to_string(),
                title: runs_text(video, "/title/runs"),
                duration: text_at(video, "/lengthText/simpleText").and_then(parse_duration),
            })
        })
        .collect()
}

fn music_item(renderer: &Value) -> Option<Video> {
    let id = video_id(renderer.pointer("/playlistItemData/videoId")).or_else(|| {
        video_id(renderer.pointer("/overlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer/playNavigationEndpoint/watchEndpoint/videoId"))
    })?;
    let texts: Vec<String> = array_at(renderer, "/flexColumns")
        .iter()
        .map(|column| runs_text(column, "/musicResponsiveListItemFlexColumnRenderer/text/runs"))
        .collect();
    let duration = DURATION.captures(&texts.join(" • ")).and_then(|found| parse_duration(&found[1]));
    Some(Video { id: id.to_string(), title: texts.first().cloned().unwrap_or_default(), duration })
}

/// Songs may sit anywhere in the answer. The depth is limited by the JSON reader.
fn walk(node: &Value, found: &mut Vec<Video>) {
    match node {
        Value::Object(map) => {
            found.extend(map.get("musicResponsiveListItemRenderer").and_then(music_item));
            map.values().for_each(|value| walk(value, found));
        }
        Value::Array(list) => list.iter().for_each(|value| walk(value, found)),
        _ => {}
    }
}

fn json3_address(info: &Value) -> Option<&str> {
    let subtitles = info.get("subtitles")?.as_object()?;
    let langs: Vec<&str> = subtitles.keys().map(String::as_str).filter(|k| *k != "live_chat").collect();
    let chosen = PREFERRED_LANGS
        .iter()
        .find_map(|preferred| {
            let preferred = preferred.to_lowercase();
            let variant = format!("{preferred}-");
            langs.iter().find(|lang| {
                let lang = lang.to_lowercase();
                lang == preferred || lang.starts_with(&variant)
            })
        })
        .or_else(|| langs.first())?;
    subtitles.get(*chosen)?.as_array()?.iter().find_map(|format| {
        let json3 = format.get("ext")?.as_str()? == "json3";
        format.get("url")?.as_str().filter(|url| json3 && !url.is_empty())
    })
}

fn caption_lines(captions: &Value) -> Result<Vec<Line>, Error> {
    let events = match captions.get("events") {
        None if !captions.is_null() => &[][..],
        Some(Value::Null) => &[],
        Some(Value::Array(events)) => events,
        _ => return Err(Error::Failed("Captions not understood".into())),
    };
    Ok(events
        .iter()
        .filter_map(|event| {
            let start = event.get("tStartMs").and_then(Value::as_f64).unwrap_or(0.0);
            let joined: String = array_at(event, "/segs").iter().filter_map(|s| s.get("utf8")?.as_str()).collect();
            let text = collapse_spaces(&joined);
            (!text.is_empty()).then(|| Line { time: round_to(start / 1000.0, 2), text, ..Line::default() })
        })
        .collect())
}

impl MvSync {
    fn fetch(&self, request: Request, cancel: &Cancel) -> Result<Response, Error> {
        cancel.check()?;
        self.http.send(&request.timeout(TIMEOUT), cancel)
    }

    fn fetch_ok(&self, request: Request, cancel: &Cancel, what: &str) -> Result<Response, Error> {
        let answer = self.fetch(request, cancel)?;
        if answer.ok() {
            Ok(answer)
        } else {
            Err(Error::Failed(format!("{what} HTTP {}", answer.status)))
        }
    }

    pub(super) fn find_video(&self, title: &str, artist: &str, target: f64, cancel: &Cancel) -> Result<Option<Video>, Error> {
        let query = if !artist.is_empty() && !title.to_lowercase().contains(&artist.to_lowercase()) {
            format!("{title} {artist}")
        } else {
            title.to_string()
        };
        if query.trim().is_empty() {
            return Ok(None);
        }
        let request = Request::get(format!("https://www.youtube.com/results?search_query={}", encode_component(&query)))
            .header("User-Agent", BROWSER_UA)
            .header("Accept-Language", "en-US,en;q=0.9");
        let html = self.fetch_ok(request, cancel, "YouTube")?.text();
        let not_understood = || Error::Failed("YouTube results page not understood".into());
        let data: Value = serde_json::from_str(&INITIAL_DATA.captures(&html).ok_or_else(not_understood)?[1])?;
        let results = search_results(&data);
        // There is always something to find, so an empty list means the page is built differently now
        if results.is_empty() {
            return Err(not_understood());
        }
        Ok(best_video(results, title, target, 0.4))
    }

    pub(super) fn find_studio_track(&self, title: &str, artist: &str, target: f64, cancel: &Cancel) -> Result<Option<Video>, Error> {
        let query = format!("{title} {artist}");
        let query = query.trim();
        if query.is_empty() {
            return Ok(None);
        }
        let body = json!({
            "query": query,
            "params": "EgWKAQIIAWoMEAMQBBAJEAoQBRAV", // Songs filter
            "context": { "client": { "clientName": "WEB_REMIX", "clientVersion": "1.20240701.01.00", "hl": "zh-TW" } }
        });
        let request = Request::get("https://music.youtube.com/youtubei/v1/search?prettyPrint=false")
            .header("Content-Type", "application/json")
            .header("User-Agent", BROWSER_UA)
            .header("Origin", "https://music.youtube.com")
            .post(body.to_string());
        let data = self.fetch_ok(request, cancel, "YouTube Music")?.json()?;
        let mut items = Vec::new();
        walk(&data, &mut items);
        Ok(best_video(items, title, target, 0.35))
    }

    /// The parts of the video SponsorBlock users marked as not being music, by start.
    pub(super) fn offtopic_segments(&self, id: &str, cancel: &Cancel) -> Result<Vec<[f64; 2]>, Error> {
        let url = format!("https://sponsor.ajay.app/api/skipSegments?videoID={}&category=music_offtopic", encode_component(id));
        let answer = self.fetch(Request::get(url), cancel)?;
        if answer.status == 404 {
            return Ok(Vec::new()); // the documented "no segments" answer
        }
        if !answer.ok() {
            return Err(Error::Failed(format!("SponsorBlock HTTP {}", answer.status)));
        }
        let data = answer.json()?;
        let mut segments: Vec<[f64; 2]> = data
            .as_array()
            .map_or(&[][..], Vec::as_slice)
            .iter()
            .filter_map(|item| match item.get("segment")?.as_array()?.as_slice() {
                [start, end] => Some([start.as_f64()?, end.as_f64()?]),
                _ => None,
            })
            .filter(|[start, end]| end > start)
            .collect();
        segments.sort_by(|a, b| a[0].total_cmp(&b[0]));
        Ok(segments)
    }

    pub(super) fn metadata(&self, id: &str, cancel: &Cancel) -> Result<Value, Error> {
        let url = format!("https://www.youtube.com/watch?v={id}");
        let args = ["--skip-download", "--dump-single-json", "--no-warnings", &url];
        let mut reason = None;
        for run in self.yt_dlp_runs(&args, METADATA_TIMEOUT) {
            match self.run_text(&run, cancel) {
                Ok(out) => {
                    if let Some(info) = serde_json::from_str(&out).ok().filter(Value::is_object) {
                        self.engine_answered(Asked::Metadata);
                        return Ok(info);
                    }
                    reason = reason.or(Some("no data".into()));
                }
                Err(RunError::Cancelled) => return Err(Error::Cancelled),
                Err(RunError::TimedOut) => return Err(Error::Failed("yt-dlp took too long".into())),
                Err(RunError::Missing) => {}
                Err(RunError::Failed(text)) if run.is_said_by_yt_dlp(&text) => reason = reason.or(Some(text)),
                Err(RunError::Failed(_)) => {}
                Err(RunError::TooMuchOutput(_)) => reason = reason.or(Some("too much data".into())),
            }
        }
        let Some(reason) = reason else { return Err(Error::NoEngine) };
        self.engine_failed(Asked::Metadata, id, reason.clone());
        Err(Error::Failed(reason))
    }

    /// Subtitles somebody wrote for the video (not the automatic ones).
    pub(super) fn manual_captions(&self, info: &Value, cancel: &Cancel) -> Result<Option<Captions>, Error> {
        let Some(url) = json3_address(info) else { return Ok(None) };
        let captions = self.fetch_ok(Request::get(url), cancel, "Captions")?.json()?;
        let lines = caption_lines(&captions)?;
        Ok((lines.len() >= 3).then_some(Captions { lines }))
    }
}

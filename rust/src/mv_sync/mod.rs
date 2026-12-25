//! Matching lyrics to music videos, which add an intro or story scenes to the song. Three sources are tried:
//! SponsorBlock segments, the video's own subtitles, and finally comparing the sound with the studio track.

mod audio;
mod decode;
mod description;
mod engine;
mod programs;
mod text;
mod youtube;

pub use audio::{align_chunk, build_regions_from_chunks, extract_spectral_flux, Chunk, Features, SAMPLE_RATE};
pub use decode::decode_sound;
pub use engine::{EngineError, CAN_INSTALL_ENGINE};
pub use programs::{Programs, Run, RunError, SystemPrograms};
pub use text::compute_title_overlap;

use crate::http::Http;
use crate::types::{Cancel, Error, Line, Lyrics, Reading, Region, SyncMap, Track};
use crate::util::{js_len, js_round, round_to, sha1_hex};
use regex::Regex;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex, PoisonError, RwLock};
use std::time::Duration;
use description::{has_heading, is_chinese, is_other_script, lyrics_in, names_in};
use engine::Asked;
use text::normalize_for_match;

static DEDICATED_AUDIO_SOURCES: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(?:Spotify|Apple Music|KKBOX|SoundCloud|.*YT Music.*|.*Spotify Web.*)$").expect("fixed pattern"));
/// Songs that somebody has not put into the category for music.
static SONG_HINT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)歌詞|歌词|\blyrics?\b|翻唱|[彈弹]唱|演唱(?:[^會会]|$)|\bcover\b|主題曲|主题曲|主題歌|片[頭头尾]曲|插曲|\bOST\b|單曲|单曲|新歌|\bofficial\s+audio\b|官方完整版|純享|纯享|現場版|现场版").expect("fixed pattern")
});
static BROWSERS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:Chrome|Edge|Firefox|Safari|Arc|Brave|Opera|Vivaldi)\b").expect("fixed pattern"));
static MV_HINT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:(?-u:\b)official\s*(?:music\s*)?video(?-u:\b)|(?-u:\b)official\s*m/?v(?-u:\b)|(?-u:\b)m/?v(?-u:\b)|(?-u:\b)music\s*video(?-u:\b))")
        .expect("fixed pattern")
});

/// The kind that [`decode_sound`] reads; every video has it.
const SOUND_FORMAT: &str = "bestaudio[acodec=mp4a.40.2]";
/// Of the song and the video together, about 16 minutes. More of a long video is not needed.
const SOUND_BYTES: usize = 16 * 1024 * 1024;
/// YouTube refuses about every fourth visit, and the next one is as good as any.
const SOUND_TRIES: usize = 3;
/// Written next to an answer that depends on the sound. Up to 2.3.0 there was none, and only every second place was compared.
const SOUND_SEARCH: u64 = 2;

pub struct MvSync {
    http: Arc<dyn Http>,
    programs: Arc<dyn Programs>,
    cache_dir: Option<PathBuf>,
    bin_dir: Option<PathBuf>,
    /// Where else the helper programs may be.
    more_dirs: Vec<PathBuf>,
    memory_cache: Mutex<HashMap<String, Option<SyncMap>>>,
    failures: Mutex<engine::Failures>,
    /// Read by whoever runs yt-dlp, written by whoever replaces it.
    engine_file: RwLock<()>,
}

fn first_non_empty<'a>(first: &'a str, second: &'a str) -> &'a str {
    if first.is_empty() {
        second
    } else {
        first
    }
}

/// A missing, zero or unreadable number counts as 0.
fn number(value: Option<f64>) -> f64 {
    value.filter(|n| !n.is_nan()).unwrap_or(0.0)
}

/// How much longer or shorter the video is than the song of the lyrics, when that is known.
fn duration_difference(track: &Track, lyrics: &Lyrics) -> f64 {
    let song = number(lyrics.duration);
    if song > 0.0 {
        (number(track.duration) - song).abs()
    } else {
        0.0
    }
}

/// Files of the user seldom say how long the song is. In a browser it may be a video of any length; other players, and web
/// pages that name an album, mostly play the song itself, and the video that would be found says nothing about that.
fn is_of_unknown_length(track: &Track, lyrics: &Lyrics) -> bool {
    lyrics.is_picked && number(lyrics.duration) == 0.0 && track.album.is_empty() && BROWSERS.is_match(&track.source)
}

fn cache_key(track: &Track, lyrics: &Lyrics) -> String {
    let title = first_non_empty(&track.raw_title, &track.title).to_lowercase();
    let seconds = js_round(number(track.duration)) as i64;
    // The version the user chose may be timed in another way than the one that was found
    let times = || lyrics.synced_lines.iter().map(|line| format!("::{}", line.time)).collect::<String>();
    let version = if lyrics.is_picked { format!("::{}{}", number(lyrics.duration), times()) } else { String::new() };
    sha1_hex(&format!("mv-sync-v1::{title}::{seconds}{version}"))
}

/// Whether the sound had a say in what is stored: it gave the answer, or nothing was found.
fn is_by_sound(stored: &Value) -> bool {
    stored["none"] == true || stored["method"] == "audio-spectral"
}

fn regions_map(method: &str, video_id: &str, regions: Vec<Region>) -> SyncMap {
    SyncMap {
        kind: "regions".into(),
        method: method.into(),
        video_id: video_id.into(),
        summary_offset_sec: regions.first().map_or(0.0, |r| r.offset_sec),
        has_mid_cut: regions.len() > 1,
        regions,
        ..SyncMap::default()
    }
}

/// The offset most of the first lyric lines agree on with the subtitles.
fn caption_offset(captions: &[Line], lyrics: &[Line]) -> Option<f64> {
    let long_enough = |line: &Line| Some((line.time, normalize_for_match(&line.text))).filter(|(_, text)| js_len(text) >= 4);
    let captions: Vec<(f64, String)> = captions.iter().filter_map(long_enough).collect();
    if captions.len() < 3 {
        return None;
    }
    let mut differences: Vec<f64> = lyrics
        .iter()
        .filter_map(long_enough)
        .take(20)
        .filter_map(|(time, text)| {
            let hit = captions.iter().find(|(_, caption)| {
                *caption == text || (js_len(caption) >= 6 && js_len(&text) >= 6 && (caption.contains(&text) || text.contains(caption.as_str())))
            })?;
            Some(hit.0 - time).filter(|d| (-15.0..=90.0).contains(d))
        })
        .collect();
    if differences.len() < 3 {
        return None;
    }
    differences.sort_by(f64::total_cmp);
    let median = differences[differences.len() / 2];
    let agreeing: Vec<f64> = differences.into_iter().filter(|d| (d - median).abs() <= 1.2).collect();
    (agreeing.len() >= 3).then(|| round_to(agreeing.iter().sum::<f64>() / agreeing.len() as f64, 2))
}

/// Subtitles have times and are better, unless those of a Chinese song are in another language. The description may as
/// well have the translation: then the subtitles, or their words in the description, are what is sung.
fn are_translated(captions: &[Line], song: &[String], info: &Value, title: &str) -> bool {
    let written = normalize_for_match(info["description"].as_str().unwrap_or(""));
    let is_sung = |line: &Line| {
        let text = normalize_for_match(&line.text);
        is_chinese(&line.text) || is_other_script(&line.text) || (js_len(&text) >= 6 && written.contains(&text))
    };
    is_chinese(title) && !song.iter().any(|row| is_other_script(row)) && !captions.iter().any(is_sung)
}

/// The category that the uploader chose for the video, or none that is known.
fn is_in_music(info: &Value) -> bool {
    let categories = info["categories"].as_array().map_or(&[][..], Vec::as_slice);
    categories.is_empty() || categories.iter().any(|c| c == "Music")
}

/// Remembers whether every step really answered.
struct Steps<'a> {
    cancel: &'a Cancel,
    all_answered: bool,
}

impl Steps<'_> {
    /// A step that could not be asked (offline, refused, tools not installed yet) says nothing about the video.
    /// Its failure is skipped for now, but then the outcome must not be remembered.
    fn ask<T>(&mut self, step: impl FnOnce() -> Result<T, Error>) -> Result<Option<T>, Error> {
        self.cancel.check()?;
        match step() {
            Ok(answer) => Ok(Some(answer)),
            Err(Error::Cancelled) => Err(Error::Cancelled),
            Err(_) => {
                self.cancel.check()?;
                self.all_answered = false;
                Ok(None)
            }
        }
    }
}

impl MvSync {
    pub fn new(http: Arc<dyn Http>, cache_dir: Option<PathBuf>, bin_dir: Option<PathBuf>) -> Self {
        Self { more_dirs: engine::homebrew_dirs(), ..Self::with_programs(http, cache_dir, bin_dir, Arc::new(SystemPrograms)) }
    }

    /// Like `new`, with something else running the helper programs.
    pub fn with_programs(http: Arc<dyn Http>, cache_dir: Option<PathBuf>, bin_dir: Option<PathBuf>, programs: Arc<dyn Programs>) -> Self {
        for dir in [&cache_dir, &bin_dir].into_iter().flatten() {
            // Without the folder nothing is kept, which shows where it matters
            let _ = std::fs::create_dir_all(dir);
        }
        for dir in bin_dir.iter().filter(|_| CAN_INSTALL_ENGINE) {
            // Mostly not there. One that cannot be removed only takes up space
            engine::LEFT_BEHIND.iter().for_each(|name| drop(std::fs::remove_file(dir.join(name))));
        }
        let new = Self { http, programs, cache_dir, bin_dir, more_dirs: vec![], memory_cache: Mutex::default(), failures: Mutex::default(), engine_file: RwLock::default() };
        // Mostly not there either: only what was running when the program was closed
        new.temp_dir().map(std::fs::remove_dir_all);
        new
    }

    pub fn should_analyze(track: &Track, lyrics: &Lyrics) -> bool {
        if !lyrics.has_synced() || !track.has_accurate_timestamp || number(track.duration) == 0.0 {
            return false;
        }
        if DEDICATED_AUDIO_SOURCES.is_match(&track.source) {
            return false;
        }
        // Only when the length differs noticeably or the title says it is a music video
        duration_difference(track, lyrics) >= 3.0 || MV_HINT.is_match(&track.raw_title) || is_of_unknown_length(track, lyrics)
    }

    fn memory(&self) -> std::sync::MutexGuard<'_, HashMap<String, Option<SyncMap>>> {
        self.memory_cache.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `None`: nothing remembered. `Some(None)`: the video needs no sync.
    fn read_cache(&self, key: &str) -> Option<Option<SyncMap>> {
        if let Some(known) = self.memory().get(key) {
            return Some(known.clone());
        }
        let file = self.cache_dir.as_ref()?.join(format!("{key}.json"));
        // Up to 1.3.0 any failure was stored as null, so null says nothing; a real "no sync needed" is { "none": true }
        let stored: Value = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
        if !stored.is_object() || (is_by_sound(&stored) && stored["soundSearch"] != SOUND_SEARCH) {
            return None;
        }
        let map = match stored.get("none") {
            Some(Value::Bool(true)) => None,
            _ => Some(serde_json::from_value(stored).ok()?),
        };
        self.memory().insert(key.to_string(), map.clone());
        Some(map)
    }

    fn write_cache(&self, key: &str, map: &Option<SyncMap>) {
        self.memory().insert(key.to_string(), map.clone());
        let Some(dir) = &self.cache_dir else { return };
        let Ok(mut stored) = map.as_ref().map_or_else(|| Ok(json!({ "none": true })), serde_json::to_value) else { return };
        if is_by_sound(&stored) {
            stored["soundSearch"] = SOUND_SEARCH.into();
        }
        // Only a cache: when it cannot be written the video is analysed again next time
        let _ = std::fs::write(dir.join(format!("{key}.json")), stored.to_string());
    }

    pub fn resolve(&self, track: &Track, lyrics: &Lyrics, cancel: &Cancel, bypass_cache: bool) -> Result<Option<SyncMap>, Error> {
        if !Self::should_analyze(track, lyrics) {
            return Ok(None);
        }
        let key = cache_key(track, lyrics);
        if !bypass_cache {
            if let Some(known) = self.read_cache(&key) {
                return Ok(known);
            }
        }
        let mut steps = Steps { cancel, all_answered: true };
        let map = self.analyze(track, lyrics, &mut steps)?;
        if steps.all_answered || map.as_ref().is_some_and(|m| m.method != "sponsorblock") {
            self.write_cache(&key, &map);
        }
        Ok(map)
    }

    fn analyze(&self, track: &Track, lyrics: &Lyrics, steps: &mut Steps) -> Result<Option<SyncMap>, Error> {
        let cancel = steps.cancel;
        let title = first_non_empty(&track.raw_title, &track.title);
        let artist = first_non_empty(&track.raw_artist, &track.artist);
        let duration = number(track.duration);
        let Some(video) = steps.ask(|| self.find_video(title, artist, duration, cancel))?.flatten() else { return Ok(None) };
        let difference = duration_difference(track, lyrics);

        // 1. SponsorBlock
        let mut fallback = None;
        let segments = steps.ask(|| self.offtopic_segments(&video.id, cancel))?.unwrap_or_default();
        if !segments.is_empty() {
            let intro = segments.iter().find(|s| s[0] <= 2.0);
            let total = segments.iter().fold(0.0, |sum, s| sum + (s[1] - s[0]));
            let map = SyncMap {
                kind: "sponsorblock".into(),
                method: "sponsorblock".into(),
                video_id: video.id.clone(),
                summary_offset_sec: intro.map_or(0.0, |s| round_to(s[1] - s[0], 2)),
                segments,
                ..SyncMap::default()
            };
            // Trusted at once when its total closely explains the difference between video and song
            if difference < 8.0 || (total - difference).abs() <= 12.0 {
                return Ok(Some(map));
            }
            fallback = Some(map);
        }

        // 2. Subtitles of the video
        let by_captions = steps.ask(|| self.align_by_captions(&video.id, &lyrics.synced_lines, cancel))?.flatten();
        if by_captions.is_some() {
            return Ok(by_captions);
        }

        // 3. Sound, compared with the studio track on YouTube Music
        if difference >= 3.0 || MV_HINT.is_match(&track.raw_title) || is_of_unknown_length(track, lyrics) {
            let song = number(lyrics.duration);
            // The record may be much shorter than the video, but not than its lyrics
            let is_unknown = is_of_unknown_length(track, lyrics);
            let sung_until = lyrics.synced_lines.iter().rfind(|line| !line.text.is_empty()).map_or(0.0, |line| line.time);
            let found = steps.ask(|| {
                let name = first_non_empty(&lyrics.track_name, &track.title);
                let singer = first_non_empty(&lyrics.artist_name, &track.artist);
                self.find_studio_track(name, singer, if song != 0.0 || is_unknown { song } else { duration }, cancel)
            })?;
            let is_long_enough = |length: Option<f64>| !is_unknown || length.is_none_or(|d| d + 3.0 >= sung_until);
            if let Some(studio) = found.flatten().filter(|studio| studio.id != video.id && is_long_enough(studio.duration)) {
                let length = studio.duration.filter(|d| *d != 0.0).unwrap_or(song);
                let by_sound = steps.ask(|| self.align_by_audio(&video.id, &studio.id, duration, length, cancel))?.flatten();
                if by_sound.is_some() {
                    return Ok(by_sound);
                }
            }
        }
        Ok(fallback)
    }

    fn align_by_captions(&self, id: &str, synced: &[Line], cancel: &Cancel) -> Result<Option<SyncMap>, Error> {
        if synced.len() < 3 {
            return Ok(None);
        }
        let Some(captions) = self.manual_captions(&self.metadata(id, cancel)?, cancel)? else { return Ok(None) };
        let offset = caption_offset(&captions.lines, synced);
        Ok(offset.map(|offset_sec| regions_map("youtube-cc", id, vec![Region { from_mv_sec: 0.0, offset_sec }])))
    }

    /// The sound files of the song and of the video, which may break off. yt-dlp fetches them itself, as it knows best how YouTube wants to be asked.
    fn sound_files(&self, studio_id: &str, video_id: &str, cancel: &Cancel) -> Result<[Vec<u8>; 2], Error> {
        let [studio, video] = [studio_id, video_id].map(|id| format!("https://www.youtube.com/watch?v={id}"));
        // The settings of the user for yt-dlp may ask for another kind of file
        let args = ["--ignore-config", "--quiet", "--no-warnings", "--abort-on-error", "-f", SOUND_FORMAT, "-o", "-", &studio, &video];
        let mut reason = None;
        for _ in 0..SOUND_TRIES {
            for run in self.yt_dlp_runs(&args, Duration::from_secs(60)) {
                let run = Run { limit: SOUND_BYTES, ..run };
                match self.ask_engine(&run, cancel) {
                    Ok(both) | Err(RunError::TooMuchOutput(both)) => {
                        if let Some(files) = decode::two_files(both) {
                            self.engine_answered(Asked::Sound);
                            return Ok(files);
                        }
                    }
                    Err(RunError::Missing) => {}
                    Err(RunError::Failed(text)) if run.is_said_by_yt_dlp(&text) => reason = reason.or(Some(text)),
                    Err(RunError::Failed(_)) => {}
                    Err(RunError::Cancelled) => return Err(Error::Cancelled),
                    // Again would take as long
                    Err(RunError::TimedOut) => return Err(Error::Failed("yt-dlp took too long".into())),
                }
            }
        }
        if let Some(reason) = reason {
            self.engine_failed(Asked::Sound, video_id, reason);
        }
        Err(Error::Failed("yt-dlp gave no sound".into()))
    }

    fn align_by_audio(&self, video_id: &str, studio_id: &str, video_sec: f64, studio_sec: f64, cancel: &Cancel) -> Result<Option<SyncMap>, Error> {
        let [studio, video] = self.sound_files(studio_id, video_id, cancel)?;
        let max_intro = js_round(video_sec - studio_sec + 35.0).clamp(45.0, 110.0);
        let studio_decode = js_round(if studio_sec != 0.0 { studio_sec } else { 180.0 }).min(155.0);
        let video_decode = js_round(if video_sec != 0.0 { video_sec } else { 240.0 }).min(studio_decode + max_intro);

        let video = extract_spectral_flux(&decode_sound(video, video_decode)?);
        cancel.check()?;
        let studio = extract_spectral_flux(&decode_sound(studio, studio_decode)?);
        // Less than 10 seconds: a broken file, which says nothing about the video
        if video.frames < 250 || studio.frames < 250 {
            return Err(Error::Failed("too little sound".into()));
        }

        // 25-second pieces of the song, so both intro scenes and cuts in the middle are found
        let mut chunks = Vec::new();
        let mut start = 0.0;
        while start + 25.0 <= studio_decode {
            cancel.check()?;
            chunks.extend(align_chunk(&video, &studio, start, 25.0, -12.0, max_intro));
            start += 25.0;
        }
        Ok(build_regions_from_chunks(&chunks).map(|regions| {
            let mut map = regions_map("audio-spectral", video_id, regions);
            map.studio_video_id = Some(studio_id.to_string());
            map
        }))
    }

    /// Records of singers without a channel of their own are on "Release - Topic", which says nothing about the singer.
    pub fn is_without_singer(track: &Track) -> bool {
        matches!(track.raw_artist.trim(), "Release - Topic" | "Various Artists - Topic")
    }

    /// The same track with the singer that YouTube names below such a video.
    pub fn with_singer(&self, track: &Track, cancel: &Cancel) -> Result<Option<Track>, Error> {
        // Many songs have the same name, and only the length tells them apart
        if number(track.duration) == 0.0 || DEDICATED_AUDIO_SOURCES.is_match(&track.source) {
            return Ok(None);
        }
        let Some(video) = self.find_video(&track.raw_title, &track.raw_artist, number(track.duration), cancel)? else { return Ok(None) };
        let info = self.metadata(&video.id, cancel)?;
        let is_same = |r: &Reading| normalize_for_match(&r.title) == normalize_for_match(&track.raw_title);
        let names = names_in(info["description"].as_str().unwrap_or("")).filter(is_same);
        Ok(names.map(|r| Track { title: r.title, raw_artist: format!("{} - Topic", r.artist), artist: r.artist, alternates: vec![], ..track.clone() }))
    }

    fn lyrics_of_video(&self, track: &Track, cancel: &Cancel, convert: &dyn Fn(&str) -> String) -> Result<Option<Lyrics>, Error> {
        let duration = number(track.duration);
        let title = first_non_empty(&track.raw_title, &track.title);
        let artist = first_non_empty(&track.raw_artist, &track.artist);
        let Some(video) = self.find_video(title, artist, duration, cancel)? else { return Ok(None) };
        let info = match self.metadata(&video.id, cancel) {
            Err(Error::Failed(reason)) if engine::is_for_good(&reason) => return Ok(None),
            info => info?,
        };
        let written = info["description"].as_str().unwrap_or("");
        // Recipes and travel plans are many short lines as well
        let is_music = is_in_music(&info) || [title, &video.title].iter().any(|t| MV_HINT.is_match(t) || SONG_HINT.is_match(t)) || has_heading(written);
        let description = if is_music { lyrics_in(written) } else { vec![] };
        let captions = match self.manual_captions(&info, cancel) {
            Ok(captions) => captions.map_or(vec![], |c| c.lines),
            Err(Error::Cancelled) => return Err(Error::Cancelled),
            Err(_) if !description.is_empty() => vec![],
            Err(err) => return Err(err),
        };
        let names = Lyrics { track_name: first_non_empty(&track.title, &video.title).to_string(), artist_name: track.artist.clone(), ..Lyrics::default() };
        let is_translation = !description.is_empty() && are_translated(&captions, &description, &info, &track.title);
        if captions.len() < 5 || is_translation {
            // All at once: what language a song is in cannot be seen in every line
            let plain_lines: Vec<String> = convert(&description.join("\n")).split('\n').filter(|l| !l.is_empty()).map(String::from).collect();
            return Ok((!plain_lines.is_empty()).then_some(Lyrics { plain_lines, from_description: true, ..names }));
        }
        let texts = convert(&captions.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n"));
        let lines: Vec<Line> = captions.into_iter().zip(texts.split('\n')).map(|(l, text)| Line { text: text.into(), ..l }).collect();
        Ok(Some(Lyrics {
            duration: Some(video.duration.filter(|d| *d != 0.0).unwrap_or(duration)),
            plain_lines: lines.iter().map(|l| l.text.clone()).collect(),
            synced_lines: lines,
            from_youtube_cc: true,
            ..names
        }))
    }

    /// When the lyrics database has nothing for a music video, its own subtitles serve as lyrics, or those in its description.
    /// `Error::Unavailable`: YouTube refused or was not reached, so it is worth asking again later.
    pub fn captions_fallback(&self, track: &Track, cancel: &Cancel, convert: &dyn Fn(&str) -> String) -> Result<Option<Lyrics>, Error> {
        if number(track.duration) == 0.0 || DEDICATED_AUDIO_SOURCES.is_match(&track.source) {
            return Ok(None);
        }
        let found = self.lyrics_of_video(track, cancel, convert);
        cancel.check()?;
        found.or_else(|err| match err {
            Error::Cancelled => Err(Error::Cancelled),
            Error::NoEngine => Ok(None),
            // Every time costs a start of yt-dlp
            _ if self.engine_trouble().is_some() => Ok(None),
            _ => Err(Error::Unavailable),
        })
    }
}

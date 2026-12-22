//! Matching lyrics to music videos, which add an intro or story scenes to the song. Three sources are tried:
//! SponsorBlock segments, the video's own subtitles, and finally comparing the sound with the studio track.

mod audio;
mod engine;
mod programs;
mod text;
mod youtube;

pub use audio::{align_chunk, build_regions_from_chunks, extract_spectral_flux, Chunk, Features, SAMPLE_RATE};
pub use engine::{CAN_INSTALL_ENGINE, EngineStatus, InstallStep};
pub use programs::{Programs, Run, RunError, SystemPrograms};
pub use text::compute_title_overlap;

use crate::http::Http;
use crate::types::{Cancel, Error, Line, Lyrics, Region, SyncMap, Track};
use crate::util::{js_len, js_round, round_to, sha1_hex};
use regex::Regex;
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::Duration;
use text::normalize_for_match;

static DEDICATED_AUDIO_SOURCES: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(?:Spotify|Apple Music|KKBOX|SoundCloud|.*YT Music.*|.*Spotify Web.*)$").expect("fixed pattern"));
static MV_HINT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:(?-u:\b)official\s*(?:music\s*)?video(?-u:\b)|(?-u:\b)official\s*m/?v(?-u:\b)|(?-u:\b)m/?v(?-u:\b)|(?-u:\b)music\s*video(?-u:\b))")
        .expect("fixed pattern")
});

pub struct MvSync {
    http: Arc<dyn Http>,
    programs: Arc<dyn Programs>,
    cache_dir: Option<PathBuf>,
    bin_dir: Option<PathBuf>,
    /// Where else the helper programs may be.
    more_dirs: Vec<PathBuf>,
    memory_cache: Mutex<HashMap<String, Option<SyncMap>>>,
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

fn cache_key(track: &Track) -> String {
    let title = first_non_empty(&track.raw_title, &track.title).to_lowercase();
    let seconds = js_round(number(track.duration)) as i64;
    sha1_hex(&format!("mv-sync-v1::{title}::{seconds}"))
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
        Self { http, programs, cache_dir, bin_dir, more_dirs: vec![], memory_cache: Mutex::default() }
    }

    pub fn should_analyze(track: &Track, lyrics: &Lyrics) -> bool {
        if !lyrics.has_synced() || !track.has_accurate_timestamp || number(track.duration) == 0.0 {
            return false;
        }
        if DEDICATED_AUDIO_SOURCES.is_match(&track.source) {
            return false;
        }
        // Only when the length differs noticeably or the title says it is a music video
        duration_difference(track, lyrics) >= 3.0 || MV_HINT.is_match(&track.raw_title)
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
        if !stored.is_object() {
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
        let text = match map {
            Some(map) => serde_json::to_string(map),
            None => Ok(r#"{"none":true}"#.to_string()),
        };
        if let Ok(text) = text {
            // Only a cache: when it cannot be written the video is analysed again next time
            let _ = std::fs::write(dir.join(format!("{key}.json")), text);
        }
    }

    pub fn resolve(&self, track: &Track, lyrics: &Lyrics, cancel: &Cancel, bypass_cache: bool) -> Result<Option<SyncMap>, Error> {
        if !Self::should_analyze(track, lyrics) {
            return Ok(None);
        }
        let key = cache_key(track);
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
        if difference >= 3.0 || MV_HINT.is_match(&track.raw_title) {
            let song = number(lyrics.duration);
            let found = steps.ask(|| {
                let name = first_non_empty(&lyrics.track_name, &track.title);
                let singer = first_non_empty(&lyrics.artist_name, &track.artist);
                self.find_studio_track(name, singer, if song != 0.0 { song } else { duration }, cancel)
            })?;
            if let Some(studio) = found.flatten().filter(|studio| studio.id != video.id) {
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
        let Some(captions) = self.manual_captions(id, cancel)? else { return Ok(None) };
        let offset = caption_offset(&captions.lines, synced);
        Ok(offset.map(|offset_sec| regions_map("youtube-cc", id, vec![Region { from_mv_sec: 0.0, offset_sec }])))
    }

    fn audio_addresses(&self, video_id: &str, studio_id: &str, cancel: &Cancel) -> Result<(String, String), Error> {
        let video = format!("https://www.youtube.com/watch?v={video_id}");
        let studio = format!("https://www.youtube.com/watch?v={studio_id}");
        let args = ["-f", "bestaudio[ext=m4a]/bestaudio", "-g", "--no-warnings", &video, &studio];
        for run in self.yt_dlp_runs(&args, Duration::from_secs(20)) {
            match self.run_text(&run, cancel) {
                Ok(out) => {
                    let mut lines = out.lines().map(str::trim).filter(|line| !line.is_empty());
                    if let (Some(first), Some(second)) = (lines.next(), lines.next()) {
                        return Ok((first.to_string(), second.to_string()));
                    }
                }
                Err(RunError::Cancelled) => return Err(Error::Cancelled),
                Err(_) => {}
            }
        }
        Err(Error::Failed("yt-dlp returned no audio address".into()))
    }

    /// Both sounds at once, as raw samples. When one fails the other is stopped.
    fn decode_both(&self, sources: [(&str, i64); 2], cancel: &Cancel) -> Result<[Vec<u8>; 2], Error> {
        let program = self.ffmpeg_program();
        let gave_up = AtomicBool::new(false);
        let decode = |(address, seconds): (&str, i64)| {
            let (seconds, rate) = (seconds.to_string(), SAMPLE_RATE.to_string());
            let args = ["-nostdin", "-loglevel", "error", "-t", &seconds, "-i", address, "-ac", "1", "-ar", &rate, "-f", "f32le", "pipe:1"];
            let run = Run::new(program.clone(), args, Duration::from_secs(25));
            let result = self.programs.run(&run, &|| cancel.is_cancelled() || gave_up.load(Ordering::SeqCst));
            if result.is_err() {
                gave_up.store(true, Ordering::SeqCst);
            }
            result
        };
        let (first, second) = std::thread::scope(|scope| {
            let first = scope.spawn(|| decode(sources[0]));
            let second = decode(sources[1]);
            (first.join().unwrap_or_else(|_| Err(RunError::Failed("decoder stopped".into()))), second)
        });
        cancel.check()?;
        match (first, second) {
            (Ok(first), Ok(second)) => Ok([first, second]),
            (first, second) => Err(Error::Failed(format!("ffmpeg: {:?}", [first.err(), second.err()]))),
        }
    }

    fn align_by_audio(&self, video_id: &str, studio_id: &str, video_sec: f64, studio_sec: f64, cancel: &Cancel) -> Result<Option<SyncMap>, Error> {
        let (video_url, studio_url) = self.audio_addresses(video_id, studio_id, cancel)?;
        let max_intro = js_round(video_sec - studio_sec + 35.0).clamp(45.0, 110.0);
        let studio_decode = js_round(if studio_sec != 0.0 { studio_sec } else { 180.0 }).min(155.0);
        let video_decode = js_round(if video_sec != 0.0 { video_sec } else { 240.0 }).min(studio_decode + max_intro);

        let [video_pcm, studio_pcm] = self.decode_both([(&video_url, video_decode as i64), (&studio_url, studio_decode as i64)], cancel)?;
        let video = extract_spectral_flux(&video_pcm);
        let studio = extract_spectral_flux(&studio_pcm);
        if video.frames < 250 || studio.frames < 250 {
            return Ok(None);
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

    fn captions_as_lyrics(&self, track: &Track, cancel: &Cancel, convert: &dyn Fn(&str) -> String) -> Result<Option<Lyrics>, Error> {
        let duration = number(track.duration);
        let title = first_non_empty(&track.raw_title, &track.title);
        let artist = first_non_empty(&track.raw_artist, &track.artist);
        let Some(video) = self.find_video(title, artist, duration, cancel)? else { return Ok(None) };
        let Some(captions) = self.manual_captions(&video.id, cancel)? else { return Ok(None) };
        if captions.lines.len() < 5 {
            return Ok(None);
        }
        let lines: Vec<Line> = captions.lines.into_iter().map(|l| Line { text: convert(&l.text), ..l }).collect();
        Ok(Some(Lyrics {
            track_name: first_non_empty(&track.title, &video.title).to_string(),
            artist_name: track.artist.clone(),
            duration: Some(video.duration.filter(|d| *d != 0.0).unwrap_or(duration)),
            plain_lines: lines.iter().map(|l| l.text.clone()).collect(),
            synced_lines: lines,
            from_youtube_cc: true,
            ..Lyrics::default()
        }))
    }

    /// When the lyrics database has nothing for a music video, its own subtitles serve as lyrics.
    pub fn captions_fallback(&self, track: &Track, cancel: &Cancel, convert: &dyn Fn(&str) -> String) -> Result<Option<Lyrics>, Error> {
        if number(track.duration) == 0.0 || DEDICATED_AUDIO_SOURCES.is_match(&track.source) {
            return Ok(None);
        }
        match self.captions_as_lyrics(track, cancel, convert) {
            Err(Error::Cancelled) => Err(Error::Cancelled),
            result => {
                cancel.check()?;
                Ok(result.unwrap_or(None))
            }
        }
    }
}

//! What the parts of the program hand to each other. Times are seconds, `*_at` / `captured_at` are Unix milliseconds.

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// One way to read a video title.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Reading {
    pub artist: String,
    pub title: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    pub is_manual: bool,
    pub raw_title: String,
    pub raw_artist: String,
    pub title: String,
    pub artist: String,
    pub alternates: Vec<Reading>,
    pub album: String,
    pub duration: Option<f64>,
    pub elapsed_time: Option<f64>,
    pub is_playing: bool,
    pub playback_rate: f64,
    pub source: String,
    pub captured_at: f64,
    pub has_accurate_timestamp: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Word {
    pub time: f64,
    pub end: f64,
    pub text: String,
}

/// `end` and `words` are only known for word-by-word lyrics. The texts of the words add up to the line.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub time: f64,
    #[serde(default)]
    pub end: Option<f64>,
    pub text: String,
    #[serde(default)]
    pub words: Option<Vec<Word>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Credit {
    pub text: String,
    pub url: String,
    #[serde(rename = "submitterUrl")]
    pub submitter_url: String,
}

/// Lyrics as they are shown.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lyrics {
    pub track_name: String,
    pub artist_name: String,
    pub duration: Option<f64>,
    pub instrumental: bool,
    pub synced_lines: Vec<Line>,
    pub plain_lines: Vec<String>,
    /// The names in the lyrics database, when they show that the video title was read the wrong way.
    pub reading: Option<Reading>,
    /// These are the captions of the video itself, so they are already on its timeline.
    pub from_youtube_cc: bool,
    /// These were written in the description of the video, so there are no times.
    pub from_description: bool,
    /// Replaced by word-by-word lyrics (which may still have single lines without words).
    pub has_word_timing: bool,
    /// The user chose them, so nothing else may take their place.
    pub is_picked: bool,
    pub word_credit: Option<Credit>,
}

impl Lyrics {
    pub fn has_synced(&self) -> bool {
        !self.synced_lines.is_empty()
    }
    pub fn has_plain(&self) -> bool {
        !self.plain_lines.is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Region {
    #[serde(rename = "fromMvSec")]
    pub from_mv_sec: f64,
    #[serde(rename = "offsetSec")]
    pub offset_sec: f64,
}

/// How positions in a music video relate to positions in the song. Serialized as the Electron version stored it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SyncMap {
    /// "sponsorblock" (uses `segments`) or "regions"
    pub kind: String,
    /// "sponsorblock" | "youtube-cc" | "audio-spectral"
    pub method: String,
    pub video_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub studio_video_id: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub segments: Vec<[f64; 2]>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub regions: Vec<Region>,
    pub summary_offset_sec: f64,
    pub has_mid_cut: bool,
}

/// Tells work in the background that nobody waits for it any more.
#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
    pub fn check(&self) -> Result<(), Error> {
        if self.is_cancelled() {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    /// Stopped through `Cancel`; never something to report.
    Cancelled,
    /// Nothing was found, but a source could not be asked, so this is not "the song has no lyrics".
    Unavailable,
    /// The program that asks YouTube is not installed. Asking again would be no use.
    NoEngine,
    /// Asked to slow down by the server.
    RateLimited,
    Failed(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Cancelled => write!(f, "Aborted"),
            Error::Unavailable => write!(f, "A lyrics source could not be reached"),
            Error::NoEngine => write!(f, "yt-dlp is not installed"),
            Error::RateLimited => write!(f, "Too many requests"),
            Error::Failed(text) => write!(f, "{text}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(err: std::io::Error) -> Self {
        Error::Failed(err.to_string())
    }
}

impl From<serde_json::Error> for Error {
    fn from(err: serde_json::Error) -> Self {
        Error::Failed(err.to_string())
    }
}

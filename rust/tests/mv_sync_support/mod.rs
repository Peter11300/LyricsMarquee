//! Fakes for the internet and the helper programs, and the random inputs the JavaScript tests use.
#![allow(dead_code)] // every test file uses its own part

use lyrics_marquee::http::{Http, Progress, Request, Response};
use lyrics_marquee::mv_sync::{Programs, Run, RunError};
use lyrics_marquee::types::{Cancel, Error};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

type Answer = Box<dyn Fn(&Request) -> Result<(u16, Vec<u8>), Error> + Send + Sync>;
type Download = Box<dyn Fn(&str, &Path) -> Result<(), Error> + Send + Sync>;
type Program = Box<dyn Fn(&Run, &dyn Fn() -> bool) -> Result<Vec<u8>, RunError> + Send + Sync>;

pub struct FakeHttp {
    answer: Answer,
    on_download: Download,
    pub requests: Mutex<Vec<Request>>,
}

impl FakeHttp {
    pub fn new(answer: impl Fn(&Request) -> Result<(u16, Vec<u8>), Error> + Send + Sync + 'static) -> Self {
        Self { answer: Box::new(answer), on_download: Box::new(|_, _| Err(Error::Failed("no downloads".into()))), requests: Mutex::default() }
    }
    pub fn downloads(mut self, download: impl Fn(&str, &Path) -> Result<(), Error> + Send + Sync + 'static) -> Self {
        self.on_download = Box::new(download);
        self
    }
    pub fn asked(&self) -> Vec<String> {
        self.requests.lock().unwrap().iter().map(|r| r.url.clone()).collect()
    }
}

impl Http for FakeHttp {
    fn send(&self, request: &Request, cancel: &Cancel) -> Result<Response, Error> {
        cancel.check()?;
        self.requests.lock().unwrap().push(request.clone());
        let (status, body) = (self.answer)(request)?;
        Ok(Response { status, headers: Vec::new(), body })
    }
    fn download(&self, url: &str, _user_agent: &str, file: &Path, progress: Progress) -> Result<(), Error> {
        progress(1, 3);
        (self.on_download)(url, file)?;
        progress(3, 3);
        Ok(())
    }
}

pub struct FakePrograms {
    program: Program,
    pub runs: Mutex<Vec<Run>>,
}

impl FakePrograms {
    pub fn new(program: impl Fn(&Run, &dyn Fn() -> bool) -> Result<Vec<u8>, RunError> + Send + Sync + 'static) -> Self {
        Self { program: Box::new(program), runs: Mutex::default() }
    }
    /// Nothing is installed.
    pub fn none() -> Self {
        Self::new(|_, _| Err(RunError::Failed("not found".into())))
    }
}

impl Programs for FakePrograms {
    fn run(&self, run: &Run, stop: &dyn Fn() -> bool) -> Result<Vec<u8>, RunError> {
        self.runs.lock().unwrap().push(run.clone());
        (self.program)(run, stop)
    }
}

pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!("lm-mv-test-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst));
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
    pub fn files(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.0).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// mulberry32, as it was used for fixtures/mv_sync.json
pub struct Rng(u32);

impl Rng {
    pub fn new(seed: u32) -> Self {
        Self(seed)
    }
    pub fn raw(&mut self) -> u32 {
        self.0 = self.0.wrapping_add(0x6d2b79f5);
        let a = self.0;
        let mut t = (a ^ (a >> 15)).wrapping_mul(1 | a);
        t = t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t)) ^ t;
        t ^ (t >> 14)
    }
    pub fn next(&mut self) -> f64 {
        self.raw() as f64 / 4294967296.0
    }
    pub fn int(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next() * (hi - lo + 1) as f64) as i64
    }
}

/// The same noise as in fixtures/mv_sync.json
pub fn song(seed: u32, count: usize) -> Vec<f32> {
    let mut r = Rng::new(seed);
    let mut level = 0.0f64;
    (0..count)
        .map(|i| {
            if i % 400 == 0 {
                level = (r.raw() % 16) as f64 / 16.0;
            }
            (((r.raw() >> 8) as f64 / 16777216.0 - 0.5) * level) as f32
        })
        .collect()
}

/// What yt-dlp answers: the sound file of the song, then that of the video. Both are fixtures/mv_sound.m4a, which has 10
/// seconds of one noise and 40 of another, and begin at these seconds of it.
pub fn sound_files(song: i32, video: i32) -> Vec<u8> {
    let from = |second: i32| {
        let mut file = include_bytes!("../fixtures/mv_sound.m4a").to_vec();
        let list = file.windows(4).position(|w| w == b"elst").unwrap();
        file[list + 16..list + 20].copy_from_slice(&(second * 44_100).to_be_bytes());
        file
    };
    [from(song), from(video)].concat()
}

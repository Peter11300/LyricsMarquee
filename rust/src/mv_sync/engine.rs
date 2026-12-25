//! The helper program, yt-dlp: finding, checking, installing it and keeping it up to date. YouTube changes all the time,
//! and a yt-dlp that is some months old may get nothing from it any more.

use super::programs::{Run, RunError};
use super::MvSync;
use crate::http::Request;
use crate::lyrics_service::regex;
use crate::types::{Cancel, Error};
use crate::util::{js_round, sha256_of};
use std::path::{Path, PathBuf};
use std::sync::PoisonError;
use std::time::Duration;

const YT_DLP_URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe";
/// The checksums of the same release. They also tell whether there is a newer one.
const CHECKSUMS_URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/SHA2-256SUMS";

const PROGRAM: &str = "yt-dlp.exe";
/// Until it is known to be whole and to run.
const NEW_PROGRAM: &str = "yt-dlp-new.exe";
/// The one that was running while it was replaced.
const OLD_PROGRAM: &str = "yt-dlp-old.exe";
/// Not needed any more, or left behind when the computer was switched off. Versions up to 2.1.1 downloaded ffmpeg.
pub(super) const LEFT_BEHIND: [&str; 7] = [NEW_PROGRAM, OLD_PROGRAM, "yt-dlp.exe.tmp", "ffmpeg.exe", "ffmpeg.exe.tmp", "ffmpeg-tmp.zip", "ffmpeg-tmp.zip.tmp"];

/// yt-dlp.exe unpacks itself at every start, which takes long on a busy computer.
const START_TIMEOUT: Duration = Duration::from_secs(60);
/// So many different videos without an answer in a row are more than bad luck: YouTube refuses about every fourth visit.
const TROUBLE_AFTER: usize = 3;

/// Elsewhere the user has to install it.
pub const CAN_INSTALL_ENGINE: bool = cfg!(windows);

/// Where Homebrew puts programs. A program started from the Finder does not have these folders on its PATH.
pub(super) fn homebrew_dirs() -> Vec<PathBuf> {
    if cfg!(target_os = "macos") { ["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from).into() } else { vec![] }
}

/// Why yt-dlp could not be installed or brought up to date.
#[derive(Clone, Debug, PartialEq)]
pub struct EngineError {
    /// For the user.
    pub message: String,
    /// There is none that runs. Otherwise the one that is there goes on.
    pub is_unusable: bool,
}

/// What yt-dlp is asked for. YouTube may refuse one and not the other.
#[derive(Clone, Copy)]
pub(super) enum Asked {
    Metadata,
    Sound,
}

/// The videos in a row that yt-dlp got nothing from.
#[derive(Default)]
pub(super) struct Failures {
    videos: [Vec<String>; 2],
    /// What yt-dlp said last.
    reason: String,
}

/// YouTube shows this video only to some, whoever asks and however often.
pub(super) fn is_for_good(reason: &str) -> bool {
    regex!(r"(?i)private video|confirm your age|in your country|members[- ]only|has been removed|been terminated").is_match(reason)
}

fn replace(new: &Path, own: &Path) -> std::io::Result<()> {
    if std::fs::rename(new, own).is_ok() {
        return Ok(());
    }
    // A program that is running can get another name, but not be replaced
    let old = own.with_file_name(OLD_PROGRAM);
    let _ = std::fs::remove_file(&old);
    std::fs::rename(own, &old)?;
    std::fs::rename(new, own).inspect_err(|_| drop(std::fs::rename(&old, own)))
}

impl MvSync {
    fn local_program(&self, name: &str) -> Option<PathBuf> {
        let name = format!("{name}{}", std::env::consts::EXE_SUFFIX);
        self.bin_dir.iter().chain(&self.more_dirs).map(|dir| dir.join(&name)).find(|file| file.exists())
    }

    /// Every way yt-dlp may be there, best first.
    pub(super) fn yt_dlp_runs(&self, args: &[&str], timeout: Duration) -> Vec<Run> {
        let own = args.iter().map(|a| a.to_string());
        // Elsewhere it does not unpack itself
        let temp = self.temp_dir().filter(|_| cfg!(windows));
        let mut list: Vec<Run> = self.local_program("yt-dlp").into_iter().map(|p| Run::new(p, own.clone(), timeout)).collect();
        list.push(Run::new("yt-dlp", own.clone(), timeout));
        // The one macOS brings only asks the user to install tools for developers
        let python = if cfg!(target_os = "macos") { self.local_program("python3") } else { Some("python".into()) };
        list.extend(python.map(|python| Run::new(python, ["-m".to_string(), "yt_dlp".to_string()].into_iter().chain(own), timeout)));
        list.into_iter().map(|run| Run { temp: temp.clone(), ..run }).collect()
    }

    pub(super) fn temp_dir(&self) -> Option<PathBuf> {
        Some(self.bin_dir.as_ref()?.join("temp"))
    }

    /// yt-dlp ends with an error when its file is replaced meanwhile, so that has to wait.
    pub(super) fn ask_engine(&self, run: &Run, cancel: &Cancel) -> Result<Vec<u8>, RunError> {
        let _used = self.engine_file.read().unwrap_or_else(PoisonError::into_inner);
        self.programs.run(run, &|| cancel.is_cancelled())
    }

    /// Standard output as trimmed text.
    pub(super) fn run_text(&self, run: &Run, cancel: &Cancel) -> Result<String, RunError> {
        let out = self.ask_engine(run, cancel)?;
        Ok(String::from_utf8_lossy(&out).trim().to_string())
    }

    /// Whether the sound of videos can be compared.
    pub fn engine_ready(&self) -> bool {
        let works = |run: Run| self.programs.run(&run, &|| false).is_ok();
        self.local_program("yt-dlp").is_some() || self.yt_dlp_runs(&["--version"], Duration::from_secs(4)).into_iter().any(works)
    }

    fn starts(&self, run: &Run) -> bool {
        // One that takes long says nothing against the program
        matches!(self.programs.run(run, &|| false), Ok(_) | Err(RunError::TimedOut))
    }

    /// Unlike `engine_ready` this starts the program, as a file that is there may be broken or blocked.
    fn engine_runs(&self) -> bool {
        self.yt_dlp_runs(&["--version"], START_TIMEOUT).iter().any(|run| self.starts(run))
    }

    pub(super) fn engine_answered(&self, what: Asked) {
        self.failures.lock().unwrap_or_else(PoisonError::into_inner).videos[what as usize].clear();
    }

    pub(super) fn engine_failed(&self, what: Asked, video: &str, reason: String) {
        if is_for_good(&reason) {
            return;
        }
        let mut failures = self.failures.lock().unwrap_or_else(PoisonError::into_inner);
        let videos = &mut failures.videos[what as usize];
        // One video may be blocked in this country, however often it is asked for
        if videos.len() < TROUBLE_AFTER && !videos.iter().any(|v| v == video) {
            videos.push(video.into());
        }
        failures.reason = reason;
    }

    /// What yt-dlp said when it got nothing from several videos in a row. `None` = it works, as far as is known.
    pub fn engine_trouble(&self) -> Option<String> {
        let failures = self.failures.lock().unwrap_or_else(PoisonError::into_inner);
        failures.videos.iter().any(|v| v.len() >= TROUBLE_AFTER).then(|| failures.reason.clone())
    }

    fn published_checksum(&self) -> Result<String, Error> {
        let answer = self.http.send(&Request::get(CHECKSUMS_URL).timeout(Duration::from_secs(30)), &Cancel::new())?;
        if !answer.ok() {
            return Err(Error::Failed(format!("HTTP {}", answer.status)));
        }
        let text = answer.text();
        let mut rows = text.lines().filter_map(|row| row.split_once(char::is_whitespace));
        let found = rows.find(|(_, name)| name.trim_start_matches([' ', '*']) == PROGRAM).map(|(sum, _)| sum.to_lowercase());
        found.filter(|sum| sum.len() == 64).ok_or_else(|| Error::Failed("No checksum for yt-dlp.exe".into()))
    }

    fn download_program(&self, file: &Path, checksum: &str, progress: &mut dyn FnMut(u32)) -> Result<(), Error> {
        self.http.download(YT_DLP_URL, super::youtube::BROWSER_UA, file, &mut |received, total| {
            if total > 0 {
                progress(js_round(received as f64 / total as f64 * 100.0).min(99.0) as u32);
            }
        })?;
        if sha256_of(file)? != checksum {
            return Err(Error::Failed("下載檔案與發佈的檔案不同".into()));
        }
        if !self.starts(&Run { temp: self.temp_dir(), ..Run::new(file, ["--version"], START_TIMEOUT) }) {
            return Err(Error::Failed("安裝完成但無法執行，請確認防毒軟體未攔截".into()));
        }
        Ok(())
    }

    /// True when there is another file now.
    fn bring_up_to_date(&self, own: &Path, progress: &mut dyn FnMut(u32)) -> Result<bool, Error> {
        let checksum = self.published_checksum()?;
        if sha256_of(own).is_ok_and(|sum| sum == checksum) {
            return if self.engine_runs() { Ok(false) } else { Err(Error::Failed("安裝完成但無法執行，請確認防毒軟體未攔截".into())) };
        }
        progress(0);
        let new = own.with_file_name(NEW_PROGRAM);
        let result = self.download_program(&new, &checksum, progress).and_then(|()| {
            let _alone = self.engine_file.write().unwrap_or_else(PoisonError::into_inner);
            Ok(replace(&new, own)?)
        });
        if result.is_err() {
            let _ = std::fs::remove_file(&new);
        }
        result.map(|()| true)
    }

    /// Downloads yt-dlp when it is missing or not the newest one; `progress` gets percents. One that the user has
    /// installed is left alone, and is enough unless `even_beside_others`.
    pub fn install_engine(&self, even_beside_others: bool, progress: &mut dyn FnMut(u32)) -> Result<bool, EngineError> {
        let result = match &self.bin_dir {
            Some(dir) if CAN_INSTALL_ENGINE => {
                let own = dir.join(PROGRAM);
                if !own.exists() && !even_beside_others && self.engine_ready() {
                    return Ok(false);
                }
                std::fs::create_dir_all(dir).map_err(Error::from).and_then(|()| self.bring_up_to_date(&own, progress))
            }
            _ => Err(Error::Failed("目前僅支援 Windows 自動安裝".into())),
        };
        if result == Ok(true) {
            *self.failures.lock().unwrap_or_else(PoisonError::into_inner) = Failures::default();
        }
        result.map_err(|err| {
            let message = match err.to_string() {
                text if text.is_empty() => "下載失敗".into(),
                text if text.starts_with("HTTP ") => format!("Download failed ({text})"),
                text => text,
            };
            EngineError { message, is_unusable: !self.engine_runs() }
        })
    }
}

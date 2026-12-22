//! The two helper programs, yt-dlp and ffmpeg: finding, checking and installing them.

use super::programs::{Run, RunError};
use super::MvSync;
use crate::types::{Cancel, Error};
use crate::util::js_round;
use std::path::{Path, PathBuf};
use std::time::Duration;

const YT_DLP_URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe";
const FFMPEG_URL: &str = "https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip";

/// Elsewhere the user has to install the programs.
pub const CAN_INSTALL_ENGINE: bool = cfg!(windows);

/// Where Homebrew puts programs. A program started from the Finder does not have these folders on its PATH.
pub(super) fn homebrew_dirs() -> Vec<PathBuf> {
    if cfg!(target_os = "macos") { ["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from).into() } else { vec![] }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EngineStatus {
    pub has_ffmpeg: bool,
    pub has_yt_dlp: bool,
}

impl EngineStatus {
    pub fn ready(&self) -> bool {
        self.has_ffmpeg && self.has_yt_dlp
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InstallStep {
    YtDlp(u32),
    Ffmpeg(u32),
    Finishing,
}

/// Downloads into `<name>.tmp` first, so a broken download never looks like an installed program.
fn temporary(dest: &Path) -> PathBuf {
    let mut name = dest.as_os_str().to_owned();
    name.push(".tmp");
    PathBuf::from(name)
}

/// The tar that comes with Windows (bsdtar) reads zip files. Never one found on PATH.
fn system_tar() -> PathBuf {
    let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    PathBuf::from(windows).join("System32").join("tar.exe")
}

impl MvSync {
    fn local_program(&self, name: &str) -> Option<PathBuf> {
        let name = format!("{name}{}", std::env::consts::EXE_SUFFIX);
        self.bin_dir.iter().chain(&self.more_dirs).map(|dir| dir.join(&name)).find(|file| file.exists())
    }

    pub(super) fn ffmpeg_program(&self) -> PathBuf {
        self.local_program("ffmpeg").unwrap_or_else(|| "ffmpeg".into())
    }

    /// Every way yt-dlp may be there, best first.
    pub(super) fn yt_dlp_runs(&self, args: &[&str], timeout: Duration) -> Vec<Run> {
        let own = args.iter().map(|a| a.to_string());
        let mut list: Vec<Run> = self.local_program("yt-dlp").into_iter().map(|p| Run::new(p, own.clone(), timeout)).collect();
        list.push(Run::new("yt-dlp", own.clone(), timeout));
        // The one macOS brings only asks the user to install tools for developers
        let python = if cfg!(target_os = "macos") { self.local_program("python3") } else { Some("python".into()) };
        list.extend(python.map(|python| Run::new(python, ["-m".to_string(), "yt_dlp".to_string()].into_iter().chain(own), timeout)));
        list
    }

    /// Standard output as trimmed text.
    pub(super) fn run_text(&self, run: &Run, cancel: &Cancel) -> Result<String, RunError> {
        let out = self.programs.run(run, &|| cancel.is_cancelled())?;
        Ok(String::from_utf8_lossy(&out).trim().to_string())
    }

    fn works(&self, run: Run) -> bool {
        self.programs.run(&run, &|| false).is_ok()
    }

    pub fn engine_status(&self) -> EngineStatus {
        let timeout = Duration::from_secs(4);
        let has_ffmpeg = self.local_program("ffmpeg").is_some() || self.works(Run::new("ffmpeg", ["-version"], timeout));
        let has_yt_dlp = self.local_program("yt-dlp").is_some() || self.yt_dlp_runs(&["--version"], timeout).into_iter().any(|run| self.works(run));
        EngineStatus { has_ffmpeg, has_yt_dlp }
    }

    fn download(&self, url: &str, dest: &Path, progress: &mut dyn FnMut(u32)) -> Result<(), Error> {
        let part = temporary(dest);
        let result = self.http.download(url, super::youtube::BROWSER_UA, &part, &mut |received, total| {
            if total > 0 {
                progress(js_round(received as f64 / total as f64 * 100.0).min(99.0) as u32);
            }
        });
        let result = result.and_then(|()| Ok(std::fs::rename(&part, dest)?));
        if result.is_err() {
            let _ = std::fs::remove_file(&part);
        }
        result
    }

    /// Takes the first `ffmpeg.exe` out of the archive.
    fn extract_ffmpeg(&self, zip: &Path, dest: &Path) -> Result<(), Error> {
        let zip = zip.to_string_lossy().into_owned();
        let failed = |err: RunError| Error::Failed(format!("tar.exe: {err:?}"));
        let list = Run::new(system_tar(), ["-tf", &zip], Duration::from_secs(30));
        let names = self.run_text(&list, &Cancel::new()).map_err(failed)?;
        let entry = names
            .lines()
            .find(|name| name.rsplit('/').next().is_some_and(|file| file.eq_ignore_ascii_case("ffmpeg.exe")))
            .ok_or_else(|| Error::Failed("ffmpeg.exe not found in archive".into()))?;
        let part = temporary(dest);
        let mut extract = Run::new(system_tar(), ["-xOf", &zip, "--", entry], Duration::from_secs(30));
        extract.into = Some(part.clone());
        let result = self.programs.run(&extract, &|| false).map_err(failed).and_then(|_| Ok(std::fs::rename(&part, dest)?));
        if result.is_err() {
            let _ = std::fs::remove_file(&part);
        }
        result
    }

    fn install_missing(&self, bin_dir: &Path, progress: &mut dyn FnMut(InstallStep)) -> Result<(), Error> {
        std::fs::create_dir_all(bin_dir)?;
        let status = self.engine_status();
        if !status.has_yt_dlp {
            progress(InstallStep::YtDlp(0));
            self.download(YT_DLP_URL, &bin_dir.join("yt-dlp.exe"), &mut |pct| progress(InstallStep::YtDlp(pct)))?;
        }
        if !status.has_ffmpeg {
            progress(InstallStep::Ffmpeg(0));
            let zip = bin_dir.join("ffmpeg-tmp.zip");
            self.download(FFMPEG_URL, &zip, &mut |pct| progress(InstallStep::Ffmpeg(pct)))?;
            progress(InstallStep::Finishing);
            let result = self.extract_ffmpeg(&zip, &bin_dir.join("ffmpeg.exe"));
            let _ = std::fs::remove_file(&zip);
            result?;
        }
        Ok(())
    }

    /// Downloads what is missing. The error is a message for the user.
    pub fn install_engine(&self, progress: &mut dyn FnMut(InstallStep)) -> Result<(), String> {
        let bin_dir = match &self.bin_dir {
            Some(dir) if CAN_INSTALL_ENGINE => dir,
            _ => return Err("目前僅支援 Windows 自動安裝".into()),
        };
        self.install_missing(bin_dir, progress).map_err(|err| match err.to_string() {
            text if text.is_empty() => "下載失敗".into(),
            text if text.starts_with("HTTP ") => format!("Download failed ({text})"),
            text => text,
        })?;
        if self.engine_status().ready() {
            Ok(())
        } else {
            Err("安裝完成但無法執行，請確認防毒軟體未攔截".into())
        }
    }
}

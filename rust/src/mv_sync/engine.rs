//! The helper program, yt-dlp: finding, checking and installing it.

use super::programs::{Run, RunError};
use super::MvSync;
use crate::types::{Cancel, Error};
use crate::util::js_round;
use std::path::{Path, PathBuf};
use std::time::Duration;

const YT_DLP_URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe";

/// Elsewhere the user has to install it.
pub const CAN_INSTALL_ENGINE: bool = cfg!(windows);

/// Where Homebrew puts programs. A program started from the Finder does not have these folders on its PATH.
pub(super) fn homebrew_dirs() -> Vec<PathBuf> {
    if cfg!(target_os = "macos") { ["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from).into() } else { vec![] }
}

/// Downloads into `<name>.tmp` first, so a broken download never looks like an installed program.
fn temporary(dest: &Path) -> PathBuf {
    let mut name = dest.as_os_str().to_owned();
    name.push(".tmp");
    PathBuf::from(name)
}

impl MvSync {
    fn local_program(&self, name: &str) -> Option<PathBuf> {
        let name = format!("{name}{}", std::env::consts::EXE_SUFFIX);
        self.bin_dir.iter().chain(&self.more_dirs).map(|dir| dir.join(&name)).find(|file| file.exists())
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

    /// Whether the sound of videos can be compared.
    pub fn engine_ready(&self) -> bool {
        let works = |run: Run| self.programs.run(&run, &|| false).is_ok();
        self.local_program("yt-dlp").is_some() || self.yt_dlp_runs(&["--version"], Duration::from_secs(4)).into_iter().any(works)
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

    /// Downloads it when it is missing; `progress` gets percents. The error is a message for the user.
    pub fn install_engine(&self, progress: &mut dyn FnMut(u32)) -> Result<(), String> {
        let bin_dir = match &self.bin_dir {
            Some(dir) if CAN_INSTALL_ENGINE => dir,
            _ => return Err("目前僅支援 Windows 自動安裝".into()),
        };
        if self.engine_ready() {
            return Ok(());
        }
        progress(0);
        let result = std::fs::create_dir_all(bin_dir).map_err(Error::from).and_then(|()| self.download(YT_DLP_URL, &bin_dir.join("yt-dlp.exe"), progress));
        result.map_err(|err| match err.to_string() {
            text if text.is_empty() => "下載失敗".into(),
            text if text.starts_with("HTTP ") => format!("Download failed ({text})"),
            text => text,
        })?;
        if self.engine_ready() {
            Ok(())
        } else {
            Err("安裝完成但無法執行，請確認防毒軟體未攔截".into())
        }
    }
}

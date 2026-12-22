//! Looks for a newer release on GitHub and downloads its installer.

use crate::http::{Http, Request, USER_AGENT};
use crate::types::{Cancel, Error};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

const LATEST_RELEASE_API: &str = "https://api.github.com/repos/Peter11300/LyricsMarquee/releases/latest";
const RELEASES_PAGE: &str = "https://github.com/Peter11300/LyricsMarquee/releases/latest";
const MIN_INSTALLER_BYTES: u64 = 1024 * 1024;
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Debug, PartialEq)]
pub struct Installer {
    pub name: String,
    pub url: String,
    /// 0: not known.
    pub size: u64,
    /// SHA-256 as GitHub tells it, "" when it does not.
    pub hash: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UpdateInfo {
    pub has_update: bool,
    pub latest_version: String,
    pub release_url: String,
    /// `None`: there is nothing this program could install by itself.
    pub installer: Option<Installer>,
}

/// "v1.2.3-beta.1" -> [1, 2, 3]
fn parse_version(text: &str) -> [u64; 3] {
    let numbers = text.trim().trim_start_matches(['v', 'V']).split('-').next().unwrap_or("").split('.').map(|n| n.parse().ok()).collect::<Option<Vec<u64>>>();
    let n = numbers.unwrap_or_default();
    [0, 1, 2].map(|i| n.get(i).copied().unwrap_or(0))
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    parse_version(candidate) > parse_version(current)
}

/// Only addresses of GitHub itself: the file is run on this computer.
fn is_from_github(url: &str) -> bool {
    url.starts_with("https://github.com/Peter11300/LyricsMarquee/")
}

const INSTALLER_ENDING: &str = if cfg!(target_os = "macos") { ".dmg" } else { ".exe" };

/// For this kind of computer, else one that may do.
fn choose(files: &[Installer]) -> Option<&Installer> {
    let with = |parts: &[&str]| files.iter().find(|f| parts.iter().any(|p| f.name.to_lowercase().contains(p)));
    let best = match (cfg!(target_os = "macos"), std::env::consts::ARCH) {
        (true, "aarch64") => with(&["arm64"]).or_else(|| with(&["universal"])),
        (true, _) => with(&["x64", "intel", "universal"]).or_else(|| files.iter().find(|f| !f.name.to_lowercase().contains("arm64"))),
        _ => with(&["setup"]),
    };
    // A program for the new processors does not run on the old ones
    let is_old_mac = cfg!(target_os = "macos") && std::env::consts::ARCH != "aarch64";
    best.or(files.first().filter(|_| !is_old_mac))
}

fn pick_installer(assets: &Value) -> Option<Installer> {
    let files: Vec<Installer> = assets.as_array()?.iter().filter_map(|asset| {
        let name = asset["name"].as_str().filter(|n| n.to_lowercase().ends_with(INSTALLER_ENDING))?;
        let url = asset["browser_download_url"].as_str().filter(|u| is_from_github(u))?;
        let hash = asset["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).unwrap_or("").to_lowercase();
        Some(Installer { name: name.into(), url: url.into(), size: asset["size"].as_u64().unwrap_or(0), hash })
    }).collect();
    choose(&files).cloned()
}

pub fn check(http: &dyn Http, current: &str) -> Result<UpdateInfo, Error> {
    let request = Request::get(LATEST_RELEASE_API).header("Accept", "application/vnd.github+json");
    let answer = http.send(&request, &Cancel::new())?;
    if !answer.ok() {
        return Err(Error::Failed(format!("HTTP {}", answer.status)));
    }
    let data = answer.json()?;
    let latest = data["tag_name"].as_str().unwrap_or("").trim().trim_start_matches(['v', 'V']);
    Ok(UpdateInfo {
        has_update: is_newer(latest, current),
        latest_version: if latest.is_empty() { current } else { latest }.into(),
        release_url: data["html_url"].as_str().filter(|u| is_from_github(u)).unwrap_or(RELEASES_PAGE).into(),
        installer: pick_installer(&data["assets"]),
    })
}

fn verify(file: &Path, installer: &Installer) -> Result<(), Error> {
    let size = std::fs::metadata(file)?.len();
    if size < MIN_INSTALLER_BYTES {
        return Err(Error::Failed("下載檔案異常過小".into()));
    }
    let hash: String = Sha256::digest(std::fs::read(file)?).iter().map(|byte| format!("{byte:02x}")).collect();
    if installer.size > 0 && installer.size != size || !installer.hash.is_empty() && installer.hash != hash {
        return Err(Error::Failed("下載檔案與發佈的檔案不同".into()));
    }
    let mut opened = std::fs::File::open(file)?;
    // A program begins with "MZ"; the last 512 bytes of a disk image begin with "koly"
    let (place, magic): (SeekFrom, &[u8]) = if cfg!(target_os = "macos") { (SeekFrom::End(-512), b"koly") } else { (SeekFrom::Start(0), b"MZ") };
    let mut found = vec![0u8; magic.len()];
    opened.seek(place)?;
    opened.read_exact(&mut found)?;
    if found != magic {
        return Err(Error::Failed("下載檔案格式驗證失敗".into()));
    }
    Ok(())
}

/// Downloads into `dir` and returns the file. `progress` gets percent, 100 only when the file is whole and checked.
pub fn download(http: &dyn Http, installer: &Installer, dir: &Path, progress: &mut dyn FnMut(u32)) -> Result<PathBuf, Error> {
    let name: String = installer.name.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' }).collect();
    let file = dir.join(name);
    http.download(&installer.url, USER_AGENT, &file, &mut |received, total| {
        let total = if total > 0 { total } else { installer.size };
        if total > 0 {
            progress(((received * 100 / total) as u32).min(99));
        }
    })?;
    if let Err(err) = verify(&file, installer) {
        let _ = std::fs::remove_file(&file);
        return Err(err);
    }
    progress(100);
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::{Progress, Response};
    use crate::user_file::tests::TempDir;
    use serde_json::json;

    struct Fake {
        body: Vec<u8>,
        status: u16,
    }
    impl Http for Fake {
        fn send(&self, _: &Request, _: &Cancel) -> Result<Response, Error> {
            Ok(Response { status: self.status, headers: vec![], body: self.body.clone() })
        }
        fn download(&self, _: &str, _: &str, file: &Path, progress: Progress) -> Result<(), Error> {
            std::fs::write(file, &self.body)?;
            (1..=4).for_each(|i| progress(self.body.len() as u64 * i / 4, self.body.len() as u64));
            Ok(())
        }
    }

    const BASE: &str = "https://github.com/Peter11300/LyricsMarquee/releases/download/v9.0.0";

    #[test]
    fn compares_versions_as_numbers() {
        for (a, b, newer) in [("1.10.0", "1.9.9", true), ("v2.0.0", "2.0.0", false), ("2.0", "1.9.9", true), ("2.0.1-beta.1", "2.0.0", true), ("abc", "0.0.1", false), ("", "1.0.0", false), ("1.5.1", "2.0.0", false)] {
            assert_eq!(is_newer(a, b), newer, "{a} {b}");
        }
    }

    #[test]
    fn finds_the_installer_and_ignores_files_from_elsewhere() {
        let asset = |name: &str, url: String| json!({ "name": name, "browser_download_url": url, "size": 5, "digest": "sha256:AB12" });
        let release = json!({ "tag_name": "v9.0.0", "html_url": "https://evil.example/", "assets": [
            asset("a.dmg", format!("{BASE}/a.dmg")), asset("Evil-Setup.exe", "https://evil.example/Setup.exe".into()),
            asset("LyricsMarquee.exe", format!("{BASE}/x.exe")), asset("LyricsMarquee-Setup-9.0.0.exe", format!("{BASE}/s.exe")), json!(null)
        ] });
        let info = check(&Fake { body: release.to_string().into(), status: 200 }, "2.0.0").unwrap();
        assert!(info.has_update);
        assert_eq!((info.latest_version.as_str(), info.release_url.as_str()), ("9.0.0", RELEASES_PAGE));
        let installer = info.installer.unwrap();
        assert_eq!(installer.url, format!("{BASE}/{}", if cfg!(target_os = "macos") { "a.dmg" } else { "s.exe" }));
        assert_eq!((installer.size, installer.hash.as_str()), (5, "ab12"));
        assert!(check(&Fake { body: vec![], status: 403 }, "2.0.0").is_err());
        assert!(check(&Fake { body: b"<html>".to_vec(), status: 200 }, "2.0.0").is_err());
        assert!(!check(&Fake { body: b"{}".to_vec(), status: 200 }, "2.0.0").unwrap().has_update);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_image_for_this_kind_of_mac_is_taken() {
        let pick = |names: &[&str]| {
            let assets: Vec<Value> = names.iter().map(|n| json!({ "name": n, "browser_download_url": format!("{BASE}/{n}") })).collect();
            pick_installer(&json!(assets)).map(|i| i.name)
        };
        let own = if cfg!(target_arch = "aarch64") { "App-arm64.dmg" } else { "App-x64.dmg" };
        assert_eq!(pick(&["App-x64.dmg", "Setup.exe", "App-arm64.dmg"]).as_deref(), Some(own));
        assert_eq!(pick(&["App-universal.dmg", "App-win.zip"]).as_deref(), Some("App-universal.dmg"));
        assert_eq!(pick(&["Setup.exe"]), None);
        assert_eq!(pick(&["App-arm64.dmg"]).is_some(), cfg!(target_arch = "aarch64"));
    }

    #[test]
    fn a_download_is_whole_and_checked_or_not_there() {
        let dir = TempDir::new();
        let installer = Installer { name: "../My Setup.exe".into(), url: format!("{BASE}/s.exe"), size: 0, hash: String::new() };
        let get = |body: Vec<u8>, seen: &mut Vec<u32>| download(&Fake { body, status: 200 }, &installer, &dir.0, &mut |pct| seen.push(pct));
        let mut good = vec![1u8; 2 * 1024 * 1024];
        good[..2].copy_from_slice(b"MZ");
        let end = good.len() - 512;
        good[end..end + 4].copy_from_slice(b"koly");
        let mut seen = vec![];
        assert_eq!(get(good.clone(), &mut seen).unwrap(), dir.0.join(".._My_Setup.exe"));
        assert_eq!(seen, [25, 50, 75, 99, 100]);
        std::fs::remove_file(dir.0.join(".._My_Setup.exe")).unwrap();
        // As GitHub tells it, or not at all
        let hash: String = Sha256::digest(&good).iter().map(|byte| format!("{byte:02x}")).collect();
        let size = good.len() as u64;
        for (size, hash, is_good) in [(size, hash.clone(), true), (size + 1, hash, false), (size, "0".repeat(64), false)] {
            let installer = Installer { size, hash, ..installer.clone() };
            let result = download(&Fake { body: good.clone(), status: 200 }, &installer, &dir.0, &mut |_| {});
            assert_eq!(result.is_ok(), is_good, "{installer:?}");
            assert_eq!(result.is_ok_and(|file| std::fs::remove_file(file).is_ok()), is_good);
        }
        for wrong in [vec![], b"MZ too small".to_vec(), vec![b'<'; 2 * 1024 * 1024]] {
            assert!(get(wrong, &mut vec![]).is_err());
            assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 0);
        }
    }
}

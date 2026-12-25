//! The folder with the user's files, and what to do when they cannot be read or written.

use crate::user_file::{read_user_file, write_user_file, Object};
use std::collections::{BTreeMap, HashSet};
use std::io::Write;
use std::path::PathBuf;

pub const SETTINGS: &str = "settings.json";
pub const TRACK_OFFSETS: &str = "track-offsets.json";
pub const PICKED_LYRICS: &str = "picked-lyrics.json";
const ERROR_LOG: &str = "app-error.log";
const MAX_LOG_BYTES: u64 = 1024 * 1024;

pub struct Storage {
    dir: PathBuf,
    /// What could not be written: tried again with the next change, or when the program closes.
    unsaved: BTreeMap<&'static str, Object>,
    /// Files that are there but could not be read: not to be replaced by the defaults.
    unreadable: HashSet<&'static str>,
    /// Files that were not there. When one is by the time of the first save, the folder was only away for a moment.
    missing: HashSet<&'static str>,
}

impl Storage {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir, unsaved: BTreeMap::new(), unreadable: HashSet::new(), missing: HashSet::new() }
    }

    /// Keeps nothing.
    #[cfg(test)]
    pub fn nowhere() -> Self {
        Self { dir: if cfg!(windows) { "nul/nowhere" } else { "/dev/null/nowhere" }.into(), unsaved: BTreeMap::new(), unreadable: HashSet::from([SETTINGS, TRACK_OFFSETS, PICKED_LYRICS]), missing: HashSet::new() }
    }

    pub fn dir(&self) -> &std::path::Path {
        &self.dir
    }

    pub fn log(&self, tag: &str, err: &dyn std::fmt::Display) {
        log_error(&self.dir, tag, err);
    }

    pub fn read(&mut self, name: &'static str) -> Option<Object> {
        if self.dir.join(name).exists() {
            self.missing.remove(name);
        } else {
            self.missing.insert(name);
        }
        match read_user_file(&self.dir.join(name), |err| self.log(name, err)) {
            Ok(object) => object,
            Err(err) => {
                self.log(name, &err);
                self.unreadable.insert(name);
                None
            }
        }
    }

    /// False when it is not on the disk now, though it may be tried again later.
    pub fn save(&mut self, name: &'static str, object: Object) -> bool {
        if self.missing.contains(name) && self.dir.join(name).exists() && self.missing.remove(name) {
            self.log(name, &"was not there at the start, so it is left as it is");
            self.unreadable.insert(name);
        }
        if self.unreadable.contains(name) {
            self.unsaved.remove(name);
            return false;
        }
        match write_user_file(&self.dir.join(name), &object) {
            Ok(()) => {
                self.missing.remove(name);
                self.unsaved.remove(name);
                true
            }
            Err(err) => {
                self.log(name, &err);
                self.unsaved.insert(name, object);
                false
            }
        }
    }

    pub fn save_what_is_left(&mut self) {
        for (name, object) in std::mem::take(&mut self.unsaved) {
            self.save(name, object);
        }
    }
}

/// One line in app-error.log. There is nobody to tell when that fails.
pub fn log_error(dir: &std::path::Path, tag: &str, err: &dyn std::fmt::Display) {
    let file = dir.join(ERROR_LOG);
    let is_full = std::fs::metadata(&file).is_ok_and(|m| m.len() > MAX_LOG_BYTES);
    let _ = std::fs::create_dir_all(dir);
    let opened = std::fs::OpenOptions::new().create(true).append(!is_full).write(true).truncate(is_full).open(file);
    if let Ok(mut out) = opened {
        let _ = writeln!(out, "[{}] {tag}: {err}", crate::util::iso_time(crate::util::clock_ms()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::user_file::tests::TempDir;
    use serde_json::json;

    fn size(n: i64) -> Object {
        json!({ "fontSize": n }).as_object().unwrap().clone()
    }

    #[cfg(windows)] // only there a file can be locked for others
    #[test]
    fn a_file_that_cannot_be_read_is_not_replaced() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = TempDir::new();
        let file = dir.0.join(SETTINGS);
        std::fs::write(&file, r#"{"fontSize":32}"#).unwrap();
        let locked = std::fs::OpenOptions::new().read(true).share_mode(0).open(&file).unwrap();
        let mut storage = Storage::new(dir.0.clone());
        assert_eq!(storage.read(SETTINGS), None);
        drop(locked);
        storage.save(SETTINGS, size(21));
        assert_eq!(Storage::new(dir.0.clone()).read(SETTINGS), Some(size(32)));
        assert!(std::fs::read_to_string(dir.0.join(ERROR_LOG)).unwrap().contains("settings.json: "));
    }

    #[test]
    fn a_folder_that_comes_back_later_keeps_what_is_in_it() {
        let dir = TempDir::new();
        let (away, back) = (dir.0.join("away"), dir.0.join("data"));
        Storage::new(away.clone()).save(SETTINGS, size(32));
        let mut storage = Storage::new(back.clone()); // on a drive that is not connected yet
        assert_eq!(storage.read(SETTINGS), None);
        std::fs::rename(&away, &back).unwrap();
        storage.save(SETTINGS, size(21));
        storage.save(SETTINGS, size(22));
        storage.save_what_is_left();
        assert_eq!(Storage::new(back.clone()).read(SETTINGS), Some(size(32)));
        assert!(std::fs::read_to_string(back.join(ERROR_LOG)).unwrap().contains("settings.json: "));

        // The first start ever
        let mut storage = Storage::new(dir.0.join("new"));
        assert_eq!(storage.read(SETTINGS), None);
        storage.save(SETTINGS, size(21));
        storage.save(SETTINGS, size(22));
        assert_eq!(storage.read(SETTINGS), Some(size(22)));
    }

    #[test]
    fn what_could_not_be_saved_is_saved_at_the_end() {
        let dir = TempDir::new();
        let blocked = dir.0.join("data");
        std::fs::write(&blocked, "a file where the folder should be").unwrap();
        let mut storage = Storage::new(blocked.clone());
        storage.save(SETTINGS, size(32));
        std::fs::remove_file(&blocked).unwrap();
        storage.save_what_is_left();
        assert_eq!(Storage::new(blocked).read(SETTINGS), Some(size(32)));
    }
}

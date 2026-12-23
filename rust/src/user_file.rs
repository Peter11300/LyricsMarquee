//! Settings and lyric timings: small JSON files that, unlike a cache, cannot be downloaded again. They are written next
//! to the old file and then swapped in, so there is a whole file at every moment, and kept twice.

use serde_json::{Map, Value};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub type Object = Map<String, Value>;

const LOCK_WAIT: Duration = Duration::from_millis(50);
const READ_TRIES: u32 = 10;
const REPLACE_TRIES: u32 = 3;

/// Held by a virus scanner or a backup program (access denied, sharing violation, lock violation).
#[cfg(windows)]
fn is_locked(err: &io::Error) -> bool {
    matches!(err.raw_os_error(), Some(5 | 32 | 33))
}
/// It is there, but not for us.
#[cfg(not(windows))]
fn is_locked(err: &io::Error) -> bool {
    matches!(err.kind(), io::ErrorKind::PermissionDenied | io::ErrorKind::ResourceBusy)
}

fn while_locked<T>(tries: u32, action: impl Fn() -> io::Result<T>) -> io::Result<T> {
    for _ in 1..tries {
        match action() {
            Err(err) if is_locked(&err) => std::thread::sleep(LOCK_WAIT),
            result => return result,
        }
    }
    action()
}

fn with_suffix(file: &Path, suffix: &str) -> PathBuf {
    let mut name = file.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

fn replace_file(file: &Path, text: &str) -> io::Result<()> {
    let fresh = with_suffix(file, ".tmp");
    let result = (|| {
        let mut out = fs::File::create(&fresh)?;
        out.write_all(text.as_bytes())?;
        out.sync_all()?; // on the disk before the old one goes, in case the power does
        drop(out);
        while_locked(REPLACE_TRIES, || fs::rename(&fresh, file))
    })();
    if result.is_err() {
        let _ = fs::remove_file(&fresh);
    }
    result
}

fn parse_file(file: &Path) -> io::Result<(Object, String)> {
    let text = while_locked(READ_TRIES, || fs::read_to_string(file))?;
    let object = serde_json::from_str(&text).map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    Ok((object, text))
}

/// `Ok(None)` when nothing usable was ever saved. An error means there is a file, but another program does not let us
/// read it: do not save over it. `on_error` is told about problems that lose nothing.
pub fn read_user_file(file: &Path, mut on_error: impl FnMut(&io::Error)) -> io::Result<Option<Object>> {
    let backup = with_suffix(file, ".bak");
    let problem = match parse_file(file) {
        Ok((object, text)) => {
            if !backup.exists() {
                if let Err(err) = replace_file(&backup, &text) {
                    on_error(&err); // the file itself is fine
                }
            }
            return Ok(Some(object));
        }
        Err(err) => err,
    };
    match parse_file(&backup) {
        Ok((object, _)) => {
            on_error(&problem);
            Ok(Some(object))
        }
        Err(_) if is_locked(&problem) => Err(problem),
        Err(_) => {
            if problem.kind() != io::ErrorKind::NotFound {
                on_error(&problem);
            }
            Ok(None)
        }
    }
}

/// After an error, what was saved before is still there.
pub fn write_user_file(file: &Path, object: &Object) -> io::Result<()> {
    let text = serde_json::to_string_pretty(object)?;
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir)?;
    }
    match replace_file(&with_suffix(file, ".bak"), &text) {
        Err(err) if !is_locked(&err) => return Err(err),
        _ => {} // locked: an older backup is still a whole one
    }
    match replace_file(file, &text) {
        // Open in a program that allows writing but not replacing; the backup is whole
        Err(err) if is_locked(&err) => fs::write(file, text),
        result => result,
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::json;

    /// A folder of its own for one test, removed afterwards.
    pub struct TempDir(pub PathBuf);
    impl TempDir {
        pub fn new() -> Self {
            use std::sync::atomic::{AtomicU32, Ordering};
            static COUNT: AtomicU32 = AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!("lm-test-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::SeqCst)));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        #[cfg(windows)]
        fn names(&self) -> Vec<String> {
            let mut names: Vec<_> = fs::read_dir(&self.0).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
            names.sort();
            names
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn setup() -> (TempDir, PathBuf) {
        let dir = TempDir::new();
        let file = dir.0.join("settings.json");
        (dir, file)
    }
    fn object(value: Value) -> Object {
        value.as_object().unwrap().clone()
    }
    fn size(n: i64) -> Object {
        object(json!({ "fontSize": n }))
    }
    fn read(file: &Path) -> Option<Object> {
        read_user_file(file, |_| {}).unwrap()
    }
    #[cfg(windows)]
    /// Holds the file open; `share` is what others may still do (1 read, 2 write, 4 delete or rename).
    fn hold(file: &Path, share: u32) -> fs::File {
        use std::os::windows::fs::OpenOptionsExt;
        fs::OpenOptions::new().read(true).share_mode(share).open(file).unwrap()
    }

    #[test]
    fn what_was_saved_is_read_back() {
        let (_dir, file) = setup();
        assert_eq!(read(&file), None);
        write_user_file(&file, &size(32)).unwrap();
        assert_eq!(read(&file), Some(size(32)));
    }

    #[test]
    fn a_file_cut_off_at_any_place_is_replaced_by_its_backup() {
        let (_dir, file) = setup();
        let saved = object(json!({ "fontSize": 32, "ignoredSources": ["VLC"], "name": "設定" }));
        write_user_file(&file, &saved).unwrap();
        let whole = fs::read(&file).unwrap();
        for length in 0..whole.len() {
            fs::write(&file, &whole[..length]).unwrap();
            assert_eq!(read(&file).as_ref(), Some(&saved), "cut off after {length} bytes");
        }
        fs::remove_file(&file).unwrap(); // quarantined, or deleted by mistake
        assert_eq!(read(&file), Some(saved));
    }

    #[test]
    fn an_old_file_gets_a_backup_when_it_is_read() {
        let (_dir, file) = setup();
        fs::write(&file, r#"{"fontSize":32}"#).unwrap();
        read(&file);
        for broken in ["", "[]", "null", "\"x\""] {
            fs::write(&file, broken).unwrap();
            assert_eq!(read(&file), Some(size(32)), "{broken}");
        }
    }

    #[test]
    fn a_failure_while_writing_leaves_the_file_as_it_was() {
        let (dir, file) = setup();
        write_user_file(&file, &size(32)).unwrap();
        fs::create_dir(dir.0.join("settings.json.tmp")).unwrap(); // stands for a full disk: nothing can be written
        assert!(replace_file(&file, "{}").is_err());
        assert_eq!(parse_file(&file).unwrap().0, size(32));
    }

    #[test]
    fn no_room_for_the_backup_does_not_make_a_good_file_unreadable() {
        let (dir, file) = setup();
        fs::write(&file, r#"{"fontSize":32}"#).unwrap();
        fs::create_dir(dir.0.join("settings.json.bak.tmp")).unwrap();
        let mut told = 0;
        assert_eq!(read_user_file(&file, |_| told += 1).unwrap(), Some(size(32)));
        assert_eq!(told, 1);
        assert!(!with_suffix(&file, ".bak").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_file_that_may_not_be_read_is_an_error_not_nothing_saved() {
        use std::os::unix::fs::PermissionsExt;
        let (_dir, file) = setup();
        fs::write(&file, r#"{"fontSize":32}"#).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();
        assert!(read_user_file(&file, |_| {}).is_err());
    }

    #[cfg(windows)] // only there a file can be locked for others
    #[test]
    fn a_locked_file_is_waited_for_then_read_from_the_backup() {
        let (_dir, file) = setup();
        write_user_file(&file, &size(32)).unwrap();
        fs::write(&file, r#"{"fontSize":26}"#).unwrap();
        let held = hold(&file, 0);
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(120));
            drop(held);
        });
        assert_eq!(read(&file), Some(size(26)), "the file itself was read in the end");
        release.join().unwrap();

        let _held = hold(&file, 0);
        let mut errors = 0;
        assert_eq!(read_user_file(&file, |_| errors += 1).unwrap(), Some(size(32)));
        assert_eq!(errors, 1);
    }

    #[cfg(windows)] // only there a file can be locked for others
    #[test]
    fn locked_without_a_backup_is_an_error_not_nothing_saved() {
        let (_dir, file) = setup();
        fs::write(&file, r#"{"fontSize":32}"#).unwrap();
        let _held = hold(&file, 0);
        assert!(read_user_file(&file, |_| {}).is_err());
    }

    #[cfg(windows)] // only there a file can be locked for others
    #[test]
    fn a_file_that_cannot_be_replaced_is_written_in_place() {
        let (dir, file) = setup();
        write_user_file(&file, &size(32)).unwrap();
        let held = hold(&file, 1 | 2);
        write_user_file(&file, &size(26)).unwrap();
        drop(held);
        assert_eq!(parse_file(&file).unwrap().0, size(26));
        assert_eq!(dir.names(), ["settings.json", "settings.json.bak"]);
    }

    #[cfg(windows)] // only there a file can be locked for others
    #[test]
    fn a_locked_backup_does_not_stop_saving() {
        let (_dir, file) = setup();
        write_user_file(&file, &size(32)).unwrap();
        let _held = hold(&with_suffix(&file, ".bak"), 0);
        write_user_file(&file, &size(21)).unwrap();
        assert_eq!(parse_file(&file).unwrap().0, size(21));
    }
}

//! The Electron version (up to 2.0.0), which may still be open. It knows nothing of our lock: there would be two bars, and
//! both would write the settings.
//!
//! Often it cannot end by itself: as soon as there is a newer version it says so in a window, and while that is open it
//! hears nothing, neither from macOS nor directly.

use crate::storage::log_error;
use objc2_app_kit::NSRunningApplication;
use objc2_foundation::{ns_string, NSDate, NSRunLoop};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// How long it gets after macOS was asked to end it, after it was asked itself, and after it was stopped.
const PATIENCE: [Duration; 3] = [Duration::from_secs(4), Duration::from_secs(3), Duration::from_secs(5)];

#[derive(Debug, PartialEq, Eq)]
enum End {
    /// By itself, with everything saved.
    Asked,
    Stopped,
    Failed,
}

/// Straight to one process. False when there is none.
fn signal(process: i32, what: &str) -> bool {
    // Everything below 2 means many processes at once, or the first one of the computer
    process > 1 && Command::new("/bin/kill").args([what, &process.to_string()]).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

/// They were asked to end already, through macOS. It is not asked to stop them: that did nothing to one with an open
/// question.
fn wait_for_end(processes: &[i32], patience: [Duration; 3], wait: impl Fn()) -> End {
    let tell = |what: &str| processes.iter().filter(|p| signal(**p, what)).count();
    let have_ended = |within: Duration| {
        let start = Instant::now();
        while tell("-0") > 0 {
            if start.elapsed() > within {
                return false;
            }
            wait();
        }
        true
    };
    if have_ended(patience[0]) {
        return End::Asked;
    }
    tell("-TERM");
    if have_ended(patience[1]) {
        return End::Asked;
    }
    // It waits for an answer, hangs or is very busy. Its settings are safe: it swaps whole files in
    tell("-KILL");
    if have_ended(patience[2]) { End::Stopped } else { End::Failed }
}

/// Ends it, wherever it was opened from.
pub fn end(dir: &Path) {
    let myself = NSRunningApplication::currentApplication();
    let others: Vec<_> = NSRunningApplication::runningApplicationsWithBundleIdentifier(ns_string!("com.lyricsmarquee.app")).iter().filter(|app| *app != myself).collect();
    others.iter().for_each(|app| {
        app.terminate();
    });
    let processes: Vec<i32> = others.iter().map(|app| app.processIdentifier()).collect();
    let end = wait_for_end(&processes, PATIENCE, || {
        // It returns at once when there is nothing to wait for
        NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.05));
        std::thread::sleep(Duration::from_millis(50));
    });
    match end {
        End::Asked => {}
        End::Stopped => log_error(dir, "start", &"another version had to be stopped"),
        End::Failed => log_error(dir, "start", &"another version did not end"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Its number. It is no child of ours, or it would stay in the list of processes after its end.
    fn start(command: &str) -> i32 {
        let out = Command::new("/bin/sh").args(["-c", &format!("{command} >/dev/null 2>&1 & echo $!")]).output().unwrap();
        String::from_utf8(out.stdout).unwrap().trim().parse().unwrap()
    }

    fn end_of(processes: &[i32]) -> End {
        wait_for_end(processes, [Duration::from_millis(200), Duration::from_secs(2), Duration::from_secs(5)], || std::thread::sleep(Duration::from_millis(20)))
    }

    #[test]
    fn what_does_not_end_when_it_is_asked_is_stopped() {
        let polite = start("exec sleep 60");
        assert!(signal(polite, "-0"));
        assert_eq!(end_of(&[polite]), End::Asked);
        assert!(!signal(polite, "-0"));

        let stubborn = start("(trap '' TERM; exec sleep 60)");
        std::thread::sleep(Duration::from_millis(300)); // until it does not listen any more
        assert_eq!(end_of(&[start("exec sleep 60"), stubborn]), End::Stopped);
        assert!(!signal(stubborn, "-0"));

        assert_eq!(end_of(&[start("exec sleep 0.1")]), End::Asked, "it needed nothing");
        assert_eq!(end_of(&[]), End::Asked);
    }

    /// macOS says -1 for a program without a process. For `kill` that is every process of the user.
    #[test]
    fn a_number_that_is_not_one_process_is_never_told_anything() {
        for not_one in [-1, 0, 1, i32::MIN] {
            assert!(!signal(not_one, "-0"), "{not_one}");
        }
        assert_eq!(end_of(&[-1, 0, 1]), End::Asked);
    }
}

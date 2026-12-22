//! Running helper programs for real, with programs that come with macOS. See mv_sync_engine.rs for Windows.
#![cfg(target_os = "macos")]

mod mv_sync_support;

use lyrics_marquee::mv_sync::*;
use mv_sync_support::{FakeHttp, FakePrograms, TempDir};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn sh(script: &str, timeout_ms: u64) -> Run {
    Run::new("/bin/sh", ["-c", script], Duration::from_millis(timeout_ms))
}

const NEVER: fn() -> bool = || false;

#[test]
fn output_and_failures_are_told_apart() {
    assert_eq!(SystemPrograms.run(&sh("echo hello", 5000), &NEVER).unwrap(), b"hello\n");
    for failing in [sh("exit 3", 5000), Run::new("lyricsmarquee-no-such-program", ["x"], Duration::from_secs(5))] {
        assert!(matches!(SystemPrograms.run(&failing, &NEVER), Err(RunError::Failed(_))), "{failing:?}");
    }
}

#[test]
fn a_program_that_takes_too_long_or_is_not_wanted_any_more_is_ended() {
    let started = Instant::now();
    assert_eq!(SystemPrograms.run(&sh("exec sleep 30", 300), &NEVER), Err(RunError::TimedOut));
    let stop = || started.elapsed() >= Duration::from_millis(600);
    assert_eq!(SystemPrograms.run(&sh("exec sleep 30", 60_000), &stop), Err(RunError::Cancelled));
    assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
}

#[test]
fn much_output_does_not_block_and_is_limited() {
    let megabytes = |n: u32, to: &str| sh(&format!("head -c {} /dev/zero {to}", n * 1024 * 1024), 20_000);
    assert_eq!(SystemPrograms.run(&megabytes(4, ""), &NEVER).unwrap().len(), 4 * 1024 * 1024);
    assert_eq!(SystemPrograms.run(&megabytes(4, "1>&2"), &NEVER).unwrap().len(), 0);
    assert_eq!(SystemPrograms.run(&megabytes(31, ""), &NEVER), Err(RunError::TooMuchOutput));
}

#[test]
fn without_the_programs_every_way_is_tried_and_nothing_is_installed() {
    let programs = Arc::new(FakePrograms::none());
    let bin = TempDir::new();
    let service = MvSync::with_programs(Arc::new(FakeHttp::new(|_| panic!("offline"))), None, Some(bin.0.clone()), programs.clone());
    assert!(!service.engine_status().ready());
    let tried: Vec<String> = programs.runs.lock().unwrap().iter().map(|r| format!("{} {}", r.program.display(), r.args.join(" "))).collect();
    assert_eq!(tried, ["ffmpeg -version", "yt-dlp --version"]);
    assert!(service.install_engine(&mut |_| {}).is_err());
    std::fs::write(bin.0.join("ffmpeg"), "").unwrap();
    std::fs::write(bin.0.join("yt-dlp"), "").unwrap();
    assert!(service.engine_status().ready(), "in the folder of the program, without .exe");
}

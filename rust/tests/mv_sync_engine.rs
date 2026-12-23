//! Running helper programs for real (only programs that come with Windows) and installing with fake downloads.
#![cfg(windows)]

mod mv_sync_support;

use lyrics_marquee::mv_sync::*;
use lyrics_marquee::types::Error;
use mv_sync_support::{FakeHttp, FakePrograms, TempDir};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn run(program: &str, args: &[&str], timeout_ms: u64) -> Run {
    Run::new(program, args.iter().copied(), Duration::from_millis(timeout_ms))
}

const NEVER: fn() -> bool = || false;

#[test]
fn output_and_failures_are_told_apart() {
    let out = SystemPrograms.run(&run("cmd", &["/c", "echo", "hello"], 5000), &NEVER).unwrap();
    assert_eq!(String::from_utf8_lossy(&out).trim(), "hello");
    for failing in [run("cmd", &["/c", "exit", "3"], 5000), run("lyricsmarquee-no-such-program", &[], 5000)] {
        assert!(matches!(SystemPrograms.run(&failing, &NEVER), Err(RunError::Failed(_))), "{failing:?}");
    }
}

#[test]
fn a_program_that_takes_too_long_or_is_not_wanted_any_more_is_ended() {
    let dir = TempDir::new();
    let file = dir.0.join("alive.txt");
    std::fs::write(&file, "").unwrap();
    // Writes a line every second for as long as it lives
    let script = format!("for /l %i in (1,1,30) do @(echo %i>>{} & ping -n 2 127.0.0.1 >nul)", file.display());
    let mut endless = run("cmd", &["/c", &script], 300);
    let started = Instant::now();
    assert_eq!(SystemPrograms.run(&endless, &NEVER), Err(RunError::TimedOut));
    assert!(started.elapsed() < Duration::from_secs(3));

    endless.timeout = Duration::from_secs(60);
    let started = Instant::now();
    let stop = || started.elapsed() >= Duration::from_millis(300);
    assert_eq!(SystemPrograms.run(&endless, &stop), Err(RunError::Cancelled));
    assert!(started.elapsed() < Duration::from_millis(900), "{:?}", started.elapsed());
    let size = std::fs::metadata(&file).unwrap().len();
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(std::fs::metadata(&file).unwrap().len(), size, "still running");
}

/// yt-dlp.exe is one that starts another, and only the first is ended.
#[test]
fn what_an_ended_program_has_started_cannot_go_on_sending() {
    let dir = TempDir::new();
    let (file, some) = (dir.0.join("pipe.txt"), dir.0.join("some.txt"));
    std::fs::write(&some, "x").unwrap();
    // "type" notices that nobody listens, "echo" does not
    let script = format!("for /l %i in (1,1,6) do @((type {1}&&echo open>>{0}||echo closed>>{0}) & ping -n 2 127.0.0.1 >nul)", file.display(), some.display());
    let said = || std::fs::read_to_string(&file).unwrap_or_default();
    let started = Instant::now();
    let stop = || said().contains("open") || started.elapsed() > Duration::from_secs(20);
    assert_eq!(SystemPrograms.run(&run("cmd", &["/c", "cmd", "/c", &script], 60_000), &stop), Err(RunError::Cancelled));
    while !said().contains("closed") {
        assert!(started.elapsed() < Duration::from_secs(20), "the pipe is still open: {}", said());
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn much_output_does_not_block_and_is_limited() {
    let dir = TempDir::new();
    let file = dir.0.join("big.txt");
    let path = file.to_str().unwrap().to_string();
    let type_it = |to_errors: bool| {
        let mut args = vec!["/c", "type", &path];
        if to_errors {
            args.push("1>&2");
        }
        run("cmd", &args, 120000)
    };
    std::fs::write(&file, vec![b'x'; 4 * 1024 * 1024]).unwrap();
    assert_eq!(SystemPrograms.run(&type_it(false), &NEVER).unwrap().len(), 4 * 1024 * 1024);
    assert_eq!(SystemPrograms.run(&type_it(true), &NEVER).unwrap().len(), 0);
    std::fs::write(&file, vec![b'x'; 31 * 1024 * 1024]).unwrap();
    assert!(matches!(SystemPrograms.run(&type_it(false), &NEVER), Err(RunError::TooMuchOutput(_))));
    let small = Run { limit: 1_000_000, ..type_it(false) };
    let Err(RunError::TooMuchOutput(part)) = SystemPrograms.run(&small, &NEVER) else { panic!("no limit") };
    assert!((1_000_001..1_100_000).contains(&part.len()), "{}", part.len());
}

#[test]
fn without_the_program_every_way_is_tried_and_the_engine_is_not_ready() {
    let programs = Arc::new(FakePrograms::none());
    let service = MvSync::with_programs(Arc::new(FakeHttp::new(|_| panic!("offline"))), None, None, programs.clone());
    assert!(!service.engine_ready());
    let tried: Vec<String> = programs.runs.lock().unwrap().iter().map(|r| format!("{} {}", r.program.display(), r.args.join(" "))).collect();
    assert_eq!(tried, ["yt-dlp --version", "python -m yt_dlp --version"]);
    assert_eq!(service.install_engine(&mut |_| {}), Err("目前僅支援 Windows 自動安裝".to_string()));
}

fn service_in(bin: &TempDir, http: FakeHttp) -> MvSync {
    MvSync::with_programs(Arc::new(http), None, Some(bin.0.clone()), Arc::new(FakePrograms::none()))
}

#[test]
fn installing_downloads_what_is_missing_and_only_that() {
    let bin = TempDir::new();
    let service = service_in(&bin, FakeHttp::new(|_| panic!("only downloads")).downloads(|url, file| {
        assert!(url.ends_with("/yt-dlp.exe") && file.ends_with("yt-dlp.exe.tmp"), "{url} {file:?}");
        Ok(std::fs::write(file, b"yt-dlp")?)
    }));
    let mut steps = Vec::new();
    assert_eq!(service.install_engine(&mut |percent| steps.push(percent)), Ok(()));
    assert_eq!((steps.as_slice(), bin.files().as_slice()), (&[0, 33, 99][..], &["yt-dlp.exe".to_string()][..]));
    assert!(service.engine_ready());

    let there = service_in(&bin, FakeHttp::new(|_| panic!("nothing to ask")).downloads(|_, _| panic!("it is there")));
    assert_eq!(there.install_engine(&mut |_| panic!("no progress to tell")), Ok(()));
}

#[test]
fn a_broken_download_leaves_nothing_behind() {
    let bin = TempDir::new();
    let service = service_in(&bin, FakeHttp::new(|_| panic!("only downloads")).downloads(|_, file| {
        std::fs::write(file, b"half")?;
        Err(Error::Failed("HTTP 404".into()))
    }));
    assert_eq!(service.install_engine(&mut |_| {}), Err("Download failed (HTTP 404)".to_string()));
    assert_eq!(bin.files(), Vec::<String>::new());
}

#[test]
fn the_ffmpeg_of_older_versions_is_removed_and_nothing_else() {
    let bin = TempDir::new();
    for name in ["ffmpeg.exe", "ffmpeg-tmp.zip", "ffmpeg.txt", "yt-dlp.exe"] {
        std::fs::write(bin.0.join(name), b"x").unwrap();
    }
    service_in(&bin, FakeHttp::new(|_| panic!("offline")));
    assert_eq!(bin.files(), ["ffmpeg.txt", "yt-dlp.exe"]);
}

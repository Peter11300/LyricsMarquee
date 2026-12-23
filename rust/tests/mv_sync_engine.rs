//! Running helper programs for real (only programs that come with Windows) and installing with fake downloads.
#![cfg(windows)]

mod mv_sync_support;

use lyrics_marquee::mv_sync::*;
use lyrics_marquee::types::Error;
use mv_sync_support::{FakeHttp, FakePrograms, TempDir};
use std::path::Path;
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
    let file = dir.0.join("ping.txt");
    let mut ping = run("ping", &["-n", "30", "127.0.0.1"], 300);
    let started = Instant::now();
    assert_eq!(SystemPrograms.run(&ping, &NEVER), Err(RunError::TimedOut));
    assert!(started.elapsed() < Duration::from_secs(3));

    ping.timeout = Duration::from_secs(60);
    ping.into = Some(file.clone());
    let started = Instant::now();
    let stop = || started.elapsed() >= Duration::from_millis(300);
    assert_eq!(SystemPrograms.run(&ping, &stop), Err(RunError::Cancelled));
    assert!(started.elapsed() < Duration::from_millis(900), "{:?}", started.elapsed());
    // ping writes a line every second for as long as it lives
    let size = std::fs::metadata(&file).unwrap().len();
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(std::fs::metadata(&file).unwrap().len(), size, "still running");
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
    assert_eq!(SystemPrograms.run(&type_it(false), &NEVER), Err(RunError::TooMuchOutput));
}

#[test]
fn without_the_programs_every_way_is_tried_and_the_engine_is_not_ready() {
    let programs = Arc::new(FakePrograms::none());
    let service = MvSync::with_programs(Arc::new(FakeHttp::new(|_| panic!("offline"))), None, None, programs.clone());
    let status = service.engine_status();
    assert_eq!((status.has_ffmpeg, status.has_yt_dlp, status.ready()), (false, false, false));
    let tried: Vec<String> = programs.runs.lock().unwrap().iter().map(|r| format!("{} {}", r.program.display(), r.args.join(" "))).collect();
    assert_eq!(tried, ["ffmpeg -version", "yt-dlp --version", "python -m yt_dlp --version"]);
    assert_eq!(service.install_engine(&mut |_| {}), Err("目前僅支援 Windows 自動安裝".to_string()));
}

/// Nothing is installed; only the archive tool works.
fn only_tar() -> Arc<FakePrograms> {
    Arc::new(FakePrograms::new(|run, stop| {
        if run.program.ends_with("tar.exe") {
            assert!(run.program.is_absolute());
            SystemPrograms.run(run, stop)
        } else {
            Err(RunError::Failed("not found".into()))
        }
    }))
}

/// A zip holding `<folder>/bin/<name>`, as the ffmpeg builds do.
fn zip_with(dir: &Path, name: &str) -> Vec<u8> {
    let bin = dir.join("ffmpeg-7.1-essentials_build").join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join(name), b"the real ffmpeg").unwrap();
    let zip = dir.join("made.zip");
    let tar = std::env::var("SystemRoot").unwrap() + "\\System32\\tar.exe";
    let args = ["-a", "-cf", zip.to_str().unwrap(), "-C", dir.to_str().unwrap(), "ffmpeg-7.1-essentials_build"];
    SystemPrograms.run(&run(&tar, &args, 20000), &NEVER).unwrap();
    std::fs::read(zip).unwrap()
}

fn install(bin: &TempDir, zip: Vec<u8>) -> (Result<(), String>, Vec<InstallStep>) {
    let http = FakeHttp::new(|_| panic!("only downloads")).downloads(move |url, file| {
        assert!(file.to_string_lossy().ends_with(if url.ends_with(".exe") { "yt-dlp.exe.tmp" } else { "ffmpeg-tmp.zip.tmp" }), "{file:?}");
        std::fs::write(file, if url.ends_with(".exe") { b"yt-dlp".to_vec() } else { zip.clone() })?;
        Ok(())
    });
    let service = MvSync::with_programs(Arc::new(http), None, Some(bin.0.clone()), only_tar());
    let mut steps = Vec::new();
    let result = service.install_engine(&mut |step| steps.push(step));
    (result, steps)
}

#[test]
fn installing_downloads_what_is_missing_and_takes_ffmpeg_out_of_the_archive() {
    use InstallStep::*;
    let (bin, work) = (TempDir::new(), TempDir::new());
    let (result, steps) = install(&bin, zip_with(&work.0, "ffmpeg.exe"));
    assert_eq!(result, Ok(()));
    assert_eq!(steps, [YtDlp(0), YtDlp(33), YtDlp(99), Ffmpeg(0), Ffmpeg(33), Ffmpeg(99), Finishing]);
    assert_eq!(bin.files(), ["ffmpeg.exe", "yt-dlp.exe"]);
    assert_eq!(std::fs::read(bin.0.join("ffmpeg.exe")).unwrap(), b"the real ffmpeg");
}

#[test]
fn a_useless_archive_leaves_no_half_program_behind() {
    let (bin, work) = (TempDir::new(), TempDir::new());
    let (result, _) = install(&bin, zip_with(&work.0, "readme.txt"));
    assert_eq!(result, Err("ffmpeg.exe not found in archive".to_string()));
    assert_eq!(bin.files(), ["yt-dlp.exe"]);
    let (result, _) = install(&bin, b"not a zip at all".to_vec());
    assert!(result.is_err());
    assert_eq!(bin.files(), ["yt-dlp.exe"]);
}

#[test]
fn a_broken_download_leaves_nothing_behind() {
    let bin = TempDir::new();
    let http = FakeHttp::new(|_| panic!("only downloads")).downloads(|_, file| {
        std::fs::write(file, b"half")?;
        Err(Error::Failed("HTTP 404".into()))
    });
    let service = MvSync::with_programs(Arc::new(http), None, Some(bin.0.clone()), only_tar());
    assert_eq!(service.install_engine(&mut |_| {}), Err("Download failed (HTTP 404)".to_string()));
    assert_eq!(bin.files(), Vec::<String>::new());
}

//! Running helper programs for real (only programs that come with Windows) and installing with fake downloads.
#![cfg(windows)]

mod mv_sync_support;

use lyrics_marquee::mv_sync::*;
use lyrics_marquee::types::{Cancel, Error, Track};
use mv_sync_support::{FakeHttp, FakePrograms, TempDir};
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};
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
    let Err(RunError::Failed(why)) = SystemPrograms.run(&run("cmd", &["/c", "echo about the error 1>&2 & exit 3"], 5000), &NEVER) else { panic!("no error") };
    assert_eq!(why, "exit code: 3: about the error");
    let Err(RunError::Failed(why)) = SystemPrograms.run(&run("cmd", &["/c", "(for /l %i in (1,1,300) do @echo line %i) 1>&2 & exit 3"], 20_000), &NEVER) else { panic!("no error") };
    assert!(why.len() < 450 && why.ends_with("line 300"), "{why}");
    assert_eq!(SystemPrograms.run(&run("lyricsmarquee-no-such-program", &[], 5000), &NEVER), Err(RunError::Missing));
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
    assert!(service.install_engine(false, &mut |_| {}).is_err_and(|err| err.is_unusable));
}

/// What GitHub has: the program, and the checksums of the release, which are those of `listed`.
struct Release {
    program: &'static [u8],
    listed: &'static [u8],
}

impl Release {
    fn http(self) -> FakeHttp {
        let sums = format!("{}  yt-dlp\n{} *yt-dlp.exe\n{0}  yt-dlp_macos\n", "0".repeat(64), sha256(self.listed));
        FakeHttp::new(move |request| {
            assert!(request.url.ends_with("/SHA2-256SUMS"), "{}", request.url);
            Ok((200, sums.clone().into_bytes()))
        }).downloads(move |url, file| {
            assert!(url.ends_with("/yt-dlp.exe") && file.ends_with("yt-dlp-new.exe"), "{url} {file:?}");
            Ok(std::fs::write(file, self.program)?)
        })
    }
}

fn release(program: &'static [u8]) -> FakeHttp {
    Release { program, listed: program }.http()
}

fn sha256(bytes: &[u8]) -> String {
    let dir = TempDir::new();
    std::fs::write(dir.0.join("f"), bytes).unwrap();
    lyrics_marquee::util::sha256_of(&dir.0.join("f")).unwrap()
}

/// Every file runs whose text does not say otherwise, and nothing is installed elsewhere.
fn programs() -> FakePrograms {
    FakePrograms::new(|run, _| match std::fs::read(&run.program) {
        Ok(file) if file.starts_with(b"broken") => Err(RunError::Failed("not for this computer".into())),
        Ok(_) => Ok(b"2026.12.12".to_vec()),
        Err(_) => Err(RunError::Missing),
    })
}

fn service_in(bin: &TempDir, http: FakeHttp) -> MvSync {
    MvSync::with_programs(Arc::new(http), None, Some(bin.0.clone()), Arc::new(programs()))
}

fn install(bin: &TempDir, http: FakeHttp) -> Result<bool, EngineError> {
    service_in(bin, http).install_engine(false, &mut |_| {})
}

fn installed(bin: &TempDir) -> Vec<u8> {
    assert_eq!(bin.files(), ["yt-dlp.exe"], "nothing else is left behind");
    std::fs::read(bin.0.join("yt-dlp.exe")).unwrap()
}

#[test]
fn a_checksum_is_the_one_everybody_else_gets() {
    assert_eq!(sha256(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
}

#[test]
fn installing_downloads_what_is_missing_and_only_that() {
    let bin = TempDir::new();
    let service = service_in(&bin, release(b"first"));
    let mut steps = Vec::new();
    assert_eq!(service.install_engine(false, &mut |percent| steps.push(percent)), Ok(true));
    assert_eq!((steps.as_slice(), installed(&bin).as_slice()), (&[0, 33, 99][..], &b"first"[..]));
    assert!(service.engine_ready());

    let is_newest = release(b"first").downloads(|_, _| panic!("it is there"));
    assert_eq!(service_in(&bin, is_newest).install_engine(false, &mut |_| panic!("no progress to tell")), Ok(false));
}

#[test]
fn an_old_or_broken_one_is_replaced_by_the_newest() {
    for old in [&b"2025"[..], b"broken by something", b""] {
        let bin = TempDir::new();
        std::fs::write(bin.0.join("yt-dlp.exe"), old).unwrap();
        assert_eq!(install(&bin, release(b"2026")), Ok(true));
        assert_eq!(installed(&bin), b"2026");
    }
}

#[test]
fn one_that_is_running_is_replaced_as_well() {
    let bin = TempDir::new();
    let own = bin.0.join("yt-dlp.exe");
    std::fs::copy(r"C:\Windows\System32\cmd.exe", &own).unwrap();
    let mut running = std::process::Command::new(&own).args(["/c", "ping -n 30 127.0.0.1 >nul"]).spawn().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let result = install(&bin, release(b"2026"));
    let was_running = running.try_wait().unwrap().is_none();
    let _ = running.kill();
    let _ = running.wait();
    assert!(was_running);
    assert_eq!((result, std::fs::read(&own).unwrap().as_slice()), (Ok(true), &b"2026"[..]));
    service_in(&bin, release(b"2026"));
    assert_eq!(installed(&bin), b"2026", "the old one goes at the next start");
}

/// yt-dlp ends with an error as soon as its own file has moved.
#[test]
fn a_video_that_is_asked_about_right_now_gets_its_answer_first() {
    let bin = TempDir::new();
    let own = bin.0.join("yt-dlp.exe");
    std::fs::write(&own, b"2025").unwrap();
    let (is_asking, is_replaced_too_early) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let (asking, too_early, file) = (is_asking.clone(), is_replaced_too_early.clone(), own.clone());
    let programs = FakePrograms::new(move |run, _| {
        if run.args.iter().any(|a| a == "--dump-single-json") {
            asking.store(true, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(700));
            too_early.store(std::fs::read(&file).unwrap() != b"2025", Ordering::SeqCst);
        }
        Ok(b"{}".to_vec())
    });
    let sums = format!("{}  yt-dlp.exe", sha256(b"2026"));
    let page = page_with("v");
    let http = FakeHttp::new(move |request| Ok((200, if request.url.contains("SHA2") { sums.clone().into_bytes() } else { page.clone() }))).downloads(|_, file| Ok(std::fs::write(file, b"2026")?));
    let service = MvSync::with_programs(Arc::new(http), None, Some(bin.0.clone()), Arc::new(programs));
    let track = Track { title: "A song".into(), duration: Some(260.0), source: "Chrome".into(), ..Track::default() };
    std::thread::scope(|scope| {
        let looking = scope.spawn(|| service.captions_fallback(&track, &Cancel::new(), &|t| t.into()));
        while !is_asking.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(service.install_engine(false, &mut |_| {}), Ok(true));
        assert_eq!(looking.join().unwrap(), Ok(None));
    });
    assert!(!is_replaced_too_early.load(Ordering::SeqCst));
    assert_eq!(installed(&bin), b"2026");
}

#[test]
fn what_cannot_be_trusted_or_does_not_run_never_replaces_one_that_works() {
    let offline = || FakeHttp::new(|_| Err(Error::Failed("offline".into())));
    let status = |status: u16| FakeHttp::new(move |_| Ok((status, b"not found".to_vec())));
    let half = || release(b"2026").downloads(|_, file| {
        std::fs::write(file, b"20")?;
        Err(Error::Failed("HTTP 404".into()))
    });
    let bad: [(&str, Box<dyn Fn() -> FakeHttp>); 6] = [
        ("offline", Box::new(offline)),
        ("Download failed (HTTP 503)", Box::new(move || status(503))),
        ("No checksum for yt-dlp.exe", Box::new(move || status(200))),
        ("Download failed (HTTP 404)", Box::new(half)),
        ("下載檔案與發佈的檔案不同", Box::new(|| Release { program: b"something else", listed: b"2026" }.http())),
        ("安裝完成但無法執行，請確認防毒軟體未攔截", Box::new(|| release(b"broken 2026"))),
    ];
    for (message, http) in bad {
        let bin = TempDir::new();
        assert_eq!(install(&bin, http()), Err(EngineError { message: message.into(), is_unusable: true }), "there was none before");
        assert_eq!(bin.files(), [""; 0]);
        std::fs::write(bin.0.join("yt-dlp.exe"), b"2025").unwrap();
        assert_eq!(install(&bin, http()), Err(EngineError { message: message.into(), is_unusable: false }));
        assert_eq!(installed(&bin), b"2025", "{message}");
    }
}

#[test]
fn the_newest_one_is_no_help_when_it_is_blocked() {
    let bin = TempDir::new();
    std::fs::write(bin.0.join("yt-dlp.exe"), b"broken 2026").unwrap();
    let http = release(b"broken 2026").downloads(|_, _| panic!("the same again"));
    assert!(install(&bin, http).is_err_and(|err| err.is_unusable));
}

#[test]
fn one_that_the_user_has_installed_is_enough_until_it_gets_nothing() {
    let elsewhere = || Arc::new(FakePrograms::new(|run, _| if run.program.is_absolute() || run.program.to_str() == Some("yt-dlp") { Ok(vec![]) } else { Err(RunError::Missing) }));
    let bin = TempDir::new();
    let service = |http: FakeHttp| MvSync::with_programs(Arc::new(http), None, Some(bin.0.clone()), elsewhere());
    assert_eq!(service(FakeHttp::new(|_| panic!("nothing to ask"))).install_engine(false, &mut |_| {}), Ok(false));
    assert_eq!(service(release(b"2026")).install_engine(true, &mut |_| {}), Ok(true));
    assert_eq!(installed(&bin), b"2026");
}

#[test]
fn a_new_one_that_starts_slowly_is_good_and_one_that_is_held_leaves_the_old_one() {
    let bin = TempDir::new();
    let own = bin.0.join("yt-dlp.exe");
    let service = |http: FakeHttp| {
        let slow = FakePrograms::new(|run, _| if run.program.ends_with("yt-dlp-new.exe") { Err(RunError::TimedOut) } else { Ok(vec![]) });
        MvSync::with_programs(Arc::new(http), None, Some(bin.0.clone()), Arc::new(slow))
    };
    assert_eq!(service(release(b"2025")).install_engine(true, &mut |_| {}), Ok(true));
    // Something reads the new file, such as a virus scanner, so that it cannot get another name
    use std::os::windows::fs::OpenOptionsExt;
    let held = Arc::new(std::sync::Mutex::new(None));
    let hold = held.clone();
    let http = release(b"2026").downloads(move |_, file| {
        std::fs::write(file, b"2026")?;
        *hold.lock().unwrap() = Some(std::fs::OpenOptions::new().read(true).share_mode(1).open(file)?);
        Ok(())
    });
    assert!(service(http).install_engine(true, &mut |_| {}).is_err_and(|err| !err.is_unusable));
    assert_eq!(std::fs::read(&own).unwrap(), b"2025");
    drop(held.lock().unwrap().take());
    assert_eq!(service(release(b"2026")).install_engine(true, &mut |_| {}), Ok(true));
    assert_eq!(installed(&bin), b"2026");
}

fn page_with(id: &str) -> Vec<u8> {
    let video = json!({ "videoRenderer": { "videoId": id, "title": { "runs": [{ "text": "A song" }] }, "lengthText": { "simpleText": "4:20" } } });
    let data = json!({ "contents": { "twoColumnSearchResultsRenderer": { "primaryContents": { "sectionListRenderer": { "contents": [{ "itemSectionRenderer": { "contents": [video] } }] } } } } });
    format!("<script>var ytInitialData = {data};</script>").into_bytes()
}

/// Asks for the words of three different videos.
fn ask_three(service: &MvSync) -> Vec<Result<bool, Error>> {
    let track = |n: usize| Track { title: "A song".into(), raw_title: format!("A song {n}"), duration: Some(260.0), source: "Chrome".into(), ..Track::default() };
    (0..3).map(|n| service.captions_fallback(&track(n), &Cancel::new(), &|t| t.into()).map(|found| found.is_some())).collect()
}

#[test]
fn a_new_one_starts_with_a_clean_record_and_every_run_has_a_folder_of_its_own() {
    let bin = TempDir::new();
    std::fs::write(bin.0.join("yt-dlp.exe"), b"2025").unwrap();
    let sums = format!("{}  yt-dlp.exe", sha256(b"2026"));
    let count = std::sync::atomic::AtomicUsize::new(0);
    let http = FakeHttp::new(move |request| Ok((200, if request.url.contains("SHA2") { sums.clone().into_bytes() } else { page_with(&format!("v{}", count.fetch_add(1, Ordering::SeqCst))) }))).downloads(|_, file| Ok(std::fs::write(file, b"2026")?));
    let programs = Arc::new(FakePrograms::new(|run, _| if run.args.iter().any(|a| a == "--version") { Ok(vec![]) } else { Err(RunError::Failed("ERROR: refused".into())) }));
    let service = MvSync::with_programs(Arc::new(http), None, Some(bin.0.clone()), programs.clone());
    assert_eq!(ask_three(&service)[..2], [const { Err(Error::Unavailable) }; 2]);
    assert!(service.engine_trouble().is_some());
    assert_eq!(service.install_engine(false, &mut |_| {}), Ok(true));
    assert_eq!(service.engine_trouble(), None);
    let runs = programs.runs.lock().unwrap();
    assert!(runs.iter().any(|run| run.program.ends_with("yt-dlp-new.exe")) && runs.iter().any(|run| run.args.iter().any(|a| a == "--dump-single-json")));
    for run in runs.iter() {
        assert_eq!(run.temp, Some(bin.0.join("temp")), "{run:?}");
        assert!(run.timeout >= Duration::from_secs(40), "a busy computer needs up to 19 seconds only to start it: {run:?}");
    }
}

#[test]
fn yt_dlp_as_a_package_of_python_counts_when_it_says_something() {
    let service = |said: &'static str| {
        let count = std::sync::atomic::AtomicUsize::new(0);
        let http = FakeHttp::new(move |_| Ok((200, page_with(&format!("v{}", count.fetch_add(1, Ordering::SeqCst))))));
        let programs = FakePrograms::new(move |run, _| Err(if run.args[0] == "-m" { RunError::Failed(said.into()) } else { RunError::Missing }));
        MvSync::with_programs(Arc::new(http), None, None, Arc::new(programs))
    };
    let there = service("exit code: 1: ERROR: [youtube] v: Sign in to confirm you're not a bot");
    assert_eq!(ask_three(&there)[..2], [const { Err(Error::Unavailable) }; 2]);
    assert!(there.engine_trouble().is_some());
    let private = service("exit code: 1: ERROR: [youtube] v: Private video");
    assert_eq!((ask_three(&private), private.engine_trouble()), (vec![Ok(false); 3], None), "says nothing about yt-dlp");
    for missing in ["exit code: 1: python.exe: No module named yt_dlp", "exit code: 9009: Python was not found"] {
        let missing = service(missing);
        assert_eq!(ask_three(&missing), [const { Ok(false) }; 3]);
        assert_eq!(missing.engine_trouble(), None);
    }
}

/// yt-dlp.exe unpacks itself into the folder for temporary files, and only removes that when it may end by itself.
#[test]
fn what_an_ended_program_has_unpacked_does_not_stay() {
    let dir = TempDir::new();
    let unpack = |then: &str| Run { temp: Some(dir.0.clone()), ..run("cmd", &["/c", &format!("mkdir %TEMP%\\_MEI1 & echo x>%TMP%\\_MEI1\\x & dir /s /b %TEMP% & {then}")], 20_000) };
    let list = SystemPrograms.run(&unpack("exit 0"), &NEVER).unwrap();
    let list = String::from_utf8_lossy(&list);
    assert!(list.contains("_MEI1\\x") && list.contains(dir.0.file_name().unwrap().to_str().unwrap()), "{list}");
    assert_eq!(dir.files(), [""; 0]);

    // The second program works in the folder, which can only go once it has ended
    let started = Instant::now();
    let stop = || started.elapsed() > Duration::from_millis(700);
    assert_eq!(SystemPrograms.run(&unpack("cd /d %TEMP%\\_MEI1 & cmd /c ping -n 4 127.0.0.1 >nul"), &stop), Err(RunError::Cancelled));
    while !dir.files().is_empty() {
        assert!(started.elapsed() < Duration::from_secs(20), "{:?}", dir.files());
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn what_the_last_start_left_behind_is_removed() {
    let bin = TempDir::new();
    std::fs::create_dir_all(bin.0.join("temp").join("123-0").join("_MEI1")).unwrap();
    for name in ["yt-dlp.exe", "yt-dlp-new.exe", "yt-dlp-old.exe", "yt-dlp.exe.tmp"] {
        std::fs::write(bin.0.join(name), b"x").unwrap();
    }
    service_in(&bin, FakeHttp::new(|_| panic!("offline")));
    assert_eq!(bin.files(), ["yt-dlp.exe"]);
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

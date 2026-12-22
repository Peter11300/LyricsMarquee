//! What is playing, and whether another program fills the screen.
//!
//! With media-control installed macOS itself tells what plays, in whatever program. Without it the players and browsers
//! are asked one by one, see [`super::scripts`].

use super::scripts;
use crate::app::{Event, SYSTEM_SOURCE};
use crate::geometry::Rect;
use crate::mv_sync::{Programs, Run, RunError, SystemPrograms};
use crate::track_parser::{is_music_player, parse_track_metadata};
use crate::types::Track;
use crate::util::now_ms;
use objc2::rc::autoreleasepool;
use objc2_core_foundation::{CFArray, CFDictionary, CFRetained, CFString, CGRect};
use objc2_core_graphics::*;
use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const LOOK_EVERY: Duration = Duration::from_secs(1);
/// Pressing play / pause a second time soon after brings back what the first press paused, even when another player is
/// still running and has taken its place on the lyrics bar.
const UNDO_PAUSE: Duration = Duration::from_secs(10);
const RETRY: Duration = Duration::from_secs(3);
/// media-control that ran this long did not stumble over how it was called.
const RAN_WELL: Duration = Duration::from_secs(10);
/// How long the last song stays while media-control starts again.
const KEEP_SONG: Duration = Duration::from_secs(20);
/// Takes a moment only, but not while the computer is very busy.
const TOGGLE_WITHIN: Duration = Duration::from_secs(8);
const TEST_WITHIN: Duration = Duration::from_secs(20);
/// Fullscreen windows may begin below the notch.
const HIGHEST_NOTCH: f64 = 40.0;
const MENU_BAR_LAYER: f64 = 24.0;

pub fn source_name(app_id: &str) -> &'static str {
    let id = app_id.to_lowercase();
    let known: [(&[&str], &str); 10] = [
        (&["spotify"], "Spotify"), (&["apple", "music"], "Apple Music"), (&["chrome"], "Chrome"), (&["edge"], "Edge"), (&["safari"], "Safari"),
        (&["arc"], "Arc"), (&["thebrowser"], "Arc"), (&["brave"], "Brave"), (&["firefox"], "Firefox"), (&["vlc"], "VLC"),
    ];
    known.into_iter().find(|(parts, _)| parts.iter().all(|p| id.contains(p))).map_or(SYSTEM_SOURCE, |(_, name)| name)
}

pub fn media_control() -> Option<PathBuf> {
    ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"].iter().map(|dir| PathBuf::from(dir).join("media-control")).find(|file| file.exists())
}

// ---- media-control ----

/// What a line of `media-control stream` says is playing. `None`: the line is not about that.
fn heard(line: &str) -> Option<Option<Track>> {
    let line: Value = serde_json::from_str(line).ok()?;
    let payload = line.get("payload")?;
    let text = |key: &str| payload[key].as_str().unwrap_or_default().to_string();
    let seconds = |key: &str| payload[key].as_f64().map(|micros| micros / 1e6);
    let raw_title = text("title");
    if raw_title.is_empty() {
        return Some(None);
    }
    let raw_artist = text("artist");
    // Browsers play in helper programs of their own
    let app = [text("parentApplicationBundleIdentifier"), text("bundleIdentifier")].into_iter().find(|id| !id.is_empty()).unwrap_or_default();
    let source = source_name(&app);
    let parsed = parse_track_metadata(&raw_title, &raw_artist, is_music_player(source));
    let rate = payload["playbackRate"].as_f64();
    let is_playing = payload["playing"].as_bool().unwrap_or(rate.is_some_and(|r| r > 0.0));
    let elapsed = seconds("elapsedTimeMicros").map(|s| s.max(0.0));
    Some(Some(Track {
        title: parsed.title,
        artist: parsed.artist,
        alternates: parsed.alternates,
        album: text("album"),
        duration: seconds("durationMicros").filter(|d| *d > 0.0),
        elapsed_time: elapsed,
        is_playing,
        playback_rate: rate.unwrap_or(if is_playing { 1.0 } else { 0.0 }),
        source: source.into(),
        captured_at: payload["timestampEpochMicros"].as_f64().map_or_else(now_ms, |micros| micros / 1e3),
        has_accurate_timestamp: elapsed.is_some(),
        raw_title, raw_artist,
        is_manual: false,
    }))
}

/// What is known from media-control.
#[derive(Clone, Default)]
pub enum Heard {
    /// Too early to tell. The browsers are not asked meanwhile, as that makes macOS ask the user for permission.
    #[default]
    NotYet,
    /// It works. It is silent as long as nothing plays.
    Track(Option<Track>),
    /// It has ended and is started again. This is what it said last, and since when.
    Before(Option<Track>, Instant),
    /// Not installed, or it does not work with this macOS.
    Nothing,
}

pub type Shared = Arc<Mutex<Heard>>;

static LISTENER: Mutex<Option<Child>> = Mutex::new(None);

/// Ends media-control when nobody holds the other end of its input any more. That also happens when this program
/// crashes, or else it would go on until the next song.
const KEEPER: &str = r#""$0" "$@" </dev/null & exec >&-; read -r _; kill $! 2>/dev/null"#;

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn stop() {
    if let Some(mut child) = locked(&LISTENER).take() {
        drop(child.stdin.take());
        // Only fails when it was waited for already
        let _ = child.wait();
    }
}

fn kept(program: &Path, args: &[&str]) -> std::io::Result<Child> {
    Command::new("/bin/sh").args(["-c", KEEPER]).arg(program).args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()
}

fn listen_once(program: &Path, knows_no_artwork: bool, state: &Shared, wake: &Sender<()>) -> std::io::Result<()> {
    let args = ["stream", "--no-diff", "--micros", "--debounce=50", "--no-artwork"];
    let mut child = kept(program, &args[..if knows_no_artwork { 5 } else { 4 }])?;
    let output = child.stdout.take();
    *locked(&LISTENER) = Some(child);
    for line in output.into_iter().flat_map(|o| BufReader::new(o).lines()) {
        let line = line?;
        // Titles come from strangers: one that breaks this must not end the listening
        if let Some(track) = catch_unwind(AssertUnwindSafe(|| heard(&line))).ok().flatten() {
            *locked(state) = Heard::Track(track);
            let _ = wake.send(());
        }
    }
    Ok(())
}

/// How media-control did so far.
struct Tries {
    has_worked: bool,
    /// One after the other.
    failures: u32,
    /// Versions before 0.7.3 end at once when they are called with `--no-artwork`.
    knows_no_artwork: bool,
}

impl Tries {
    fn new() -> Self {
        Self { has_worked: false, failures: 0, knows_no_artwork: true }
    }

    fn ended(&mut self, ran_well: bool) {
        if ran_well {
            self.has_worked = true;
            self.failures = 1;
        } else {
            self.failures += 1;
            self.knows_no_artwork = !self.knows_no_artwork;
        }
    }

    /// Whether the players are asked instead. That makes macOS ask the user for permission, so not for a short break,
    /// as when Homebrew brings a newer version.
    fn is_given_up(&self) -> bool {
        self.failures >= if self.has_worked { 3 } else { 2 }
    }

    fn pause(&self) -> Duration {
        RETRY * 2u32.pow(self.failures.saturating_sub(1).min(4))
    }
}

/// Runs for ever: it may be installed later, and it may break down.
fn listen(state: &Shared, wake: &Sender<()>) {
    let mut tries = Tries::new();
    loop {
        let works = media_control().map(|program| {
            let test = SystemPrograms.run(&Run::new(&program, ["test"], TEST_WITHIN), &|| false);
            (program, test)
        });
        // Too slow for the test only means that the computer is busy
        if let Some((program, Ok(_) | Err(RunError::TimedOut))) = &works {
            if tries.failures == 0 {
                *locked(state) = Heard::Track(None);
            }
            let start = Instant::now();
            // An error ends it like any other end
            let _ = listen_once(program, tries.knows_no_artwork, state, wake);
            stop();
            let has_spoken = matches!(*locked(state), Heard::Track(Some(_)));
            tries.ended(has_spoken || start.elapsed() >= RAN_WELL);
        } else if works.is_none() && (!tries.has_worked || tries.is_given_up()) {
            tries = Tries::new(); // whatever is installed later begins anew
            *locked(state) = Heard::Nothing;
            std::thread::sleep(RETRY);
            continue;
        } else {
            tries.failures += 1;
        }
        let mut now = locked(state);
        *now = match std::mem::take(&mut *now) {
            _ if tries.is_given_up() => Heard::Nothing,
            Heard::Track(track) => Heard::Before(track, Instant::now()),
            other => other,
        };
        drop(now);
        std::thread::sleep(tries.pause());
    }
}

/// Once for the whole program: there is only one place for the running media-control.
pub fn listen_always(wake: Sender<()>) -> Shared {
    let heard = Shared::default();
    let shared = heard.clone();
    std::thread::spawn(move || listen(&shared, &wake));
    heard
}

// ---- Fullscreen ----

#[derive(Clone, Copy, Debug)]
struct Window {
    layer: f64,
    process: f64,
    rect: Rect,
}

fn rect(r: CGRect) -> Rect {
    Rect { x: r.origin.x, y: r.origin.y, width: r.size.width, height: r.size.height }
}

/// `windows` from front to back. The one in front covers its screen, and not only what the menu bar leaves.
fn is_fullscreen(windows: &[Window], screens: &[Rect], own_process: f64) -> bool {
    let Some(front) = windows.iter().find(|w| w.layer == 0.0 && w.process != own_process && w.rect.width > 1.0) else { return false };
    screens.iter().any(|s| {
        let r = front.rect;
        let fills = r.x <= s.x + 1.0 && r.right() >= s.right() - 1.0 && r.bottom() >= s.bottom() - 1.0;
        let has_menu_bar = windows.iter().any(|w| w.layer == MENU_BAR_LAYER && w.rect.width >= s.width && s.contains(w.rect.x, w.rect.y));
        fills && r.x >= s.x - 1.0 && (r.y <= s.y + 1.0 || !has_menu_bar && r.y <= s.y + HIGHEST_NOTCH)
    })
}

fn windows() -> Vec<Window> {
    let options = CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
    let Some(list) = CGWindowListCopyWindowInfo(options, kCGNullWindowID) else { return vec![] };
    // SAFETY: the system documents a list of dictionaries, with these types for these names
    unsafe {
        let list = CFRetained::cast_unchecked::<CFArray<CFDictionary<CFString, objc2_core_foundation::CFType>>>(list);
        list.iter().filter_map(|window| {
            let number = |key: &CFString| window.get(key)?.downcast_ref::<objc2_core_foundation::CFNumber>()?.as_f64();
            let bounds = window.get(kCGWindowBounds)?;
            let mut r = CGRect::default();
            let is_known = CGRectMakeWithDictionaryRepresentation(bounds.downcast_ref::<CFDictionary>(), &mut r);
            is_known.then_some(Window { layer: number(kCGWindowLayer)?, process: number(kCGWindowOwnerPID)?, rect: rect(r) })
        }).collect()
    }
}

fn screens() -> Vec<Rect> {
    let (mut ids, mut count) = ([0; 16], 0);
    // SAFETY: the length goes along with the buffer
    unsafe { CGGetActiveDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut count) };
    ids[..count as usize].iter().map(|id| rect(CGDisplayBounds(*id))).collect()
}

pub fn is_foreground_fullscreen() -> bool {
    is_fullscreen(&windows(), &screens(), std::process::id() as f64)
}

// ---- Play and pause ----

fn run(program: impl Into<PathBuf>, args: &[&str]) -> bool {
    SystemPrograms.run(&Run::new(program, args.iter().copied(), TOGGLE_WITHIN), &|| false).is_ok()
}

#[derive(Clone, Debug, PartialEq)]
enum Player {
    /// Told directly, by the name of the program.
    App(&'static str),
    /// Whatever macOS thinks is playing.
    Current,
}

impl Player {
    fn of(track: Option<&Track>) -> Self {
        match track.map(|t| t.source.as_str()) {
            Some("Spotify") => Self::App("Spotify"),
            Some("Apple Music") => Self::App("Music"),
            _ => Self::Current,
        }
    }
    fn toggle(&self) -> bool {
        match self {
            // "is running": telling a closed program anything would start it
            Self::App(name) => run("/usr/bin/osascript", &["-e", &format!("if application \"{name}\" is running then tell application \"{name}\" to playpause")]),
            Self::Current => media_control().is_some_and(|program| run(program, &["toggle-play-pause"])),
        }
    }
    /// Whether it still waits to go on. The user may have done that in the program itself.
    fn is_paused(&self) -> bool {
        match self {
            Self::App(name) => scripts::state_of(name).as_deref() == Some("paused"),
            // Another one may have taken its place, and that cannot be told apart
            Self::Current => false,
        }
    }
}

fn track_now(heard: &Shared) -> Option<Track> {
    let heard = locked(heard).clone();
    match heard {
        Heard::NotYet => None,
        Heard::Track(track) => track,
        Heard::Before(track, since) => track.filter(|_| since.elapsed() < KEEP_SONG),
        Heard::Nothing => scripts::look(media_control().is_none()),
    }
}

type PausedByUs = Option<(Player, Instant)>;

fn play_or_pause(track: Option<&Track>, paused_by_us: &mut PausedByUs) -> bool {
    let undo = paused_by_us.take().filter(|(player, at)| at.elapsed() < UNDO_PAUSE && player.is_paused()).map(|(player, _)| player);
    let is_undo = undo.is_some();
    let player = undo.unwrap_or_else(|| Player::of(track));
    let worked = player.toggle();
    if worked && !is_undo && track.is_some_and(|t| t.is_playing) {
        *paused_by_us = Some((player, Instant::now()));
    }
    worked
}

/// What was playing when [`watch`] looked last.
pub type Last = Arc<Mutex<Option<Track>>>;

/// Runs until all senders of `presses` are gone. Not part of [`watch`]: a browser that does not answer holds that up for
/// seconds.
pub fn play_and_pause(presses: &Receiver<()>, last: &Last, wake: &Sender<()>, send: impl Fn(Event)) {
    let mut paused_by_us = None;
    while presses.recv().is_ok() {
        let track = locked(last).clone();
        send(Event::PlayPause(autoreleasepool(|_| play_or_pause(track.as_ref(), &mut paused_by_us))));
        let _ = wake.send(());
    }
}

/// Runs until all senders of `wakes` are gone.
pub fn watch(wakes: &Receiver<()>, heard: &Shared, last: &Last, send: impl Fn(Event)) {
    let mut was_fullscreen = false;
    loop {
        // This thread never ends, so what macOS lends it has to be given back each time
        let (track, is_fullscreen) = autoreleasepool(|_| (track_now(heard), is_foreground_fullscreen()));
        if is_fullscreen != was_fullscreen {
            was_fullscreen = is_fullscreen;
            send(Event::Fullscreen(is_fullscreen));
        }
        locked(last).clone_from(&track);
        send(Event::Track(track));
        if wakes.recv_timeout(LOOK_EVERY) == Err(RecvTimeoutError::Disconnected) {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn players_are_known_by_their_app_id() {
        for (id, name) in [
            ("com.spotify.client", "Spotify"), ("com.apple.Music", "Apple Music"), ("com.google.Chrome", "Chrome"), ("com.microsoft.edgemac", "Edge"), ("com.apple.Safari", "Safari"),
            ("company.thebrowser.Browser", "Arc"), ("com.brave.Browser", "Brave"), ("org.mozilla.firefox", "Firefox"), ("org.videolan.vlc", "VLC"), ("com.apple.TV", SYSTEM_SOURCE), ("", SYSTEM_SOURCE),
        ] {
            assert_eq!(source_name(id), name, "{id}");
        }
    }

    #[test]
    fn a_line_of_media_control_becomes_a_track() {
        let line = r#"{"type":"data","diff":false,"payload":{"title":"晴天","artist":"周杰倫","album":"葉惠美","bundleIdentifier":"com.spotify.client","playing":true,"playbackRate":1,"durationMicros":269000000,"elapsedTimeMicros":12500000,"timestampEpochMicros":1700000000500000}}"#;
        let track = heard(line).unwrap().unwrap();
        assert_eq!((track.title.as_str(), track.artist.as_str(), track.source.as_str()), ("晴天", "周杰倫", "Spotify"));
        assert_eq!((track.duration, track.elapsed_time, track.captured_at), (Some(269.0), Some(12.5), 1700000000500.0));
        assert!(track.is_playing && track.has_accurate_timestamp);
        assert!(matches!(heard(r#"{"type":"data","diff":false,"payload":{}}"#), Some(None)), "nothing plays");
        assert!(heard("not json").is_none() && heard("{}").is_none());
        let helper = heard(r#"{"payload":{"title":"A","bundleIdentifier":"com.apple.WebKit.GPU","parentApplicationBundleIdentifier":"com.apple.Safari"}}"#).unwrap().unwrap();
        assert_eq!((helper.source.as_str(), helper.is_playing, helper.has_accurate_timestamp), ("Safari", false, false));
    }

    #[test]
    fn an_old_media_control_is_called_without_the_new_option() {
        let mut tries = Tries::new();
        tries.ended(false);
        assert!(!tries.knows_no_artwork && !tries.is_given_up(), "the browsers are not asked before the second try");
        tries.ended(true);
        assert!(!tries.knows_no_artwork, "what worked stays");
        assert!(!tries.is_given_up(), "a short break");
        tries.ended(false);
        tries.ended(false);
        assert!(tries.is_given_up());
        (0..99).for_each(|_| tries.ended(false));
        assert_eq!(tries.pause(), RETRY * 16);
    }

    #[test]
    fn the_last_song_stays_while_media_control_starts_again() {
        let song = Track { title: "晴天".into(), ..Track::default() };
        let now = |since| track_now(&Arc::new(Mutex::new(Heard::Before(Some(song.clone()), since))));
        assert_eq!(now(Instant::now()).unwrap().title, "晴天");
        assert!(Instant::now().checked_sub(KEEP_SONG).is_none_or(|long_ago| now(long_ago).is_none()));
    }

    /// Stands in for media-control 0.7.2.
    #[test]
    fn a_program_that_refuses_the_option_is_heard_all_the_same() {
        use std::os::unix::fs::PermissionsExt;
        let dir = crate::user_file::tests::TempDir::new();
        let program = dir.0.join("media-control");
        std::fs::write(&program, "#!/bin/sh\ncase \"$*\" in *--no-artwork*) exit 1;; esac\necho '{\"payload\":{\"title\":\"A\",\"artist\":\"B\"}}'\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let (wake, _wakes) = std::sync::mpsc::channel();
        let state = Shared::default();
        listen_once(&program, true, &state, &wake).unwrap();
        stop();
        assert!(matches!(*locked(&state), Heard::NotYet));
        listen_once(&program, false, &state, &wake).unwrap();
        stop();
        assert!(matches!(&*locked(&state), Heard::Track(Some(track)) if track.title == "A"));
    }

    #[test]
    fn the_helper_ends_with_us() {
        let is_alive = |pid: &str| Command::new("/bin/kill").args(["-0", pid]).stderr(Stdio::null()).status().unwrap().success();
        let mut child = kept(Path::new("/bin/sh"), &["-c", "echo $$; exec sleep 60"]).unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let pid = lines.next().unwrap().unwrap();
        assert!(is_alive(&pid));
        drop(child.stdin.take()); // as it happens when we end, in whatever way
        child.wait().unwrap();
        assert!(lines.next().is_none(), "it has let go of its output");
        assert!(!is_alive(&pid));

        let mut child = kept(Path::new("/bin/echo"), &["over"]).unwrap();
        let lines: Vec<String> = BufReader::new(child.stdout.take().unwrap()).lines().map_while(Result::ok).collect();
        assert_eq!(lines, ["over"], "its end is noticed");
        drop(child.stdin.take());
        child.wait().unwrap();
    }

    #[test]
    fn only_a_window_over_the_whole_screen_is_fullscreen() {
        let screen = Rect { x: 0.0, y: 0.0, width: 1710.0, height: 1107.0 };
        let window = |layer: f64, process: f64, x: f64, y: f64, width: f64, height: f64| Window { layer, process, rect: Rect { x, y, width, height } };
        let menu_bar = window(24.0, 1.0, 0.0, 0.0, 1710.0, 34.0);
        let check = |windows: &[Window]| is_fullscreen(windows, &[screen, Rect { x: 1710.0, ..screen }], 7.0);
        assert!(!check(&[]));
        assert!(!check(&[menu_bar, window(0.0, 2.0, 0.0, 34.0, 1710.0, 1073.0)]), "only as large as the menu bar allows");
        assert!(check(&[window(0.0, 2.0, 0.0, 34.0, 1710.0, 1073.0)]), "below the notch");
        assert!(check(&[menu_bar, window(0.0, 2.0, 0.0, 0.0, 1710.0, 1107.0)]), "the menu bar was called back for a moment");
        assert!(check(&[window(3.0, 7.0, 0.0, 0.0, 900.0, 90.0), window(0.0, 2.0, 1710.0, 0.0, 1710.0, 1107.0)]), "on the other screen, behind our bar");
        assert!(!check(&[window(0.0, 2.0, 100.0, 100.0, 300.0, 300.0), window(0.0, 3.0, 0.0, 0.0, 1710.0, 1107.0)]), "something is in front of it");
        assert!(!check(&[window(0.0, 7.0, 0.0, 0.0, 1710.0, 1107.0)]), "our own");
        is_foreground_fullscreen(); // the real windows can be read
        assert!(!screens().is_empty());
    }

    #[test]
    fn spotify_and_music_are_told_directly() {
        let of = |source: &str| Player::of(Some(&Track { source: source.into(), ..Track::default() }));
        assert_eq!((of("Spotify"), of("Apple Music"), of("Chrome (YouTube)")), (Player::App("Spotify"), Player::App("Music"), Player::Current));
        assert_eq!(Player::of(None), Player::Current);
        assert!(!Player::Current.is_paused());
    }
}

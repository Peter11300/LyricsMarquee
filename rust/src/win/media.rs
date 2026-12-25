//! What is playing (from the media controls of Windows) and whether another program fills the screen.

use super::shell::class_name;
use crate::app::{Event, SYSTEM_SOURCE};
use crate::play_pause::{press, Button, Player};
use crate::track_parser::{is_music_player, parse_track_metadata};
use crate::types::Track;
use crate::util::{now_ms, Told};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
use windows::core::{Error, Result, RuntimeType};
use windows::Foundation::{AsyncStatus, IAsyncOperation, TimeSpan, TypedEventHandler};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager, GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Win32::Foundation::{ERROR_TIMEOUT, RECT};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, GWL_STYLE, WS_CAPTION};

/// Windows tells when something is new. This is for what it does not tell: a player that says nothing, and programs that
/// fill the screen.
const LOOK_EVERY: Duration = Duration::from_millis(900);
/// With a new song several things change one after another.
const SETTLE: Duration = Duration::from_millis(50);
/// How long the length of a new song is waited for, and how often it is looked for meanwhile.
const LONGEST_HALF_TOLD: Duration = Duration::from_millis(600);
const LOOK_AGAIN: Duration = Duration::from_millis(100);
/// A player that hangs must not take the lyrics of all others with it.
const LONGEST_ANSWER: Duration = Duration::from_secs(3);
const TICKS_1601_TO_1970: i64 = 116_444_736_000_000_000; // of 100 ns

pub fn source_name(app_id: &str) -> &'static str {
    let id = app_id.to_lowercase();
    let known: [(&[&str], &str); 10] = [
        (&["spotify"], "Spotify"), (&["apple", "music"], "Apple Music"), (&["chrome"], "Chrome"), (&["edge"], "Edge"), (&["safari"], "Safari"),
        (&["arc"], "Arc"), (&["thebrowser"], "Arc"), (&["brave"], "Brave"), (&["firefox"], "Firefox"), (&["vlc"], "VLC"),
    ];
    known.into_iter().find(|(parts, _)| parts.iter().all(|p| id.contains(p))).map_or(SYSTEM_SOURCE, |(_, name)| name)
}

fn wait_for<T: RuntimeType + 'static>(answer: IAsyncOperation<T>) -> Result<T> {
    let start = Instant::now();
    while answer.Status()? == AsyncStatus::Started {
        if start.elapsed() > LONGEST_ANSWER {
            let _ = answer.Cancel();
            return Err(Error::from_hresult(ERROR_TIMEOUT.to_hresult()));
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    answer.GetResults()
}

fn seconds(span: TimeSpan) -> f64 {
    span.duration as f64 / 1e7
}

fn is_status(session: &Session, status: Status) -> bool {
    session.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()).is_ok_and(|s| s == status)
}

/// Why the loop of [`watch`] goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wake {
    /// It is time, or a player has something new.
    Look,
    /// A player came or went.
    Players,
    Press(Button),
}

/// Hears from Windows when a player has something new.
struct Ears {
    manager: Manager,
    players_changed: Option<i64>,
    /// Each with what takes the ears away again: for the song, playing or not, and the position with the length.
    players: Vec<(Session, [Option<i64>; 3])>,
}

impl Ears {
    /// Whatever cannot be heard is noticed at the next regular look.
    fn new(manager: &Manager, wakes: &Sender<Wake>) -> Self {
        let tell = |what: Wake| {
            let wakes = wakes.clone();
            move || { let _ = wakes.send(what); } // fails when nobody waits any more
        };
        let players_changed = { let tell = tell(Wake::Players); manager.SessionsChanged(&TypedEventHandler::new(move |_, _| { tell(); Ok(()) })).ok() };
        let players = manager.GetSessions().into_iter().flatten().map(|player| {
            let song = { let tell = tell(Wake::Look); player.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| { tell(); Ok(()) })).ok() };
            let state = { let tell = tell(Wake::Look); player.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| { tell(); Ok(()) })).ok() };
            // Some players tell this a moment after the others
            let line = { let tell = tell(Wake::Look); player.TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| { tell(); Ok(()) })).ok() };
            (player, [song, state, line])
        }).collect();
        Self { manager: manager.clone(), players_changed, players }
    }
}

impl Drop for Ears {
    /// Fails for players that are gone, and then there is nothing to take back.
    fn drop(&mut self) {
        if let Some(token) = self.players_changed {
            let _ = self.manager.RemoveSessionsChanged(token);
        }
        for (player, [song, state, line]) in &self.players {
            if let Some(token) = song {
                let _ = player.RemoveMediaPropertiesChanged(*token);
            }
            if let Some(token) = state {
                let _ = player.RemovePlaybackInfoChanged(*token);
            }
            if let Some(token) = line {
                let _ = player.RemoveTimelinePropertiesChanged(*token);
            }
        }
    }
}

/// Waits for the next reason to look. What comes shortly after belongs to it, except the shortcut, which is not to wait;
/// `is_missed` then remembers that players came or went.
fn next_wake(wakes: &Receiver<Wake>, longest: Duration, is_missed: &mut bool) -> std::result::Result<Wake, RecvTimeoutError> {
    if std::mem::take(is_missed) {
        return Ok(Wake::Players);
    }
    let mut wake = match wakes.recv_timeout(longest) {
        Err(RecvTimeoutError::Timeout) => return Ok(Wake::Look),
        Err(gone) => return Err(gone),
        Ok(Wake::Press(button)) => return Ok(Wake::Press(button)),
        Ok(wake) => wake,
    };
    let start = Instant::now();
    while let Ok(more) = wakes.recv_timeout(SETTLE.saturating_sub(start.elapsed())) {
        match more {
            Wake::Press(_) => {
                *is_missed = wake == Wake::Players;
                return Ok(more);
            }
            Wake::Players => wake = Wake::Players,
            Wake::Look => {}
        }
    }
    Ok(wake)
}

/// A new title often comes a moment before the length of its song. Until then the player still tells that of the song
/// before, and the lyrics would be looked for with it.
#[derive(Default)]
struct HalfTold {
    /// Title and artist, and what came with them: when the player said where it is, and the length.
    last: Option<([String; 2], (f64, Option<f64>))>,
    since: Option<Instant>,
}

impl HalfTold {
    /// Whether it is better to look again a little later.
    fn is_it(&mut self, track: Option<&Track>, now: Instant) -> bool {
        let told = track.map(|t| ([t.raw_title.clone(), t.raw_artist.clone()], (t.captured_at, t.duration)));
        let is_old_length = matches!((&self.last, &told), (Some((song, length)), Some((new_song, new_length))) if song != new_song && length == new_length && length.1.is_some());
        if is_old_length && now.duration_since(*self.since.get_or_insert(now)) < LONGEST_HALF_TOLD {
            return true;
        }
        (self.last, self.since) = (told, None);
        false
    }
}

impl Player for Session {
    fn is_paused(&self) -> bool {
        is_status(self, Status::Paused)
    }
    fn obey(&self, button: Button) -> bool {
        let controls = || self.GetPlaybackInfo().and_then(|i| i.Controls());
        match button {
            Button::PlayPause => self.TryTogglePlayPauseAsync(),
            // Windows says that it worked as well when the player has no such button
            Button::Previous if controls().and_then(|c| c.IsPreviousEnabled()).unwrap_or(false) => self.TrySkipPreviousAsync(),
            Button::Next if controls().and_then(|c| c.IsNextEnabled()).unwrap_or(false) => self.TrySkipNextAsync(),
            _ => return false,
        }.and_then(wait_for).unwrap_or(false)
    }
}

/// The first one that plays, else the one Windows thinks is current. An error: this manager is of no use any more.
fn choose(manager: &Manager) -> Result<Option<Session>> {
    let playing = manager.GetSessions()?.into_iter().find(|s| is_status(s, Status::Playing));
    Ok(playing.or_else(|| manager.GetCurrentSession().ok()))
}

fn read(session: &Session, told: &mut Told) -> Result<Option<Track>> {
    let properties = wait_for(session.TryGetMediaPropertiesAsync()?)?;
    let raw_title = properties.Title()?.to_string_lossy();
    if raw_title.is_empty() {
        return Ok(None);
    }
    let raw_artist = properties.Artist().unwrap_or_default().to_string_lossy();
    let source = source_name(&session.SourceAppUserModelId().unwrap_or_default().to_string_lossy());
    let parsed = parse_track_metadata(&raw_title, &raw_artist, is_music_player(source));
    let is_playing = is_status(session, Status::Playing);
    let rate = session.GetPlaybackInfo().and_then(|i| i.PlaybackRate()).and_then(|r| r.Value()).ok();
    let timeline = session.GetTimelineProperties().ok();
    let position = timeline.as_ref().and_then(|t| t.Position().ok()).map(|p| seconds(p).max(0.0));
    let duration = timeline.as_ref().and_then(|t| t.EndTime().ok()).map(seconds).filter(|d| *d > 0.0);
    // Some players leave it at the year 1601
    let updated = timeline.as_ref().and_then(|t| t.LastUpdatedTime().ok()).map(|t| t.universal_time - TICKS_1601_TO_1970).filter(|t| *t > 0);
    Ok(Some(Track {
        title: parsed.title,
        artist: parsed.artist,
        alternates: parsed.alternates,
        album: properties.AlbumTitle().unwrap_or_default().to_string_lossy(),
        duration,
        elapsed_time: position,
        is_playing,
        playback_rate: rate.unwrap_or(if is_playing { 1.0 } else { 0.0 }),
        source: source.into(),
        captured_at: updated.map_or_else(now_ms, |t| told.own_time(t as f64 / 1e4)),
        has_accurate_timestamp: position.is_some() && duration.is_some(),
        raw_title, raw_artist,
        is_manual: false,
    }))
}

/// Covers its screen, and is neither the desktop, the taskbar nor this program.
pub fn is_foreground_fullscreen() -> bool {
    // SAFETY: plain calls with structures of the right size; a window that is gone makes them fail
    unsafe {
        let window = GetForegroundWindow();
        let mut process = 0;
        GetWindowThreadProcessId(window, Some(&mut process));
        if window.is_invalid() || process == GetCurrentProcessId() || ["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd", "TaskListThumbnailWnd"].contains(&class_name(window).as_str()) {
            return false;
        }
        let mut rect = RECT::default();
        let mut screen = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetWindowRect(window, &mut rect).is_err() || !GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut screen).as_bool() {
            return false;
        }
        let all = screen.rcMonitor;
        let covers = rect.left <= all.left + 1 && rect.top <= all.top + 1 && rect.right >= all.right - 1 && rect.bottom >= all.bottom - 1;
        // With a taskbar that hides itself, a normal maximized window covers the screen as well
        let is_maximized = screen.rcWork == all && GetWindowLongW(window, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0;
        covers && !is_maximized
    }
}

/// Runs as long as the program. `wakes` are both ends of one channel.
pub fn watch(wakes: &(Sender<Wake>, Receiver<Wake>), send: impl Fn(Event)) {
    // SAFETY: this thread has no other use of COM
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let mut manager: Option<Manager> = None;
    let mut ears: Option<Ears> = None;
    let mut half_told = HalfTold::default();
    let mut is_missed = false;
    let mut paused_by_us = None;
    let mut failures = 0;
    let mut was_fullscreen = false;
    let mut told = Told::default();
    loop {
        // Asked for again when it failed: right after the start of Windows the service may not run yet, and it may be
        // started again later
        manager = manager.or_else(|| Manager::RequestAsync().and_then(wait_for).ok());
        let chosen = manager.as_ref().and_then(|m| choose(m).map_err(|_| ()).transpose());
        if let Some(Err(())) = chosen {
            (manager, ears) = (None, None);
        }
        // Before the look: what changes after it is heard
        ears = ears.or_else(|| manager.as_ref().map(|m| Ears::new(m, &wakes.0)));
        let chosen = chosen.and_then(std::result::Result::ok);
        let is_fullscreen = is_foreground_fullscreen();
        if is_fullscreen != was_fullscreen {
            was_fullscreen = is_fullscreen;
            send(Event::Fullscreen(is_fullscreen));
        }
        // Titles come from strangers: one that breaks this must not keep the shortcut from working
        let track = chosen.as_ref().map_or(Some(None), |s| catch_unwind(AssertUnwindSafe(|| read(s, &mut told))).ok().and_then(Result::ok));
        failures = if track.is_some() { 0 } else { failures + 1 };
        let is_half_told = track.as_ref().is_some_and(|t| half_told.is_it(t.as_ref(), Instant::now()));
        // A player that does not answer once still plays: its lyrics stay
        if !is_half_told && (track.is_some() || failures > 1) {
            send(Event::Track(track.flatten()));
        }

        match next_wake(&wakes.1, if is_half_told { LOOK_AGAIN } else { LOOK_EVERY }, &mut is_missed) {
            Err(_) => return,
            Ok(Wake::Look) => {}
            Ok(Wake::Players) => ears = None,
            Ok(Wake::Press(button)) => {
                let is_playing = chosen.as_ref().is_some_and(|s| is_status(s, Status::Playing));
                send(Event::Pressed(button, press(button, chosen, is_playing, &mut paused_by_us, Instant::now())));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn the_length_of_the_last_song_is_not_taken_for_that_of_the_next() {
        let track = |title: &str, captured_at: f64, duration: Option<f64>| Some(Track { raw_title: title.into(), captured_at, duration, ..Track::default() });
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut half_told = HalfTold::default();
        assert!(!half_told.is_it(track("A", 1.0, Some(200.0)).as_ref(), at(0)));
        assert!(!half_told.is_it(track("A", 1.0, Some(200.0)).as_ref(), at(900)));
        assert!(half_told.is_it(track("B", 1.0, Some(200.0)).as_ref(), at(1000)));
        assert!(half_told.is_it(track("B", 1.0, Some(200.0)).as_ref(), at(1100)));
        assert!(!half_told.is_it(track("B", 2.0, Some(180.0)).as_ref(), at(1200)), "there it is");
        // As long as the one before, but told anew
        assert!(!half_told.is_it(track("C", 3.0, Some(180.0)).as_ref(), at(2000)));
        // A player that never says so: the song is shown all the same
        assert!(half_told.is_it(track("D", 3.0, Some(180.0)).as_ref(), at(3000)));
        assert!(!half_told.is_it(track("D", 3.0, Some(180.0)).as_ref(), at(3650)));
        assert!(!half_told.is_it(track("D", 3.0, Some(180.0)).as_ref(), at(3700)));
        // Without any length there is nothing to wait for, and nothing after a pause without a song
        assert!(!half_told.is_it(track("E", 4.0, None).as_ref(), at(4000)));
        assert!(!half_told.is_it(track("F", 4.0, None).as_ref(), at(4100)));
        assert!(!half_told.is_it(None, at(4200)));
        assert!(!half_told.is_it(track("G", 4.0, Some(5.0)).as_ref(), at(4300)));
    }

    #[test]
    fn what_changes_together_is_looked_at_once_and_the_shortcut_does_not_wait() {
        let (tell, wakes) = channel();
        let mut is_missed = false;
        [Wake::Look, Wake::Players, Wake::Look].into_iter().for_each(|w| tell.send(w).unwrap());
        assert_eq!(next_wake(&wakes, LOOK_EVERY, &mut is_missed), Ok(Wake::Players));
        assert_eq!(next_wake(&wakes, Duration::from_millis(20), &mut is_missed), Ok(Wake::Look), "time is up");
        let (next, toggle) = (Wake::Press(Button::Next), Wake::Press(Button::PlayPause));
        [Wake::Look, Wake::Players, next, toggle, Wake::Look].into_iter().for_each(|w| tell.send(w).unwrap());
        assert_eq!(next_wake(&wakes, LOOK_EVERY, &mut is_missed), Ok(next));
        assert_eq!(next_wake(&wakes, LOOK_EVERY, &mut is_missed), Ok(Wake::Players), "not forgotten");
        assert_eq!(next_wake(&wakes, LOOK_EVERY, &mut is_missed), Ok(toggle), "nor is the second press");
        assert_eq!(next_wake(&wakes, LOOK_EVERY, &mut is_missed), Ok(Wake::Look));
        drop(tell);
        assert!(next_wake(&wakes, LOOK_EVERY, &mut is_missed).is_err());
    }

    /// Not a check: when a song is noticed. Together with `cargo run --example fake_player`, see there.
    #[test]
    #[ignore]
    fn notices() {
        let ends = channel();
        std::thread::spawn(move || {
            let last = std::cell::RefCell::new(None);
            watch(&ends, |event| if let Event::Track(track) = event {
                let song = track.map(|t| (t.raw_title, t.duration, t.is_playing));
                if *last.borrow() != song {
                    println!("{:.0} {song:?}", crate::util::clock_ms());
                    *last.borrow_mut() = song;
                }
            });
        });
        std::thread::sleep(Duration::from_secs(std::env::var("NOTICE_FOR").map_or(20, |s| s.parse().unwrap())));
    }

    /// Not a check: presses the buttons of `cargo run --example fake_player -- fake A 200 0 60 other 200 60` and of
    /// nobody else.
    #[test]
    #[ignore]
    fn presses() {
        let manager = Manager::RequestAsync().and_then(wait_for).unwrap();
        let title = |s: &Session| s.TryGetMediaPropertiesAsync().and_then(wait_for).and_then(|p| p.Title()).map(|t| t.to_string_lossy()).unwrap_or_default();
        println!("playing: {}", manager.GetSessions().unwrap().into_iter().filter(|s| is_status(s, Status::Playing)).count());
        let Some(fake) = manager.GetSessions().unwrap().into_iter().find(|s| title(s) == "fake") else { panic!("start it first") };
        println!("previous, without our check: {:?}", fake.TrySkipPreviousAsync().and_then(wait_for));
        for button in [Button::Previous, Button::PlayPause, Button::PlayPause, Button::Next, Button::Next] {
            println!("{button:?}: {}", fake.obey(button));
            std::thread::sleep(Duration::from_millis(500));
            println!("  now {}, playing {}", title(&fake), is_status(&fake, Status::Playing));
        }
    }

    #[test]
    fn players_are_known_by_their_app_id() {
        for (id, name) in [
            ("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", "Spotify"), ("AppleInc.AppleMusicWin_nzyj5cx40ttqa!App", "Apple Music"), ("Chrome", "Chrome"), ("MSEdge", "Edge"),
            ("308046B0AF4A39CB", SYSTEM_SOURCE), ("firefox.exe", "Firefox"), ("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic", SYSTEM_SOURCE), ("", SYSTEM_SOURCE), ("TheBrowserCompany.Arc", "Arc"),
        ] {
            assert_eq!(source_name(id), name, "{id}");
        }
    }
}

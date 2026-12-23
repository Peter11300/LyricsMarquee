//! What is playing (from the media controls of Windows) and whether another program fills the screen.

use super::shell::class_name;
use crate::app::{Event, SYSTEM_SOURCE};
use crate::play_pause::{press, Player};
use crate::track_parser::{is_music_player, parse_track_metadata};
use crate::types::Track;
use crate::util::{now_ms, Told};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};
use windows::core::{Error, Result, RuntimeType};
use windows::Foundation::{AsyncStatus, IAsyncOperation, TimeSpan};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager, GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Win32::Foundation::{ERROR_TIMEOUT, RECT};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, GWL_STYLE, WS_CAPTION};

const LOOK_EVERY: Duration = Duration::from_millis(900);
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

impl Player for Session {
    fn is_paused(&self) -> bool {
        is_status(self, Status::Paused)
    }
    fn toggle(&self) -> bool {
        self.TryTogglePlayPauseAsync().and_then(wait_for).unwrap_or(false)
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

/// Runs until `requests` (each one is "play / pause") is closed.
pub fn watch(requests: &Receiver<()>, send: impl Fn(Event)) {
    // SAFETY: this thread has no other use of COM
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let mut manager: Option<Manager> = None;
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
            manager = None;
        }
        let chosen = chosen.and_then(std::result::Result::ok);
        let is_fullscreen = is_foreground_fullscreen();
        if is_fullscreen != was_fullscreen {
            was_fullscreen = is_fullscreen;
            send(Event::Fullscreen(is_fullscreen));
        }
        // Titles come from strangers: one that breaks this must not keep the shortcut from working
        let track = chosen.as_ref().map_or(Some(None), |s| catch_unwind(AssertUnwindSafe(|| read(s, &mut told))).ok().and_then(Result::ok));
        failures = if track.is_some() { 0 } else { failures + 1 };
        // A player that does not answer once still plays: its lyrics stay
        if track.is_some() || failures > 1 {
            send(Event::Track(track.flatten()));
        }

        match requests.recv_timeout(LOOK_EVERY) {
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
            Ok(()) => {
                let is_playing = chosen.as_ref().is_some_and(|s| is_status(s, Status::Playing));
                send(Event::PlayPause(press(chosen, is_playing, &mut paused_by_us, Instant::now())));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

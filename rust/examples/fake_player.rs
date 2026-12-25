//! A player without sound, to try the program out: `fake_player <title> <artist> <length> <start> <seconds to run>`.
//! More songs may follow, each `<title> <length> <seconds to run>`; it prints when each of them begins.
//! Windows shows it like any other; it understands play / pause, and "next" as long as more songs follow. It never has a
//! "previous" button, like a video in a browser.

#[cfg(windows)]
fn main() -> windows::core::Result<()> {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};
    use windows::core::{factory, w, HSTRING};
    use windows::Foundation::{TimeSpan, TypedEventHandler};
    use windows::Media::*;
    use windows::Win32::System::WinRT::ISystemMediaTransportControlsInterop;
    use windows::Win32::UI::WindowsAndMessaging::*;

    let args: Vec<String> = std::env::args().skip(1).collect();
    let text = |i: usize, other: &str| HSTRING::from(args.get(i).map_or(other, |a| a));
    let number = |i: usize, other: f64| args.get(i).and_then(|a| a.parse().ok()).unwrap_or(other);
    let (start, run) = (number(3, 0.0), number(4, 30.0));
    let length = Arc::new(Mutex::new(number(2, 269.0)));
    let span = |seconds: f64| TimeSpan { duration: (seconds * 1e7) as i64 };

    // SAFETY: plain calls for a window of our own
    let controls: SystemMediaTransportControls = unsafe {
        let window = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!("fake player"), WS_POPUP, 0, 0, 0, 0, None, None, None, None)?;
        factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()?.GetForWindow(window)?
    };
    controls.SetIsEnabled(true)?;
    controls.SetIsPlayEnabled(true)?;
    controls.SetIsPauseEnabled(true)?;
    let show = controls.DisplayUpdater()?;
    show.SetType(MediaPlaybackType::Music)?;
    show.MusicProperties()?.SetTitle(&text(0, "晴天"))?;
    show.MusicProperties()?.SetArtist(&text(1, "周杰倫"))?;
    show.Update()?;

    // (position, when that was, is playing)
    let state = Arc::new(Mutex::new((start, Instant::now(), true)));
    let known = length.clone();
    let tell = move |controls: &SystemMediaTransportControls, state: (f64, Instant, bool)| -> windows::core::Result<()> {
        let position = state.0 + if state.2 { state.1.elapsed().as_secs_f64() } else { 0.0 };
        let line = SystemMediaTransportControlsTimelineProperties::new()?;
        let length = *known.lock().unwrap();
        line.SetStartTime(span(0.0))?;
        line.SetMinSeekTime(span(0.0))?;
        line.SetMaxSeekTime(span(length))?;
        line.SetEndTime(span(length))?;
        line.SetPosition(span(position))?;
        controls.UpdateTimelineProperties(&line)?;
        controls.SetPlaybackStatus(if state.2 { MediaPlaybackStatus::Playing } else { MediaPlaybackStatus::Paused })
    };
    let tell = Arc::new(tell);
    let (shared, answer) = (state.clone(), tell.clone());
    let is_skipped = Arc::new(AtomicBool::new(false));
    let skip = is_skipped.clone();
    controls.ButtonPressed(&TypedEventHandler::new(move |controls: windows::core::Ref<SystemMediaTransportControls>, pressed: windows::core::Ref<SystemMediaTransportControlsButtonPressedEventArgs>| {
        if pressed.ok()?.Button()? == SystemMediaTransportControlsButton::Next {
            println!("next");
            skip.store(true, Ordering::Relaxed);
            return Ok(());
        }
        let mut s = shared.lock().unwrap();
        *s = (s.0 + if s.2 { s.1.elapsed().as_secs_f64() } else { 0.0 }, Instant::now(), !s.2);
        println!("{}", if s.2 { "play" } else { "pause" });
        answer(controls.ok()?, *s)
    }))?;
    let mut told = None::<Instant>;
    let (mut end, mut next) = (Instant::now() + Duration::from_secs_f64(run), 5);
    let now = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis();
    println!("{} {}", now(), args.first().map_or("晴天", |a| a));
    loop {
        controls.SetIsNextEnabled(args.len() >= next + 3)?;
        if is_skipped.swap(false, Ordering::Relaxed) || Instant::now() >= end {
            if args.len() < next + 3 {
                break;
            }
            println!("{} {}", now(), args[next]);
            show.MusicProperties()?.SetTitle(&text(next, ""))?;
            show.Update()?;
            std::thread::sleep(Duration::from_millis(150)); // like a browser: the length comes later
            *length.lock().unwrap() = number(next + 1, 200.0);
            *state.lock().unwrap() = (0.0, Instant::now(), true);
            (end, told, next) = (Instant::now() + Duration::from_secs_f64(number(next + 2, 10.0)), None, next + 3);
        }
        if told.is_none_or(|t| t.elapsed() > Duration::from_secs(4)) {
            told = Some(Instant::now());
            tell(&controls, *state.lock().unwrap())?;
        }
        let mut message = MSG::default();
        // SAFETY: the usual message loop
        while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            unsafe { DispatchMessageW(&message) };
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

#[cfg(not(windows))]
fn main() {}

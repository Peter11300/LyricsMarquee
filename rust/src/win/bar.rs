//! The window of the lyrics bar.

use super::letters::{Dib, Letters};
use super::{read, shell, with, Program};
use crate::app::{Action, App};
use crate::geometry::{resize_from_edge, Edge, Rect};
use crate::overlay::{Next, Overlay, Zone};
use crate::settings::Position;
use crate::util::now_ms;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use windows::core::{w, Result, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("LyricsMarqueeBar");
const WM_FRAME: u32 = WM_APP + 1;
const FRAME_TIMER: usize = 1;
const SHORTEST_FRAME: Duration = Duration::from_millis(12); // screens with 144 pictures a second do not need all of them

/// Sends one message with the next picture of the screen, each time it is asked to.
struct Pacer(Arc<(Mutex<bool>, Condvar)>);

impl Pacer {
    fn new(window: HWND) -> Self {
        let wanted = Arc::new((Mutex::new(false), Condvar::new()));
        let shared = wanted.clone();
        let window = window.0 as isize;
        std::thread::spawn(move || {
            let mut last = Instant::now();
            loop {
                let (lock, signal) = &*shared;
                let mut is_wanted = signal.wait_while(lock.lock().unwrap_or_else(|e| e.into_inner()), |w| !*w).unwrap_or_else(|e| e.into_inner());
                *is_wanted = false;
                drop(is_wanted);
                loop {
                    let start = Instant::now();
                    // SAFETY: only waits
                    let waited = unsafe { DwmFlush() };
                    let left = SHORTEST_FRAME.saturating_sub(last.elapsed());
                    if left.is_zero() {
                        break;
                    }
                    // While the screen is off it may come back at once
                    if waited.is_err() || start.elapsed() < Duration::from_millis(1) {
                        std::thread::sleep(left.min(Duration::from_millis(1)));
                    }
                }
                last = Instant::now();
                // SAFETY: a message to a window that is gone does nothing
                let _ = unsafe { PostMessageW(Some(HWND(window as *mut _)), WM_FRAME, WPARAM(0), LPARAM(0)) };
            }
        });
        Self(wanted)
    }
    fn next_picture(&self) {
        *self.0 .0.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.0 .1.notify_one();
    }
}

pub struct Bar {
    window: HWND,
    content: Overlay,
    surface: Option<Dib>,
    pacer: Pacer,
    /// In pixels
    rect: Rect,
    scale: f64,
    is_visible: bool,
    is_clickable: bool,
    /// Where it was when the user took it in the hand; until it is let go it must not be put anywhere else.
    dragged_from: Option<Rect>,
    /// With the way from the mouse to the edge, so the bar does not jump when a handle is taken, and its width then.
    pulled: Option<(Edge, f64, f64)>,
}

fn extended_style(is_clickable: bool) -> WINDOW_EX_STYLE {
    let always = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
    if is_clickable { always } else { always | WS_EX_TRANSPARENT }
}

#[cfg(test)]
thread_local! {
    /// For a test: the next picture goes wrong.
    pub static BREAK_DOWN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

impl Bar {
    #[cfg(test)]
    pub fn is_seen(&self) -> bool {
        // SAFETY: plain call for our own window
        self.is_visible && unsafe { IsWindowVisible(self.window) }.as_bool()
    }

    pub fn new() -> Result<Self> {
        super::register_class(CLASS, handle, CS_DBLCLKS)?;
        // SAFETY: the class was registered above
        let window = unsafe { CreateWindowExW(extended_style(false), CLASS, w!("LyricsMarquee"), WS_POPUP, 0, 0, 1, 1, None, None, None, None)? };
        let mut content = Overlay::default();
        content.is_calm = shell::wants_no_animations();
        Ok(Self {
            window, content,
            surface: None,
            pacer: Pacer::new(window),
            rect: Rect::default(),
            scale: 1.0,
            is_visible: false,
            is_clickable: false,
            dragged_from: None,
            pulled: None,
        })
    }

    pub fn set_calm(&mut self, is_calm: bool) {
        self.content.is_calm = is_calm;
    }

    /// Windows may have lost it: the next one is sent as a whole.
    pub fn forget_picture(&mut self) {
        self.content.forget_picture();
    }

    /// Something went wrong while it was drawn, perhaps before it was on the screen.
    pub fn start_over(&mut self) {
        self.content.start_over();
        // SAFETY: plain call for our own window
        self.is_visible &= unsafe { IsWindowVisible(self.window) }.as_bool();
    }

    pub fn notice(&mut self, text: String) {
        self.content.notice(text, now_ms());
    }

    fn move_to(&mut self, rect: Rect, scale: f64) {
        self.scale = scale;
        // Windows may have moved it as well, when a screen came or went
        if self.rect != rect || self.own_rect() != rect {
            self.rect = rect;
            // SAFETY: plain call for our own window
            let _ = unsafe { SetWindowPos(self.window, Some(HWND_TOPMOST), rect.x as i32, rect.y as i32, rect.width as i32, rect.height as i32, SWP_NOACTIVATE) };
            self.forget_picture();
        }
        self.content.resize(rect.width as usize, rect.height as usize, scale);
    }

    /// Something changed: look at everything again.
    pub fn update(&mut self, app: &App, letters: &mut Letters) {
        if self.dragged_from.is_none() && self.pulled.is_none() {
            let (rect, scale) = shell::screens().place_bar(&app.settings.shape(), app.settings.place());
            self.move_to(rect, scale);
        }
        self.content.update(app);
        // SAFETY: plain calls for our own window
        unsafe {
            if self.is_clickable != app.is_unlocked() {
                self.is_clickable = app.is_unlocked();
                SetWindowLongPtrW(self.window, GWL_EXSTYLE, extended_style(self.is_clickable).0 as isize);
            }
            if self.is_visible != app.is_shown() {
                self.is_visible = app.is_shown();
                if self.is_visible {
                    self.draw(letters); // first, or the old picture is seen for a moment
                    let _ = SetWindowPos(self.window, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
                } else {
                    let _ = ShowWindow(self.window, SW_HIDE);
                    let _ = KillTimer(Some(self.window), FRAME_TIMER);
                    self.surface = None;
                }
            }
        }
        if self.is_visible {
            self.draw(letters);
        }
    }

    pub fn draw(&mut self, letters: &mut Letters) {
        if !self.is_visible {
            return;
        }
        #[cfg(test)]
        assert!(!BREAK_DOWN.get(), "on purpose");
        let (width, height) = (self.rect.width as usize, self.rect.height as usize);
        let is_new = self.surface.as_ref().is_none_or(|s| (s.width, s.height) != (width, height));
        if is_new {
            self.surface = Dib::new(width, height).ok();
            self.content.forget_picture();
        }
        if let Some(surface) = &mut self.surface {
            for changed in self.content.frame(surface.pixels(), now_ms(), letters) {
                let size = SIZE { cx: width as i32, cy: height as i32 };
                let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
                let dirty = RECT { left: changed.x0 as i32, top: changed.y0 as i32, right: changed.x1 as i32, bottom: changed.y1 as i32 };
                let from = POINT::default();
                let info = UPDATELAYEREDWINDOWINFO {
                    cbSize: size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
                    psize: &size, hdcSrc: surface.dc(), pptSrc: &from, pblend: &blend, dwFlags: ULW_ALPHA,
                    // Only this part is copied: a whole screen thirty times a second is a lot of memory
                    prcDirty: &dirty,
                    ..Default::default()
                };
                // SAFETY: the picture is as large as `size`, and everything `info` points to lives until the call returns
                if !unsafe { UpdateLayeredWindowIndirect(self.window, &info) }.as_bool() {
                    self.content.forget_picture(); // the next one is sent as a whole
                }
            }
        }
        match self.content.next() {
            Next::Frame => self.pacer.next_picture(),
            // SAFETY: plain call for our own window
            Next::After(ms) => unsafe {
                SetTimer(Some(self.window), FRAME_TIMER, ms as u32, None);
            },
        }
    }

    fn own_rect(&self) -> Rect {
        let mut r = RECT::default();
        // SAFETY: plain call for our own window
        let _ = unsafe { GetWindowRect(self.window, &mut r) };
        Rect { x: r.left as f64, y: r.top as f64, width: (r.right - r.left) as f64, height: (r.bottom - r.top) as f64 }
    }

    /// `x` of the screen, in pixels.
    fn pull(&mut self, x: f64, keep_centered: bool, letters: &mut Letters) {
        let Some((edge, grip, _)) = self.pulled else { return };
        let s = self.scale;
        let unit = |v: f64| v / s;
        let area = shell::screens().around(self.rect).work.width / s;
        let bounds = Rect { x: unit(self.rect.x), y: unit(self.rect.y), width: unit(self.rect.width), height: unit(self.rect.height) };
        let (left, width) = resize_from_edge(bounds, edge, unit(x + grip), keep_centered, area);
        self.move_to(Rect { x: (left * s).round(), width: (width * s).round(), ..self.rect }, s);
        self.draw(letters);
    }
}

fn finish_pull(p: &mut Program, is_automatic: bool) {
    let was_pulled = p.bar.pulled.take().is_some_and(|(.., width)| width != p.bar.rect.width);
    if !was_pulled && !is_automatic {
        return; // only a click
    }
    let (x, y) = shell::screens().corner(p.bar.rect);
    let width = (p.bar.rect.width / p.bar.scale).round();
    p.app.resized((!is_automatic).then_some(width), x, y);
}

unsafe extern "system" fn handle(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let point = || ((l.0 & 0xffff) as i16 as f64, (l.0 >> 16 & 0xffff) as i16 as f64);
    let zone_here = || {
        let mut at = POINT::default();
        // SAFETY: plain call
        let _ = unsafe { GetCursorPos(&mut at) };
        read(|p| p.bar.content.zone(at.x as f64 - p.bar.rect.x, at.y as f64 - p.bar.rect.y)).unwrap_or(Zone::Bar)
    };
    let zone_clicked = || {
        let (x, y) = point();
        read(|p| p.bar.content.zone(x, y)).unwrap_or(Zone::Bar)
    };
    match message {
        WM_FRAME | WM_TIMER => super::draw_bar(),
        WM_NCHITTEST => {
            let (x, y) = point();
            let zone = read(|p| p.bar.content.zone(x - p.bar.rect.x, y - p.bar.rect.y)).unwrap_or(Zone::Bar);
            return LRESULT(if zone == Zone::Bar { HTCAPTION } else { HTCLIENT } as isize);
        }
        WM_SETCURSOR => {
            let cursor = match zone_here() {
                Zone::Bar => IDC_SIZEALL,
                Zone::Lock => IDC_HAND,
                Zone::Left | Zone::Right => IDC_SIZEWE,
            };
            // SAFETY: cursors of the system
            unsafe { SetCursor(LoadCursorW(None, cursor).ok()) };
            return LRESULT(1);
        }
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_ENTERSIZEMOVE => with(|p| p.bar.dragged_from = Some(p.bar.rect)),
        WM_EXITSIZEMOVE => with(|p| {
            let Some(from) = p.bar.dragged_from.take() else { return };
            let rect = p.bar.own_rect();
            if (rect.x, rect.y) != (from.x, from.y) {
                p.bar.rect = Rect { x: rect.x, y: rect.y, ..p.bar.rect };
                let (x, y) = shell::screens().corner(p.bar.rect);
                p.app.moved(x, y);
            }
        }),
        WM_MOVE => with_rect_from_system(),
        WM_LBUTTONDOWN => match zone_clicked() {
            Zone::Lock => with(|p| p.act(Action::ToggleDrag)),
            zone @ (Zone::Left | Zone::Right) => {
                // SAFETY: plain call for our own window
                unsafe { SetCapture(window) };
                let x = point().0;
                with(move |p| p.bar.pulled = Some(if zone == Zone::Left { (Edge::Left, -x, p.bar.rect.width) } else { (Edge::Right, p.bar.rect.width - x, p.bar.rect.width) }));
            }
            Zone::Bar => {}
        },
        WM_MOUSEMOVE => {
            let x = point().0;
            with(move |p| {
                if p.bar.pulled.is_some() {
                    let is_centered = p.app.settings.position != Position::Custom;
                    let x = x + p.bar.rect.x;
                    p.bar.pull(x, is_centered, &mut p.letters);
                }
            });
        }
        WM_LBUTTONUP | WM_CAPTURECHANGED => {
            with(|p| finish_pull(p, false));
            if message == WM_LBUTTONUP {
                // SAFETY: plain call
                let _ = unsafe { ReleaseCapture() };
            }
        }
        WM_LBUTTONDBLCLK if matches!(zone_clicked(), Zone::Left | Zone::Right) => with(|p| finish_pull(p, true)),
        // The sizes are ours alone
        WM_DPICHANGED => {}
        // SAFETY: passes on what was received
        _ => return unsafe { DefWindowProcW(window, message, w, l) },
    }
    LRESULT(0)
}

/// While Windows moves the bar, so the zones are found where it is.
fn with_rect_from_system() {
    super::quietly(|p| {
        if p.bar.dragged_from.is_some() {
            let rect = p.bar.own_rect();
            p.bar.rect = Rect { x: rect.x, y: rect.y, ..p.bar.rect };
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The messages Windows sends while the mouse moves the window.
    #[test]
    fn a_dragged_bar_stays_where_it_was_let_go_and_the_place_is_kept() {
        let dir = crate::user_file::tests::TempDir::new();
        super::super::tests::with_program(&dir.0, || {
            with(|p| p.act(Action::ToggleDrag));
            let window = read(|p| p.bar.window).unwrap();
            let (before, _) = read(|p| (p.bar.own_rect(), p.app.is_shown())).unwrap();
            // SAFETY: plain calls for our own window
            unsafe {
                SendMessageW(window, WM_ENTERSIZEMOVE, None, None);
                SetWindowPos(window, None, before.x as i32 - 120, before.y as i32 - 200, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE).unwrap();
                SendMessageW(window, WM_EXITSIZEMOVE, None, None);
            }
            let after = read(|p| p.bar.own_rect()).unwrap();
            assert_eq!((after.x, after.y), (before.x - 120.0, before.y - 200.0));
            assert_eq!(read(|p| p.app.settings.position), Some(Position::Custom));
        });
    }

    #[test]
    fn taking_a_handle_in_the_hand_changes_nothing_yet() {
        let dir = crate::user_file::tests::TempDir::new();
        super::super::tests::with_program(&dir.0, || {
            with(|p| {
                p.act(Action::ToggleDrag);
                p.bar.is_visible = true; // without showing it on the screen of somebody
                p.bar.draw(&mut p.letters);
            });
            let (window, before) = read(|p| (p.bar.window, p.bar.rect)).unwrap();
            let at = |x: f64| Some(LPARAM(((before.height / 2.0) as isize) << 16 | x as isize));
            for (x, step) in [(9.0, 30.0), (before.width - 9.0, -30.0)] {
                // SAFETY: messages to our own window
                unsafe {
                    SendMessageW(window, WM_LBUTTONDOWN, None, at(x));
                    SendMessageW(window, WM_MOUSEMOVE, None, at(x));
                    assert_eq!(read(|p| p.bar.rect), Some(before), "{x}");
                    SendMessageW(window, WM_MOUSEMOVE, None, at(x + step));
                    let width = read(|p| p.bar.rect.width).unwrap();
                    assert!((width - (before.width - 60.0)).abs() <= 2.0, "{x}: {} -> {width}", before.width);
                    with(move |p| {
                        p.bar.pulled = None;
                        p.bar.move_to(before, p.bar.scale);
                    });
                }
            }
        });
    }

    #[test]
    fn a_click_on_a_handle_leaves_the_automatic_width() {
        let dir = crate::user_file::tests::TempDir::new();
        super::super::tests::with_program(&dir.0, || {
            with(|p| p.act(Action::ToggleDrag));
            let (window, before) = read(|p| (p.bar.window, p.bar.rect)).unwrap();
            let at = |x: f64| Some(LPARAM(((before.height / 2.0) as isize) << 16 | x as isize));
            // SAFETY: messages to our own window
            let press = |way: f64| unsafe {
                SendMessageW(window, WM_LBUTTONDOWN, None, at(9.0));
                SendMessageW(window, WM_MOUSEMOVE, None, at(9.0 + way));
                SendMessageW(window, WM_LBUTTONUP, None, at(9.0));
                read(|p| p.app.settings.custom_width).unwrap()
            };
            assert_eq!(press(0.0), None);
            assert!(press(30.0).is_some_and(|width| width < before.width));
        });
    }

    #[test]
    fn a_bar_that_windows_moved_is_put_back() {
        let dir = crate::user_file::tests::TempDir::new();
        super::super::tests::with_program(&dir.0, || {
            with(|_| {});
            let (window, before) = read(|p| (p.bar.window, p.bar.own_rect())).unwrap();
            // SAFETY: plain call for our own window
            unsafe { SetWindowPos(window, None, 0, 0, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE) }.unwrap();
            with(|_| {});
            assert_eq!(read(|p| p.bar.own_rect()), Some(before));
        });
    }
}

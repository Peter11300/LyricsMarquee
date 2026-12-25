//! The settings window: gives the content of [`crate::panel`] a place, a mouse and a keyboard.

use super::letters::{Dib, Letters};
use super::reader::{self, Reader};
use super::{read, shell, with, Program};
use crate::app::App;
use crate::appearance::{sanitize_font, Rgb};
use crate::geometry::Rect;
use crate::paint::Canvas;
use crate::panel::{Msg, News, Panel, Request, Slider, WIDTH};
use crate::shortcuts::{Held, Keys};
use windows::core::{w, Result, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::{BeginPaint, BitBlt, EndPaint, InvalidateRect, PAINTSTRUCT, SRCCOPY};
use windows::Win32::UI::Controls::Dialogs::{ChooseColorW, CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW};
use windows::Win32::UI::Controls::{GetComboBoxInfo, SetScrollInfo, COMBOBOXINFO, SetWindowTheme, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetSystemMetricsForDpi};
use windows::Win32::UI::Input::Ime::{ImmAssociateContext, HIMC};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("LyricsMarqueeSettings");
const STYLE: WINDOW_STYLE = WINDOW_STYLE(WS_CAPTION.0 | WS_SYSMENU.0 | WS_MINIMIZEBOX.0 | WS_CLIPCHILDREN.0);
const WM_PICK_COLOR: u32 = WM_APP + 1;
const WM_PICK_FONT: u32 = WM_APP + 2;
const WM_FONT_CLOSED: u32 = WM_APP + 5;
const WM_PAINT_AGAIN: u32 = WM_APP + 6;
const SAVE_TIMER: usize = 1;
const KEYS_TIMER: usize = 2;
/// Shorter than anybody holds down a key.
const LOOK_AT_KEYS_MS: u32 = 20;
const SAVE_DELAY_MS: u32 = 120; // a slider changes many times a second; the sample follows at once, saving waits
const LINE: f64 = 48.0;

pub struct SettingsWindow {
    pub window: HWND,
    panel: Panel,
    reader: Reader,
    surface: Option<Dib>,
    title: String,
    scroll: f64,
    /// Of the visible part, in pixels
    view: (f64, f64),
    fonts: Option<HWND>,
    has_focus: bool,
    looks_at_keys: bool,
    /// The last ones that were brought into sight
    news: Option<News>,
}

/// So that the title bar fits to the dark content.
pub fn darken(window: HWND) {
    let on = windows::core::BOOL(1);
    // SAFETY: gives one BOOL; older versions of Windows only return an error
    let _ = unsafe { DwmSetWindowAttribute(window, DWMWA_USE_IMMERSIVE_DARK_MODE, (&raw const on).cast(), 4) };
}

/// Shows a window that may be behind others or minimized.
pub fn bring_to_front(window: HWND) {
    // SAFETY: plain calls for our own window
    unsafe {
        let _ = ShowWindow(window, if IsIconic(window).as_bool() { SW_RESTORE } else { SW_SHOW });
        let _ = SetForegroundWindow(window);
    }
}

impl SettingsWindow {
    pub fn new(is_first_run: bool) -> Result<Self> {
        super::register_class(CLASS, handle, WNDCLASS_STYLES(0))?;
        let scale = shell::screens().0[0].scale;
        // SAFETY: the class was registered above
        let window = unsafe {
            let window = CreateWindowExW(WINDOW_EX_STYLE(0), CLASS, w!("LyricsMarquee"), STYLE | WS_VSCROLL, 0, 0, 0, 0, None, None, None, None)?;
            let _ = SetWindowTheme(window, w!("DarkMode_Explorer"), None);
            // Nothing is written here, and an input method would keep keys for itself that are to become a shortcut. The
            // other windows have their own as before.
            ImmAssociateContext(window, HIMC::default());
            window
        };
        darken(window);
        Ok(Self { window, reader: Reader::new(window), panel: Panel::new(is_first_run, scale), surface: None, title: String::new(), scroll: 0.0, view: (0.0, 0.0), fonts: None, has_focus: false, looks_at_keys: false, news: None })
    }

    /// While a shortcut is chosen.
    pub fn takes_all_keys(&mut self) -> bool {
        let takes_them = self.panel.takes_all_keys(self.has_focus);
        let is_waiting = self.panel.recording.is_some();
        if self.looks_at_keys != is_waiting {
            self.looks_at_keys = is_waiting;
            // SAFETY: plain calls for our own window
            unsafe {
                if is_waiting {
                    SetTimer(Some(self.window), KEYS_TIMER, LOOK_AT_KEYS_MS, None);
                } else {
                    let _ = KillTimer(Some(self.window), KEYS_TIMER);
                }
            }
        }
        takes_them
    }

    /// Something changed: look at everything again.
    pub fn update(&mut self, app: &App, letters: &mut Letters) {
        let title = app.t("controlCenterTitle");
        if self.title != title {
            // SAFETY: the string lives until the call returns
            let _ = unsafe { SetWindowTextW(self.window, &HSTRING::from(&title)) };
            self.title = title;
        }
        if self.panel.update(app, letters) {
            self.fit();
            let news = self.panel.news();
            let before = std::mem::replace(&mut self.news, news.map(|(which, _)| which));
            if let Some((_, rect)) = news.filter(|(which, _)| before != Some(*which)) {
                self.reveal(rect);
            }
            self.repaint();
        }
    }

    fn repaint(&mut self) {
        self.reader.update(&self.panel, self.scroll, &self.title);
        // SAFETY: plain call for our own window
        let _ = unsafe { InvalidateRect(Some(self.window), None, false) };
    }

    /// As high as the content, but never higher than the screen.
    fn fit(&mut self) {
        let k = self.panel.scale;
        let dpi = (96.0 * k) as u32;
        let is_new = self.view == (0.0, 0.0);
        let rect = own_rect(self.window);
        let screens = shell::screens();
        let work = if is_new { screens.0[0].work } else { screens.around(rect).work };
        // SAFETY: plain calls for our own window
        unsafe {
            let mut frame = RECT::default();
            let _ = AdjustWindowRectExForDpi(&mut frame, STYLE, false, WINDOW_EX_STYLE(0), dpi);
            let (frame_w, frame_h) = ((frame.right - frame.left) as f64, (frame.bottom - frame.top) as f64);
            let height = self.panel.height.min(work.height - 60.0 * k - frame_h).round();
            let bar = if self.panel.height > height { GetSystemMetricsForDpi(SM_CXVSCROLL, dpi) as f64 } else { 0.0 };
            let (outer_w, outer_h) = ((WIDTH * k).round() + bar + frame_w, height + frame_h);
            let (x, y) = if is_new {
                (work.x + (work.width - outer_w) / 2.0, work.y + (work.height - outer_h) / 2.0)
            } else {
                (rect.x, rect.y.min(work.bottom() - outer_h).max(work.y))
            };
            self.view = ((WIDTH * k).round(), height);
            self.scroll = self.scroll.clamp(0.0, (self.panel.height - height).max(0.0));
            self.show_scroll();
            let _ = SetWindowPos(self.window, None, x.round() as i32, y.round() as i32, outer_w as i32, outer_h as i32, SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }

    fn show_scroll(&self) {
        let info = SCROLLINFO {
            cbSize: size_of::<SCROLLINFO>() as u32,
            fMask: SIF_PAGE | SIF_RANGE | SIF_POS,
            nMax: self.panel.height as i32 - 1,
            nPage: self.view.1 as u32,
            nPos: self.scroll as i32,
            ..Default::default()
        };
        // SAFETY: the structure is as large as it says
        unsafe { SetScrollInfo(self.window, SB_VERT, &info, true) };
    }

    fn scroll_to(&mut self, top: f64) {
        let top = top.clamp(0.0, (self.panel.height - self.view.1).max(0.0)).round();
        if top != self.scroll {
            self.scroll = top;
            self.show_scroll();
            self.repaint();
        }
    }

    /// The focus went somewhere: it has to be seen.
    fn show_focus(&mut self) {
        if let Some(rect) = self.panel.focus.as_ref().and_then(|f| self.panel.find(f)).map(|e| e.rect) {
            self.reveal(rect);
        }
        self.repaint();
    }

    fn reveal(&mut self, rect: Rect) {
        let gap = 24.0 * self.panel.scale;
        let (top, bottom) = (rect.y - gap, rect.bottom() + gap);
        let scroll = if top < self.scroll { top } else { self.scroll.max(bottom - self.view.1) };
        self.scroll_to(scroll);
    }

    fn draw(&mut self, letters: &mut Letters) {
        let (width, height) = (self.view.0 as usize, self.view.1 as usize);
        if self.surface.as_ref().is_none_or(|s| (s.width, s.height) != (width, height)) {
            self.surface = Dib::new(width, height).ok();
        }
        if let Some(surface) = &mut self.surface {
            self.panel.draw(&mut Canvas { width, height, pixels: surface.pixels() }, self.scroll, letters);
        }
    }

    fn msg_at(&self, x: f64, y: f64) -> Option<Msg> {
        self.panel.at(x, y + self.scroll)?.msg.clone()
    }

    /// What was changed only here is written after a moment.
    fn save_soon(&self) {
        if self.panel.draft.is_some() {
            // SAFETY: plain call for our own window
            unsafe { SetTimer(Some(self.window), SAVE_TIMER, SAVE_DELAY_MS, None) };
        }
    }

    fn close_fonts(&mut self) {
        if let Some(list) = self.fonts.take() {
            // SAFETY: our own window
            unsafe {
                let _ = DestroyWindow(list);
                let _ = SetFocus(Some(self.window));
            }
        }
    }
}

fn own_rect(window: HWND) -> Rect {
    let mut r = RECT::default();
    // SAFETY: plain call for our own window
    let _ = unsafe { GetWindowRect(window, &mut r) };
    Rect { x: r.left as f64, y: r.top as f64, width: (r.right - r.left) as f64, height: (r.bottom - r.top) as f64 }
}

/// Runs `task` when the window is still there.
fn here(task: impl FnOnce(&mut SettingsWindow, &App) + 'static) {
    with(move |p| {
        if let Some(s) = &mut p.settings {
            task(s, &p.app);
        }
    });
}

fn press(p: &mut Program, msg: &Msg) {
    let Some(s) = &mut p.settings else { return };
    let request = s.panel.press(msg, &p.app);
    s.save_soon();
    let post = |message, value: usize| {
        // SAFETY: a message to our own window; it is handled when nothing is borrowed any more
        let _ = unsafe { PostMessageW(Some(s.window), message, WPARAM(value), LPARAM(0)) };
    };
    match request {
        Request::Act(action) => p.act(action),
        Request::PickColor(i) => post(WM_PICK_COLOR, i),
        Request::PickFont => post(WM_PICK_FONT, 0),
        Request::Keys(command, keys) => {
            if let Some(action) = s.panel.choose_keys(&p.app, command, Ok(keys), |keys| p.hotkeys.check(keys)) {
                p.act(action);
            }
        }
        Request::Close => post(WM_CLOSE, 0),
        Request::Nothing => {}
    }
}

fn slide(s: &mut SettingsWindow, app: &App, slider: Slider, x: f64) {
    if let Some(rect) = s.panel.find(&Msg::Slide(slider)).map(|e| e.rect) {
        let knob = 7.0 * s.panel.scale;
        s.panel.slide(app, slider, (x - rect.x - knob) / (rect.width - 2.0 * knob));
        s.save_soon();
    }
}

/// Waits for the user, so nothing may be borrowed meanwhile.
fn pick_color(window: HWND, index: usize) {
    let current = read(|p| {
        let draft = p.settings.as_ref().and_then(|s| s.panel.draft.as_ref().map(|(look, _)| look.colors()));
        draft.unwrap_or_else(|| p.app.settings.appearance.colors())
    });
    let Some(current) = current else { return };
    let to_ref = |c: Rgb| COLORREF(u32::from_le_bytes([c.0, c.1, c.2, 0]));
    let mut own = [COLORREF(0x00ff_ffff); 16];
    own.iter_mut().zip(current).for_each(|(o, c)| *o = to_ref(c));
    let mut dialog = CHOOSECOLORW {
        lStructSize: size_of::<CHOOSECOLORW>() as u32,
        hwndOwner: window,
        rgbResult: to_ref(current[index]),
        lpCustColors: own.as_mut_ptr(),
        Flags: CC_FULLOPEN | CC_RGBINIT,
        ..Default::default()
    };
    // SAFETY: the structure and its 16 colours live until the call returns
    if unsafe { ChooseColorW(&mut dialog) }.as_bool() {
        let [r, g, b, _] = dialog.rgbResult.0.to_le_bytes();
        here(move |s, app| {
            s.panel.set_color(app, index, Rgb(r, g, b));
            s.save_soon();
        });
    }
}

/// A list of Windows itself in the place of the button: it scrolls, and typing finds a name.
fn open_fonts(p: &mut Program) {
    let Some(s) = &mut p.settings else { return };
    let Some(rect) = s.panel.find(&Msg::PickFont).map(|e| e.rect) else { return };
    s.close_fonts();
    let k = s.panel.scale;
    let current = &p.app.settings.appearance.font_family;
    // Names the settings would alter could not be applied, so they are not offered
    let names: Vec<String> = p.letters.families().into_iter().filter(|name| sanitize_font(name) == *name).collect();
    let system = p.app.t("apFontSystem");
    let width = (260.0 * k) as i32;
    // SAFETY: a child of our own window; the strings live until each call returns
    unsafe {
        let style = WS_CHILD | WS_VISIBLE | WS_VSCROLL | WINDOW_STYLE(CBS_DROPDOWNLIST as u32 | CBS_HASSTRINGS as u32);
        let Ok(list) = CreateWindowExW(WINDOW_EX_STYLE(0), w!("COMBOBOX"), None, style, (rect.right() as i32) - width, (rect.y - s.scroll) as i32, width, (320.0 * k) as i32, Some(s.window), None, None, None) else { return };
        let _ = SetWindowTheme(list, w!("DarkMode_CFD"), None);
        let mut parts = COMBOBOXINFO { cbSize: size_of::<COMBOBOXINFO>() as u32, ..Default::default() };
        if GetComboBoxInfo(list, &mut parts).is_ok() {
            let _ = SetWindowTheme(parts.hwndList, w!("DarkMode_Explorer"), None);
        }
        SendMessageW(list, WM_SETFONT, Some(WPARAM(shell::ui_font(k).0 as usize)), Some(LPARAM(1)));
        for name in std::iter::once(&system).chain(&names) {
            let name = HSTRING::from(name);
            SendMessageW(list, CB_ADDSTRING, None, Some(LPARAM(name.as_ptr() as isize)));
        }
        let chosen = names.iter().position(|n| n == current).map_or(0, |i| i + 1);
        SendMessageW(list, CB_SETCURSEL, Some(WPARAM(chosen)), None);
        s.fonts = Some(list);
        let _ = SetFocus(Some(list));
        SendMessageW(list, CB_SHOWDROPDOWN, Some(WPARAM(1)), None);
    }
}

fn font_was_chosen(list: HWND) {
    // SAFETY: the buffer is as long as the list says
    let name = unsafe {
        let index = SendMessageW(list, CB_GETCURSEL, None, None).0;
        let len = SendMessageW(list, CB_GETLBTEXTLEN, Some(WPARAM(index as usize)), None).0;
        if index < 0 || len < 0 {
            return;
        }
        let mut buffer = vec![0u16; len as usize + 1];
        SendMessageW(list, CB_GETLBTEXT, Some(WPARAM(index as usize)), Some(LPARAM(PWSTR(buffer.as_mut_ptr()).0 as isize)));
        if index == 0 { String::new() } else { String::from_utf16_lossy(&buffer[..len as usize]) }
    };
    here(move |s, app| {
        s.panel.set_font(app, name);
        s.save_soon();
    });
}

/// The key of a message about it, also when an input method has taken it.
fn code_of(w: WPARAM, l: LPARAM) -> VIRTUAL_KEY {
    match VIRTUAL_KEY(w.0 as u16) {
        // SAFETY: plain call
        VK_PROCESSKEY => VIRTUAL_KEY(unsafe { MapVirtualKeyW((l.0 >> 16 & 0xff) as u32, MAPVK_VSC_TO_VK) } as u16),
        code => code,
    }
}

/// True when a key that goes down is for a shortcut that is being chosen, and nothing else may be done with it.
fn shortcut_key(w: WPARAM, l: LPARAM) -> bool {
    // SAFETY: plain calls
    let is_down = |keys: &[VIRTUAL_KEY]| keys.iter().any(|key| unsafe { GetKeyState(key.0.into()) } < 0);
    let held = Held { control: is_down(&[VK_CONTROL]), alt: is_down(&[VK_MENU]), shift: is_down(&[VK_SHIFT]), command: is_down(&[VK_LWIN, VK_RWIN]) };
    let (code, is_repeat) = (code_of(w, l), l.0 >> 30 & 1 == 1);
    if !read(|p| p.settings.as_ref().is_some_and(|s| s.panel.wants_key(code.0, held, is_repeat))).unwrap_or(false) {
        return false;
    }
    if ![VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN].contains(&code) {
        with(move |p| {
            let Some(s) = &mut p.settings else { return };
            if let Some(action) = s.panel.key_down(&p.app, code.0, held, is_repeat, |keys: Keys| p.hotkeys.check(keys)) {
                p.act(action);
            }
        });
    }
    true
}

/// Whether the key is down now, whichever program gets to know of it.
fn is_down(key: u16) -> bool {
    #[cfg(test)]
    if let Some(is) = tests::KEYBOARD.with_borrow(|keys| keys.as_ref().map(|keys| keys.contains(&key))) {
        return is;
    }
    // SAFETY: plain call
    unsafe { GetAsyncKeyState(key.into()) < 0 }
}

/// See [`Panel::see_keys`].
fn look_at_keys(is_leaving: bool) {
    let mut has_news = false;
    super::quietly(|p| {
        let Some(s) = p.settings.as_mut().filter(|s| s.panel.recording.is_some()) else { return };
        let held = Held { control: is_down(VK_CONTROL.0), alt: is_down(VK_MENU.0), shift: is_down(VK_SHIFT.0), command: is_down(VK_LWIN.0) || is_down(VK_RWIN.0) };
        has_news = s.panel.see_keys(Keys::down(held, is_down), is_leaving, |keys| p.hotkeys.check(keys));
    });
    if has_news {
        with(|_| {}); // shows it
    }
}

fn is_choosing_shortcut() -> bool {
    read(|p| p.settings.as_ref().is_some_and(|s| s.panel.recording.is_some() || s.panel.are_keys_down)).unwrap_or(false)
}

fn key(code: VIRTUAL_KEY) {
    // SAFETY: plain call
    let is_back = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
    with(move |p| {
        let Some(s) = &mut p.settings else { return };
        let page = s.view.1 - LINE * s.panel.scale;
        let line = LINE * s.panel.scale;
        let slider = match &s.panel.focus {
            Some(Msg::Slide(slider)) if s.panel.shows_focus => Some(*slider),
            _ => None,
        };
        match (code, slider) {
            (VK_TAB, _) => {
                s.panel.move_focus(if is_back { -1 } else { 1 });
                s.show_focus();
            }
            (VK_LEFT | VK_DOWN, Some(slider)) => s.panel.step(&p.app, slider, -1.0),
            (VK_RIGHT | VK_UP, Some(slider)) => s.panel.step(&p.app, slider, 1.0),
            (VK_UP, _) => s.scroll_to(s.scroll - line),
            (VK_DOWN, _) => s.scroll_to(s.scroll + line),
            (VK_PRIOR, _) => s.scroll_to(s.scroll - page),
            (VK_NEXT, _) => s.scroll_to(s.scroll + page),
            (VK_HOME, _) => s.scroll_to(0.0),
            (VK_END, _) => s.scroll_to(f64::MAX),
            (VK_SPACE | VK_RETURN, _) => {
                // Only when it can still be used: it may have been switched off since it got the focus
                let msg = s.panel.focus.clone().filter(|m| s.panel.find(m).is_some_and(|e| e.is_enabled));
                if let Some(msg) = msg {
                    s.panel.shows_focus = true;
                    press(p, &msg);
                }
                return;
            }
            _ => return,
        }
        s.save_soon();
    });
}

fn paint_window(window: HWND) {
    let mut info = PAINTSTRUCT::default();
    // SAFETY: between BeginPaint and EndPaint, with the picture that belongs to the window
    unsafe {
        let dc = BeginPaint(window, &mut info);
        let mut is_done = false;
        super::quietly(|p| {
            if let Some(s) = &mut p.settings {
                s.draw(&mut p.letters);
                if let Some(surface) = &s.surface {
                    let _ = BitBlt(dc, 0, 0, surface.width as i32, surface.height as i32, Some(surface.dc()), 0, 0, SRCCOPY);
                }
            }
            is_done = true;
        });
        let _ = EndPaint(window, &info);
        if !is_done {
            let _ = PostMessageW(Some(window), WM_PAINT_AGAIN, WPARAM(0), LPARAM(0));
        }
    }
}

unsafe extern "system" fn handle(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let (x, y) = ((l.0 & 0xffff) as i16 as f64, (l.0 >> 16 & 0xffff) as i16 as f64);
    match message {
        WM_PAINT => paint_window(window),
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT_AGAIN => here(|s, _| s.repaint()),
        WM_MOUSEMOVE => {
            let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: window, dwHoverTime: 0 };
            // SAFETY: the structure is as large as it says
            let _ = unsafe { TrackMouseEvent(&mut track) };
            // Most movements change nothing, and `with` would look at everything again
            let what = read(|p| p.settings.as_ref().map(|s| (s.msg_at(x, y), s.panel.pressed.clone(), s.panel.hover.clone()))).flatten();
            match what {
                Some((_, Some(Msg::Slide(slider)), _)) => here(move |s, app| slide(s, app, slider, x)),
                Some((now, _, before)) if now != before => super::quietly(|p| {
                    if let Some(s) = &mut p.settings {
                        s.panel.hover = now;
                        s.repaint();
                    }
                }),
                _ => {}
            }
        }
        WM_MOUSELEAVE => here(|s, _| {
            s.panel.hover = None;
            s.repaint();
        }),
        WM_SETCURSOR if l.0 as u32 & 0xffff == HTCLIENT => {
            let is_over = read(|p| p.settings.as_ref().is_some_and(|s| s.panel.hover.is_some())).unwrap_or(false);
            // SAFETY: cursors of the system
            unsafe { SetCursor(LoadCursorW(None, if is_over { IDC_HAND } else { IDC_ARROW }).ok()) };
            return LRESULT(1);
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            // SAFETY: plain calls for our own window
            unsafe {
                SetCapture(window);
                let _ = SetFocus(Some(window));
            }
            here(move |s, app| {
                s.panel.pressed = s.msg_at(x, y);
                s.panel.hover = s.panel.pressed.clone();
                s.panel.shows_focus = false;
                if s.panel.pressed.is_some() {
                    s.panel.focus = s.panel.pressed.clone();
                }
                if let Some(Msg::Slide(slider)) = s.panel.pressed {
                    slide(s, app, slider, x);
                }
                s.repaint();
            });
        }
        WM_LBUTTONUP => {
            with(move |p| {
                let Some(s) = &mut p.settings else { return };
                let pressed = s.panel.pressed.take();
                // Let go somewhere else: the user thought better of it
                if let Some(msg) = pressed.filter(|m| s.msg_at(x, y).as_ref() == Some(m)) {
                    press(p, &msg);
                }
            });
            // SAFETY: plain call
            let _ = unsafe { ReleaseCapture() };
        }
        WM_CAPTURECHANGED => here(|s, _| {
            s.panel.pressed = None;
            s.repaint();
        }),
        WM_MOUSEWHEEL => {
            let turned = (w.0 >> 16 & 0xffff) as i16 as f64 / 120.0;
            here(move |s, _| s.scroll_to(s.scroll - turned * 2.0 * LINE * s.panel.scale));
        }
        WM_VSCROLL => {
            let mut info = SCROLLINFO { cbSize: size_of::<SCROLLINFO>() as u32, fMask: SIF_TRACKPOS, ..Default::default() };
            // SAFETY: the structure is as large as it says
            let _ = unsafe { GetScrollInfo(window, SB_VERT, &mut info) };
            let command = SCROLLBAR_COMMAND((w.0 & 0xffff) as i32);
            here(move |s, _| {
                let line = LINE * s.panel.scale;
                s.scroll_to(match command {
                    SB_LINEUP => s.scroll - line,
                    SB_LINEDOWN => s.scroll + line,
                    SB_PAGEUP => s.scroll - s.view.1 + line,
                    SB_PAGEDOWN => s.scroll + s.view.1 - line,
                    SB_THUMBTRACK => info.nTrackPos as f64,
                    _ => return,
                });
            });
        }
        // Also those with Alt, which Windows would look for in a menu
        WM_KEYDOWN | WM_SYSKEYDOWN if shortcut_key(w, l) => {}
        WM_KEYUP | WM_SYSKEYUP if is_choosing_shortcut() => here(|s, _| s.panel.are_keys_down = false),
        WM_SYSCHAR if is_choosing_shortcut() => {}
        WM_KEYDOWN => key(VIRTUAL_KEY(w.0 as u16)),
        WM_TIMER if w.0 == KEYS_TIMER => look_at_keys(false),
        WM_TIMER => with(|p| {
            let Some(s) = &mut p.settings else { return };
            // SAFETY: plain call for our own window
            let _ = unsafe { KillTimer(Some(s.window), SAVE_TIMER) };
            if let Some(action) = s.panel.take_draft() {
                p.act(action);
            }
        }),
        WM_PICK_COLOR => pick_color(window, w.0),
        WM_PICK_FONT => with(open_fonts),
        WM_COMMAND => {
            let list = HWND(l.0 as *mut _);
            match (w.0 >> 16) as u32 & 0xffff {
                CBN_SELENDOK => font_was_chosen(list),
                // SAFETY: the list is still in the middle of its own work, so it is destroyed later
                CBN_CLOSEUP | CBN_KILLFOCUS => unsafe {
                    let _ = PostMessageW(Some(window), WM_FONT_CLOSED, WPARAM(0), LPARAM(0));
                },
                _ => {}
            }
        }
        WM_SETFOCUS | WM_KILLFOCUS => {
            if message == WM_KILLFOCUS {
                look_at_keys(true); // they may have opened the window of the program they belong to
            }
            here(move |s, _| {
                s.has_focus = message == WM_SETFOCUS;
                s.reader.window_has_focus(s.has_focus);
            });
        }
        WM_GETOBJECT => {
            let mut answer = None;
            super::quietly(|p| answer = p.settings.as_mut().and_then(|s| s.reader.object(w, l, &s.panel, s.scroll, &s.title)));
            // SAFETY: passes on what was received
            return answer.map_or_else(|| unsafe { DefWindowProcW(window, message, w, l) }, reader::Later::answer);
        }
        reader::WM_READER => with(move |p| {
            let Some(s) = &mut p.settings else { return };
            match reader::request(&s.panel, w, l) {
                Some(reader::Request::Press(msg)) => press(p, &msg),
                Some(reader::Request::Focus(msg)) => {
                    s.panel.focus = Some(msg);
                    s.panel.shows_focus = true;
                    s.show_focus();
                }
                Some(reader::Request::Value(Msg::Slide(slider), value)) => {
                    s.panel.slide(&p.app, slider, value);
                    s.save_soon();
                }
                _ => {}
            }
        }),
        WM_FONT_CLOSED => here(|s, _| s.close_fonts()),
        WM_CTLCOLORLISTBOX | WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC => return shell::dark_control(message, w),
        WM_DPICHANGED => {
            // SAFETY: Windows gives a rectangle with this message
            let place = unsafe { *(l.0 as *const RECT) };
            // SAFETY: plain call for our own window
            let _ = unsafe { SetWindowPos(window, None, place.left, place.top, place.right - place.left, place.bottom - place.top, SWP_NOZORDER | SWP_NOACTIVATE) };
            let scale = (w.0 & 0xffff) as f64 / 96.0;
            here(move |s, _| {
                s.close_fonts();
                s.scroll *= scale / s.panel.scale;
                s.panel.scale = scale; // `update` finds everything in another place now
            });
        }
        WM_DESTROY => with(|p| {
            if let Some(action) = p.settings.take().and_then(|mut s| s.panel.take_draft()) {
                p.act(action);
            }
        }),
        // SAFETY: passes on what was received
        _ => return unsafe { DefWindowProcW(window, message, w, l) },
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::super::{hotkeys::tests::my_turn, tests::with_program, PROGRAM};
    use super::*;
    use crate::app::{Action, Change};
    use crate::shortcuts::{tests::others, Command, Shortcuts};

    /// Goes the way of real messages, but only this window gets them: nobody's keyboard is touched, nothing is shown.
    struct Bench(HWND);

    thread_local! {
        /// What is held down on the keyboard on the desk. `None`: the real one.
        pub static KEYBOARD: std::cell::RefCell<Option<Vec<u16>>> = const { std::cell::RefCell::new(None) };
    }

    impl Bench {
        fn new() -> Self {
            with(|p| {
                // Those of a program that may be running are left alone
                p.app.settings.shortcuts = Shortcuts::NONE;
                p.app.act(Action::Set(Change::Shortcut(Command::Next, Some(others(1)))), 0.0);
                p.settings = Some(SettingsWindow::new(false).unwrap());
            });
            KEYBOARD.set(Some(vec![]));
            let bench = Self(read(|p| p.settings.as_ref().unwrap().window).unwrap());
            bench.send(WM_SETFOCUS, VIRTUAL_KEY(0), 0);
            bench
        }
        fn send(&self, message: u32, key: VIRTUAL_KEY, l: isize) {
            // SAFETY: a message to our own window, on its thread
            unsafe { SendMessageW(self.0, message, Some(WPARAM(key.0 as usize)), Some(LPARAM(l))) };
        }
        fn hold(&self, keys: &[VIRTUAL_KEY]) {
            let mut state = [0u8; 256];
            keys.iter().for_each(|key| state[key.0 as usize] = 0x80);
            // SAFETY: what this thread takes for the state of the keyboard, not that of anybody else
            unsafe { SetKeyboardState(&state) }.unwrap();
        }
        fn press(&self, msg: Msg) {
            with(move |p| press(p, &msg));
        }
        fn keys(&self) -> Option<Keys> {
            read(|p| p.app.settings.shortcuts.get(Command::Next)).unwrap()
        }
        /// Whether Windows would tell us of these keys: then nobody else can have them.
        fn is_heard(&self, keys: Keys) -> bool {
            read(|p| p.hotkeys.check(keys)).unwrap().is_some()
        }
        /// Another program gets these keys, and nobody tells this window.
        fn hold_unseen(&self, keys: &[VIRTUAL_KEY]) {
            KEYBOARD.set(Some(keys.iter().map(|key| key.0).collect()));
        }
        fn look(&self) {
            self.send(WM_TIMER, VIRTUAL_KEY(KEYS_TIMER as u16), 0);
        }
        fn says(&self, key: &str) -> bool {
            let news = |p: &Program| p.app.tr(key, &[("shortcut", &others(0).label())]);
            read(|p| p.settings.as_ref().unwrap().panel.elements.iter().any(|e| e.name.trim_end_matches('\u{200b}') == news(p))).unwrap()
        }
        fn is_waiting(&self) -> bool {
            is_choosing_shortcut()
        }
    }

    const REPEAT: isize = 1 << 30;

    #[test]
    fn new_keys_are_pressed_in_the_window_and_heard_when_they_are_let_go() {
        let _turn = my_turn();
        let dir = crate::user_file::tests::TempDir::new();
        with_program(&dir.0, || {
            let b = Bench::new();
            let (old, new) = (others(1), others(2));
            assert!(b.is_heard(old));
            b.press(Msg::Record(Command::Next));
            assert!(b.is_waiting() && !b.is_heard(old), "it would be taken away from the window");
            let (news, top, height) = read(|p| p.settings.as_ref().map(|s| (s.panel.news().unwrap().1, s.scroll, s.view.1))).flatten().unwrap();
            assert!(news.y >= top && news.bottom() <= top + height, "what to do is told out of sight");

            b.hold(&[VK_CONTROL]);
            b.send(WM_KEYDOWN, VK_CONTROL, 0);
            b.hold(&[VK_CONTROL, VK_SHIFT]);
            b.send(WM_KEYDOWN, VK_SHIFT, 0);
            b.hold(&[VK_CONTROL, VK_SHIFT, VK_MENU]);
            b.send(WM_SYSKEYDOWN, VK_MENU, 0);
            assert_eq!((b.is_waiting(), b.keys()), (true, Some(old)));
            // An input method has taken the key; the place on the keyboard is still told
            // SAFETY: plain call
            let place = unsafe { MapVirtualKeyW(new.code().into(), MAPVK_VK_TO_VSC) } as isize;
            b.send(WM_KEYDOWN, VK_PROCESSKEY, place << 16);
            assert_eq!(b.keys(), Some(new));
            assert!(!b.is_heard(new) && !b.is_heard(old), "still held down");
            b.send(WM_KEYDOWN, VIRTUAL_KEY(new.code()), REPEAT);
            assert!(!b.is_heard(new));
            b.send(WM_KEYUP, VIRTUAL_KEY(new.code()), 0);
            assert!(b.is_heard(new) && !b.is_heard(old) && !b.is_waiting());
            assert!(read(|p| p.app.shortcuts_ok).unwrap()[Command::Next as usize]);

            // Without Ctrl it is another message, the one that opens menus
            b.press(Msg::Record(Command::Next));
            b.hold(&[VK_MENU, VK_SHIFT]);
            b.send(WM_SYSKEYDOWN, VK_F9, 0);
            assert_eq!(b.keys().map(Keys::label).as_deref(), Some("Alt+Shift+F9"));
            b.send(WM_SYSKEYUP, VK_F9, 0);
            assert!(!b.is_waiting() && b.is_heard(b.keys().unwrap()));
        });
    }

    #[test]
    fn whatever_ends_the_choice_brings_the_shortcuts_back() {
        let _turn = my_turn();
        let dir = crate::user_file::tests::TempDir::new();
        with_program(&dir.0, || {
            let ends: [(&str, fn(&Bench)); 4] = [
                ("Esc", |b| b.send(WM_KEYDOWN, VK_ESCAPE, 0)),
                ("Tab", |b| b.send(WM_KEYDOWN, VK_TAB, 0)),
                ("another window", |b| b.send(WM_KILLFOCUS, VIRTUAL_KEY(0), 0)),
                // SAFETY: our own window
                ("closing the window", |b| unsafe { DestroyWindow(b.0) }.unwrap()),
            ];
            let b = Bench::new();
            b.hold(&[]);
            for (what, end) in ends {
                b.send(WM_SETFOCUS, VIRTUAL_KEY(0), 0);
                b.press(Msg::Record(Command::Next));
                assert!(b.is_waiting() && !b.is_heard(others(1)), "{what}");
                end(&b);
                assert!(!b.is_waiting() && b.is_heard(others(1)), "{what}");
                assert_eq!(b.keys(), Some(others(1)), "{what}");
            }
            assert!(PROGRAM.with_borrow(|p| p.as_ref().unwrap().settings.is_none()));
        });
    }

    #[test]
    fn keys_another_program_has_leave_the_old_ones_working() {
        let _turn = my_turn();
        let dir = crate::user_file::tests::TempDir::new();
        with_program(&dir.0, || {
            let b = Bench::new();
            // SAFETY: plain calls; another window stands in for another program
            let other = unsafe {
                let other = CreateWindowExW(WS_EX_TOOLWINDOW, w!("STATIC"), None, WS_POPUP, 0, 0, 0, 0, None, None, None, None).unwrap();
                RegisterHotKey(Some(other), 1, MOD_CONTROL | MOD_ALT | MOD_SHIFT, others(0).code().into()).unwrap();
                other
            };
            let theirs = [VK_CONTROL, VK_SHIFT, VK_MENU, VIRTUAL_KEY(others(0).code())];
            b.press(Msg::Record(Command::Next));
            // Windows tells only the other program of its keys
            b.hold_unseen(&theirs[..3]);
            b.look();
            b.look();
            b.hold_unseen(&theirs);
            b.look();
            assert!(!b.says("shortcutTakenNow"), "a message may be on its way");
            b.look();
            assert!(b.says("shortcutTakenNow") && b.is_waiting() && b.keys() == Some(others(1)));
            // Free ones are only taken when this window is told
            b.hold_unseen(&[VK_CONTROL, VK_SHIFT, VK_MENU, VIRTUAL_KEY(others(2).code())]);
            (0..3).for_each(|_| b.look());
            assert_eq!((b.is_waiting(), b.keys()), (true, Some(others(1))));
            b.hold_unseen(&[]);
            b.hold(&[]);
            b.send(WM_KEYDOWN, VK_ESCAPE, 0);
            assert!(b.is_heard(others(1)) && !b.says("shortcutTakenNow"));

            // The other program comes to the front at once
            b.press(Msg::Record(Command::Next));
            b.look();
            b.hold_unseen(&theirs);
            b.send(WM_KILLFOCUS, VIRTUAL_KEY(0), 0);
            assert!(!b.is_waiting() && b.is_heard(others(1)));
            assert!(b.says("shortcutTakenNow"), "read by whoever comes back");
            // It is brought into sight once, and then the user may look at something else, whatever moves meanwhile
            let scroll = || read(|p| p.settings.as_ref().unwrap().scroll).unwrap();
            assert!(scroll() > 0.0);
            here(|s, _| s.scroll_to(0.0));
            with(|p| p.app.shortcuts_ok[Command::Next as usize] = false); // a warning above, so everything moves down
            assert_eq!(scroll(), 0.0);
            // SAFETY: plain call
            unsafe { DestroyWindow(other) }.unwrap();
        });
    }
}

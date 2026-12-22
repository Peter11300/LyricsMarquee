//! The window to look for a song by hand. Its fields and buttons are those of Windows, so every way to enter Chinese works.

use super::settings_window::{bring_to_front, darken};
use super::{letters::Letters, read, shell, with, Program};
use crate::app::{App, LyricsStatus};
use crate::appearance::Rgb;
use crate::geometry::Rect;
use crate::paint::{paint, Canvas, Paint};
use crate::text::{Fit, Font, Shaper};
use windows::core::{w, Result, BSTR, HSTRING, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{BeginPaint, BitBlt, EndPaint, InvalidateRect, SetTextColor, HDC, PAINTSTRUCT, SRCCOPY};
use windows::Win32::UI::Accessibility::{NotificationKind_ActionCompleted, NotificationProcessing_MostRecent, UiaClientsAreListening, UiaHostProviderFromHwnd, UiaRaiseNotificationEvent};
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, EM_LIMITTEXT, EM_SETCUEBANNER, EM_SETSEL, ODS_DISABLED, ODS_FOCUS, ODS_SELECTED};
use windows::Win32::UI::HiDpi::AdjustWindowRectExForDpi;
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetFocus, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("LyricsMarqueeSearch");
const STYLE: WINDOW_STYLE = WINDOW_STYLE(WS_CAPTION.0 | WS_SYSMENU.0 | WS_CLIPCHILDREN.0);
const WIDTH: f64 = 424.0;
const CLOSE_TIMER: usize = 1;
const CLOSE_AFTER_MS: u32 = 1600; // long enough to read the message
const BUTTON_CLOSE: i32 = 2; // IDCANCEL: also what Esc presses
const BUTTON_SEARCH: i32 = 1; // IDOK: also what Enter presses
const LONGEST: usize = 200;

const BACK: Rgb = shell::DARK;
const ACCENT: Rgb = Rgb(0x6e, 0xe7, 0xb7);
const WHITE: Rgb = Rgb(255, 255, 255);

pub struct SearchWindow {
    pub window: HWND,
    scale: f64,
    heading: HWND,
    intro: HWND,
    labels: [HWND; 2],
    fields: [HWND; 2],
    buttons: [HWND; 2],
    status: HWND,
    is_error: bool,
    /// The search was started here, and its end was not seen yet.
    is_waiting: bool,
    /// The song that is playing was put into the fields, or it was too late for that.
    is_filled: bool,
    lang: &'static str,
}

fn set_text(window: HWND, text: &str) {
    // SAFETY: the string lives until the call returns
    let _ = unsafe { SetWindowTextW(window, &HSTRING::from(text)) };
}

fn text_of(window: HWND) -> String {
    let mut buffer = [0u16; LONGEST + 1];
    // SAFETY: the length goes along with the buffer
    let len = unsafe { GetWindowTextW(window, &mut buffer) };
    String::from_utf16_lossy(&buffer[..len.max(0) as usize]).trim().to_string()
}

impl SearchWindow {
    pub fn new(app: &App, letters: &mut Letters) -> Result<Self> {
        super::register_class(CLASS, handle, WNDCLASS_STYLES(0))?;
        let scale = shell::screens().0[0].scale;
        // SAFETY: the classes exist, and all children belong to the window made first
        unsafe {
            let window = CreateWindowExW(WS_EX_TOPMOST, CLASS, None, STYLE, 0, 0, 0, 0, None, None, None, None)?;
            let child = |class: PCWSTR, style: u32, id: i32| CreateWindowExW(WINDOW_EX_STYLE(0), class, None, WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style), 0, 0, 0, 0, Some(window), Some(HMENU(id as *mut _)), None, None);
            let text = |class| child(class, 0, -1);
            let field = || child(w!("EDIT"), WS_TABSTOP.0 | ES_AUTOHSCROLL as u32, -1);
            let button = |id| child(w!("BUTTON"), WS_TABSTOP.0 | BS_OWNERDRAW as u32, id);
            // A label right before its field is what screen readers read out for it
            let (heading, intro) = (text(w!("STATIC"))?, text(w!("STATIC"))?);
            let (title_label, title) = (text(w!("STATIC"))?, field()?);
            let (artist_label, artist) = (text(w!("STATIC"))?, field()?);
            let buttons = [button(BUTTON_CLOSE)?, button(BUTTON_SEARCH)?];
            let status = text(w!("STATIC"))?;
            darken(window);
            let mut new = Self { window, scale, heading, intro, labels: [title_label, artist_label], fields: [title, artist], buttons, status, is_error: false, is_waiting: false, is_filled: false, lang: "" };
            for field in new.fields {
                SendMessageW(field, EM_LIMITTEXT, Some(WPARAM(LONGEST)), None);
            }
            new.update(app, letters);
            let _ = SetFocus(Some(title));
            SendMessageW(title, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
            bring_to_front(window);
            Ok(new)
        }
    }

    /// Field with its frame, in pixels.
    fn frame(&self, field: HWND) -> Rect {
        let mut r = RECT::default();
        let mut zero = windows::Win32::Foundation::POINT::default();
        // SAFETY: plain calls for our own windows
        unsafe {
            let _ = GetWindowRect(field, &mut r);
            let _ = windows::Win32::Graphics::Gdi::ClientToScreen(self.window, &mut zero);
        }
        let (px, py) = (10.0 * self.scale, 8.0 * self.scale);
        Rect { x: (r.left - zero.x) as f64 - px, y: (r.top - zero.y) as f64 - py, width: (r.right - r.left) as f64 + 2.0 * px, height: (r.bottom - r.top) as f64 + 2.0 * py }
    }

    fn arrange(&mut self, app: &App, letters: &mut Letters) {
        let k = self.scale;
        let unit = |v: f64| (v * k).round();
        let (left, width) = (unit(22.0), unit(WIDTH - 44.0));
        let (small, large) = (shell::ui_font(k), shell::ui_font_bold(k));
        let height_of = |letters: &mut Letters, text: &str, size: f64| {
            // A little more than needed: GDI breaks the lines at other places than DirectWrite
            letters.size(text, &font(size * k, 400), Fit::Wrapped(width * 0.94)).1.ceil() + unit(4.0)
        };
        let place = |window: HWND, x: f64, y: f64, w: f64, h: f64, font: windows::Win32::Graphics::Gdi::HFONT| {
            // SAFETY: plain calls for our own windows; the fonts live as long as the program
            unsafe {
                SendMessageW(window, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
                let _ = SetWindowPos(window, None, x as i32, y as i32, w as i32, h as i32, SWP_NOZORDER | SWP_NOACTIVATE);
            }
        };
        let mut y = unit(16.0);
        place(self.heading, left, y, width, unit(26.0), large);
        y += unit(28.0);
        let h = height_of(letters, &app.t("searchIntro"), 12.0);
        place(self.intro, left, y, width, h, small);
        y += h + unit(8.0);
        for i in 0..2 {
            place(self.labels[i], left, y, width, unit(20.0), small);
            y += unit(22.0);
            place(self.fields[i], left + unit(10.0), y + unit(8.0), width - unit(20.0), unit(20.0), small);
            y += unit(36.0 + 12.0);
        }
        let mut right = left + width;
        for (i, key) in [(1, "searchSubmit"), (0, "searchClose")] {
            let w = letters.size(&app.t(key), &font(13.0 * k, 600), Fit::Line).0.ceil() + unit(28.0);
            right -= w;
            place(self.buttons[i], right, y, w, unit(34.0), small);
            right -= unit(8.0);
        }
        y += unit(34.0 + 8.0);
        let h = ["searchFound", "searchNotFound", "searchError"].map(|key| height_of(letters, &app.t(key), 12.0)).into_iter().fold(0.0, f64::max);
        place(self.status, left, y, width, h, small);
        y += h + unit(10.0);

        // SAFETY: plain calls for our own window
        unsafe {
            let mut frame = RECT { right: unit(WIDTH) as i32, bottom: y as i32, ..Default::default() };
            let _ = AdjustWindowRectExForDpi(&mut frame, STYLE, false, WS_EX_TOPMOST, (96.0 * k) as u32);
            let (w, h) = (frame.right - frame.left, frame.bottom - frame.top);
            let work = shell::screens().0[0].work;
            let is_new = !IsWindowVisible(self.window).as_bool();
            let flags = SWP_NOZORDER | SWP_NOACTIVATE | if is_new { SET_WINDOW_POS_FLAGS(0) } else { SWP_NOMOVE };
            let _ = SetWindowPos(self.window, None, (work.x + (work.width - w as f64) / 2.0) as i32, (work.y + (work.height - h as f64) / 2.0) as i32, w, h, flags);
            let _ = InvalidateRect(Some(self.window), None, true);
        }
    }

    fn say(&mut self, app: &App, key: &str, is_error: bool) {
        self.is_error = is_error;
        let text = app.t(key);
        set_text(self.status, &text);
        // SAFETY: plain calls for our own window
        unsafe {
            let _ = InvalidateRect(Some(self.status), None, true);
            // Said by screen readers; the keyboard is somewhere else
            if UiaClientsAreListening().as_bool() {
                let _ = UiaHostProviderFromHwnd(self.status).and_then(|p| UiaRaiseNotificationEvent(&p, NotificationKind_ActionCompleted, NotificationProcessing_MostRecent, &BSTR::from(text), &BSTR::from("search")));
            }
        }
    }

    pub fn update(&mut self, app: &App, letters: &mut Letters) {
        if self.lang != app.lang() {
            self.lang = app.lang();
            let texts = [(self.window, "searchWindowTitle"), (self.heading, "searchHeading"), (self.intro, "searchIntro"), (self.labels[0], "searchTitleLabel"), (self.labels[1], "searchArtistLabel"), (self.buttons[0], "searchClose"), (self.buttons[1], "searchSubmit")];
            for (window, key) in texts {
                set_text(window, &app.t(key));
            }
            for (field, key) in self.fields.into_iter().zip(["searchTitlePh", "searchArtistPh"]) {
                let text = HSTRING::from(app.t(key));
                // SAFETY: the field makes a copy
                unsafe { SendMessageW(field, EM_SETCUEBANNER, Some(WPARAM(1)), Some(LPARAM(text.as_ptr() as isize))) };
            }
            self.arrange(app, letters);
        }
        // Start from the song that is playing, so a wrong guess only needs a correction
        if let Some(track) = app.shown_track().filter(|_| !self.is_filled) {
            self.is_filled = true;
            if self.fields.iter().all(|f| text_of(*f).is_empty()) {
                set_text(self.fields[0], &track.title);
                set_text(self.fields[1], &track.artist);
                // SAFETY: plain call for our own window
                unsafe { SendMessageW(self.fields[0], EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1))) };
            }
        }
        if !self.is_waiting {
            return;
        }
        let (key, is_error) = match app.status() {
            LyricsStatus::Searching => return,
            LyricsStatus::Synced | LyricsStatus::Plain => ("searchFound", false),
            LyricsStatus::Instrumental => ("searchInstrumental", false),
            _ if app.lookup_failed() => ("searchError", true),
            _ => ("searchNotFound", true),
        };
        self.is_waiting = false;
        self.say(app, key, is_error);
        self.enable_search(true);
        // SAFETY: plain call for our own window
        unsafe {
            if key == "searchFound" {
                SetTimer(Some(self.window), CLOSE_TIMER, CLOSE_AFTER_MS, None);
            }
        }
    }

    fn enable_search(&self, on: bool) {
        // SAFETY: plain calls for our own window
        unsafe {
            let _ = EnableWindow(self.buttons[1], on);
            // Windows asked for the picture at once, when the program was not free to draw, and does not ask again
            let _ = InvalidateRect(Some(self.buttons[1]), None, false);
        }
    }

    /// Returns the picture of a button.
    fn draw_button(&self, item: &DRAWITEMSTRUCT, letters: &mut Letters) {
        let (width, height) = ((item.rcItem.right - item.rcItem.left) as usize, (item.rcItem.bottom - item.rcItem.top) as usize);
        let Ok(mut picture) = super::letters::Dib::new(width, height) else { return };
        let k = self.scale;
        let is_main = item.CtlID == BUTTON_SEARCH as u32;
        let has = |state: windows::Win32::UI::Controls::ODS_FLAGS| item.itemState.0 & state.0 != 0;
        let strength = if has(ODS_DISABLED) { 0.55 } else if has(ODS_SELECTED) { 0.8 } else { 1.0 };
        let all = Rect { x: 0.0, y: 0.0, width: width as f64, height: height as f64 };
        let shaped = letters.shape(&text_of(item.hwndItem), &font(13.0 * k, 600), Fit::Line, &[]);
        let mut canvas = Canvas { width, height, pixels: picture.pixels() };
        let stage = canvas.whole();
        canvas.round_rect(all, 0.0, paint(BACK, 1.0), &stage);
        let (fill, color): (Paint, Paint) = if is_main { (paint(ACCENT, strength), paint(Rgb(0x05, 0x2e, 0x16), 1.0)) } else { (paint(WHITE, 0.10 * strength), paint(Rgb(0xe2, 0xe8, 0xf0), 1.0)) };
        canvas.round_rect(all, 8.0 * k, fill, &stage);
        if has(ODS_FOCUS) {
            canvas.frame(all, 8.0 * k, 2.0 * k, paint(if is_main { WHITE } else { ACCENT }, 1.0), &stage);
        }
        canvas.mask(&shaped.letters, ((width as f64 - shaped.width) / 2.0).round(), ((height as f64 - shaped.height) / 2.0).round(), color, &stage);
        // SAFETY: Windows gives the place to draw with the message
        let _ = unsafe { BitBlt(item.hDC, item.rcItem.left, item.rcItem.top, width as i32, height as i32, Some(picture.dc()), 0, 0, SRCCOPY) };
    }

    fn paint(&self, dc: HDC) {
        let mut size = RECT::default();
        // SAFETY: plain call for our own window
        let _ = unsafe { GetClientRect(self.window, &mut size) };
        let (width, height) = (size.right as usize, size.bottom as usize);
        let Ok(mut picture) = super::letters::Dib::new(width, height) else { return };
        let mut canvas = Canvas { width: picture.width, height: picture.height, pixels: picture.pixels() };
        let stage = canvas.whole();
        canvas.round_rect(Rect { x: 0.0, y: 0.0, width: width as f64, height: height as f64 }, 0.0, paint(BACK, 1.0), &stage);
        // SAFETY: plain call
        let focus = unsafe { GetFocus() };
        for field in self.fields {
            let rect = self.frame(field);
            canvas.round_rect(rect, 8.0 * self.scale, paint(shell::DARK_FIELD, 1.0), &stage);
            let border = if field == focus { paint(ACCENT, 1.0) } else { paint(WHITE, 0.35) };
            canvas.frame(rect, 8.0 * self.scale, self.scale.round().max(1.0), border, &stage);
        }
        // SAFETY: the picture is as large as the window
        let _ = unsafe { BitBlt(dc, 0, 0, width as i32, height as i32, Some(picture.dc()), 0, 0, SRCCOPY) };
    }
}

fn font(size: f64, weight: u16) -> Font {
    Font { family: String::new(), size, weight, spacing: 0.0, line_height: 1.4 }
}

fn submit(p: &mut Program) {
    let Some(s) = &mut p.search else { return };
    if s.is_waiting {
        return;
    }
    let [title, artist] = s.fields.map(text_of);
    if !p.app.search_by_hand(&title, &artist, crate::util::now_ms()) {
        s.say(&p.app, "searchNeedTitle", true);
        return;
    }
    s.is_waiting = true;
    s.say(&p.app, "searchSearching", false);
    // SAFETY: plain calls for our own windows; a button that is switched off cannot keep the keyboard
    unsafe {
        let _ = KillTimer(Some(s.window), CLOSE_TIMER);
        let _ = SetFocus(Some(s.fields[0]));
    }
    s.enable_search(false);
}

unsafe extern "system" fn handle(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_PAINT => {
            let mut info = PAINTSTRUCT::default();
            // SAFETY: between BeginPaint and EndPaint
            unsafe {
                let dc = BeginPaint(window, &mut info);
                let _ = read(|p| {
                    if let Some(s) = &p.search {
                        s.paint(dc);
                    }
                });
                let _ = EndPaint(window, &info);
            }
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_DRAWITEM => super::quietly(|p| {
            if let Some(s) = &p.search {
                // SAFETY: Windows gives this structure with the message
                s.draw_button(unsafe { &*(l.0 as *const DRAWITEMSTRUCT) }, &mut p.letters);
            }
        }),
        WM_CTLCOLOREDIT => return shell::dark_control(message, w),
        WM_CTLCOLORSTATIC => {
            let brush = shell::dark_control(message, w);
            let what = HWND(l.0 as *mut _);
            let color = read(|p| {
                let s = p.search.as_ref()?;
                (what == s.status).then_some(if s.is_error { Rgb(0xfd, 0xba, 0x74) } else { ACCENT })
            });
            if let Some(Some(c)) = color {
                // SAFETY: Windows gives the place to draw with the message
                unsafe { SetTextColor(HDC(w.0 as *mut _), COLORREF(u32::from_le_bytes([c.0, c.1, c.2, 0]))) };
            }
            return brush;
        }
        WM_COMMAND => match ((w.0 & 0xffff) as i32, (w.0 >> 16) as u32 & 0xffff) {
            (BUTTON_SEARCH, BN_CLICKED) => with(submit),
            // SAFETY: our own window
            (BUTTON_CLOSE, BN_CLICKED) => unsafe {
                let _ = DestroyWindow(window);
            },
            // The frame around the field shows where the keyboard is
            // SAFETY: our own window
            (_, EN_SETFOCUS | EN_KILLFOCUS) => unsafe {
                let _ = InvalidateRect(Some(window), None, false);
            },
            _ => {}
        },
        // What Enter presses. Windows does not know it by itself for buttons that draw themselves.
        DM_GETDEFID => {
            // SAFETY: plain calls
            let is_close = unsafe { GetDlgCtrlID(GetFocus()) } == BUTTON_CLOSE;
            return LRESULT(((DC_HASDEFID as isize) << 16) | if is_close { BUTTON_CLOSE } else { BUTTON_SEARCH } as isize);
        }
        // Coming back from another window, the keyboard goes to the first field
        WM_SETFOCUS => {
            if let Some(Some(field)) = read(|p| p.search.as_ref().map(|s| s.fields[0])) {
                // SAFETY: our own window
                let _ = unsafe { SetFocus(Some(field)) };
            }
        }
        // SAFETY: our own window
        WM_TIMER => unsafe {
            let _ = DestroyWindow(window);
        },
        WM_DPICHANGED => with(move |p| {
            if let Some(s) = &mut p.search {
                s.scale = (w.0 & 0xffff) as f64 / 96.0;
                s.arrange(&p.app, &mut p.letters);
            }
        }),
        WM_DESTROY => with(|p| p.search = None),
        // SAFETY: passes on what was received
        _ => return unsafe { DefWindowProcW(window, message, w, l) },
    }
    LRESULT(0)
}

//! The window to choose other lyrics: another version, or a file. Its fields, buttons and list are those of Windows, so
//! every way to enter Chinese works, and so do the keyboard and screen readers.

use super::settings_window::{bring_to_front, darken};
use super::{letters::Letters, read, shell, with, Program};
use crate::app::{App, Fields, Row};
use crate::appearance::Rgb;
use crate::geometry::Rect;
use crate::paint::{paint, Canvas, Paint};
use crate::text::{Fit, Font, Shaper};
use std::os::windows::ffi::OsStringExt;
use windows::core::{w, Result, BSTR, HSTRING, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{BeginPaint, BitBlt, EndPaint, InvalidateRect, SetTextColor, HDC, PAINTSTRUCT, SRCCOPY};
use windows::Win32::UI::Accessibility::{NotificationKind_ActionCompleted, NotificationProcessing_MostRecent, UiaClientsAreListening, UiaHostProviderFromHwnd, UiaRaiseNotificationEvent};
use windows::Win32::UI::Controls::Dialogs::{GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_HIDEREADONLY, OFN_NOCHANGEDIR, OPENFILENAMEW};
use windows::Win32::UI::Controls::{SetWindowTheme, DRAWITEMSTRUCT, EM_LIMITTEXT, EM_SETCUEBANNER, EM_SETSEL, ODS_DISABLED, ODS_FOCUS, ODS_SELECTED, ODT_LISTBOX};
use windows::Win32::UI::HiDpi::AdjustWindowRectExForDpi;
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetFocus, SetFocus, VK_PROCESSKEY, VK_SPACE};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("LyricsMarqueeSearch");
const STYLE: WINDOW_STYLE = WINDOW_STYLE(WS_CAPTION.0 | WS_SYSMENU.0 | WS_CLIPCHILDREN.0);
const WIDTH: f64 = 424.0;
const BUTTON_CLOSE: i32 = 2; // IDCANCEL: also what Esc presses
const BUTTON_SEARCH: i32 = 1; // IDOK: also what Enter presses
const BUTTON_IMPORT: i32 = 3;
const LIST: i32 = 4;
const LONGEST: usize = 200;
const SS_NOPREFIX: i32 = 0x80; // a song may be called "A & B"
const SS_ENDELLIPSIS: i32 = 0x4000;
const ROW: f64 = 44.0;
const MOST_ROWS: f64 = 5.0;
const FEWEST_ROWS: f64 = 2.0; // on a small screen

const BACK: Rgb = shell::DARK;
const ACCENT: Rgb = Rgb(0x6e, 0xe7, 0xb7);
const WHITE: Rgb = Rgb(255, 255, 255);

pub struct SearchWindow {
    pub window: HWND,
    scale: f64,
    heading: HWND,
    intro: HWND,
    /// Which song the lyrics are for
    song: HWND,
    shown_song: String,
    labels: [HWND; 2],
    fields: [HWND; 2],
    filled: Fields,
    /// Close, search, import
    buttons: [HWND; 3],
    list_label: HWND,
    list: HWND,
    rows: Vec<Row>,
    status: HWND,
    is_error: bool,
    /// The numbers of what is shown already.
    revision: u64,
    said: u64,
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
            let child = |class: PCWSTR, style: i32, id: i32| CreateWindowExW(WINDOW_EX_STYLE(0), class, None, WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style as u32), 0, 0, 0, 0, Some(window), Some(HMENU(id as *mut _)), None, None);
            let stop = WS_TABSTOP.0 as i32;
            let text = |style: i32| child(w!("STATIC"), SS_NOPREFIX | style, -1);
            let field = || child(w!("EDIT"), stop | ES_AUTOHSCROLL, -1);
            let button = |id| child(w!("BUTTON"), stop | BS_OWNERDRAW, id);
            // A label right before its field is what screen readers read out for it; Tab goes the same way
            let (heading, intro, song) = (text(0)?, text(0)?, text(SS_ENDELLIPSIS)?);
            let (title_label, title) = (text(0)?, field()?);
            let (artist_label, artist) = (text(0)?, field()?);
            let (search, import) = (button(BUTTON_SEARCH)?, button(BUTTON_IMPORT)?);
            // With the texts, which it does not draw but tells to screen readers
            let list_style = LBS_NOTIFY | LBS_OWNERDRAWFIXED | LBS_HASSTRINGS | LBS_NOINTEGRALHEIGHT;
            let (list_label, list) = (text(0)?, child(w!("LISTBOX"), stop | WS_VSCROLL.0 as i32 | list_style, LIST)?);
            let status = text(0)?;
            let buttons = [button(BUTTON_CLOSE)?, search, import];
            darken(window);
            let _ = SetWindowTheme(list, w!("DarkMode_Explorer"), None);
            SetWindowSubclass(list, Some(handle_list), 1, 0).ok()?;
            let mut new = Self {
                window, scale, heading, intro, song, shown_song: String::new(), labels: [title_label, artist_label], fields: [title, artist], filled: Fields::default(), buttons,
                list_label, list, rows: vec![], status, is_error: false, revision: 0, said: app.picking_message().0, lang: "",
            };
            for field in new.fields {
                SendMessageW(field, EM_LIMITTEXT, Some(WPARAM(LONGEST)), None);
            }
            new.update(app, letters);
            let _ = SetFocus(Some(title));
            bring_to_front(window);
            Ok(new)
        }
    }

    /// The user has not typed anything for the song the window is about.
    pub fn is_untouched(&self) -> bool {
        self.filled.are_untouched(&self.fields.map(text_of))
    }

    /// Field or list with its frame, in pixels.
    fn frame(&self, field: HWND) -> Rect {
        let mut r = RECT::default();
        let mut zero = windows::Win32::Foundation::POINT::default();
        // SAFETY: plain calls for our own windows
        unsafe {
            let _ = GetWindowRect(field, &mut r);
            let _ = windows::Win32::Graphics::Gdi::ClientToScreen(self.window, &mut zero);
        }
        let (px, py) = if field == self.list { (4.0 * self.scale, 4.0 * self.scale) } else { (10.0 * self.scale, 8.0 * self.scale) };
        Rect { x: (r.left - zero.x) as f64 - px, y: (r.top - zero.y) as f64 - py, width: (r.right - r.left) as f64 + 2.0 * px, height: (r.bottom - r.top) as f64 + 2.0 * py }
    }

    fn arrange(&mut self, app: &App, letters: &mut Letters) {
        let k = self.scale;
        let unit = |v: f64| (v * k).round();
        let (left, width) = (unit(22.0), unit(WIDTH - 44.0));
        let (small, large) = (shell::ui_font(k), shell::ui_font_bold(k));
        let height_of = |letters: &mut Letters, text: &str, width: f64| {
            // A little more than needed: GDI breaks the lines at other places than DirectWrite
            letters.size(text, &font(12.0 * k, 400), Fit::Wrapped(width * 0.94)).1.ceil() + unit(4.0)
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
        let h = height_of(letters, &app.t("searchIntro"), width);
        place(self.intro, left, y, width, h, small);
        y += h + unit(6.0);
        place(self.song, left, y, width, unit(20.0), small);
        y += unit(20.0 + 10.0);
        for i in 0..2 {
            place(self.labels[i], left, y, width, unit(20.0), small);
            y += unit(22.0);
            place(self.fields[i], left + unit(10.0), y + unit(8.0), width - unit(20.0), unit(20.0), small);
            y += unit(36.0 + 10.0);
        }
        let [close, search, import] = ["searchClose", "searchSubmit", "btnImportLyrics"].map(|key| letters.size(&app.t(key), &font(13.0 * k, 600), Fit::Line).0.ceil() + unit(28.0));
        let high = unit(34.0);
        place(self.buttons[2], left, y, import, high, small);
        place(self.buttons[1], left + width - search, y, search, high, small);
        y += high + unit(12.0);
        place(self.list_label, left, y, width, unit(20.0), small);
        y += unit(22.0);

        // Below the list: what happened last, next to the button to close
        let beside = width - close - unit(12.0);
        let below = ["searchFound", "searchNotFound", "searchError", "pickUsedShifted", "pickNotSaved", "pickPreview", "importUnreadable", "importTooLarge"].map(|key| height_of(letters, &app.t(key), beside)).into_iter().fold(high, f64::max);
        let work = shell::screens().0[0].work;
        let mut around = RECT::default();
        // SAFETY: plain call for a window of ours
        let _ = unsafe { AdjustWindowRectExForDpi(&mut around, STYLE, false, WS_EX_TOPMOST, (96.0 * k) as u32) };
        let rest = y + unit(8.0 + 10.0 + 14.0) + below + (around.bottom - around.top) as f64;
        let rows = ((work.height - rest) / unit(ROW)).floor().clamp(FEWEST_ROWS, MOST_ROWS);
        // SAFETY: plain call for our own window
        unsafe { SendMessageW(self.list, LB_SETITEMHEIGHT, None, Some(LPARAM(unit(ROW) as isize))) };
        place(self.list, left + unit(4.0), y + unit(4.0), width - unit(8.0), rows * unit(ROW), small);
        y += rows * unit(ROW) + unit(8.0 + 10.0);
        place(self.status, left, y, beside, below, small);
        place(self.buttons[0], left + width - close, y, close, high, small);
        y += below + unit(14.0);

        // SAFETY: plain calls for our own window
        unsafe {
            let (w, h) = (unit(WIDTH) as i32 + around.right - around.left, y as i32 + around.bottom - around.top);
            let is_new = !IsWindowVisible(self.window).as_bool();
            let flags = SWP_NOZORDER | SWP_NOACTIVATE | if is_new { SET_WINDOW_POS_FLAGS(0) } else { SWP_NOMOVE };
            let _ = SetWindowPos(self.window, None, (work.x + (work.width - w as f64) / 2.0) as i32, (work.y + (work.height - h as f64) / 2.0) as i32, w, h, flags);
            let _ = InvalidateRect(Some(self.window), None, true);
        }
    }

    fn say(&mut self, text: &str, is_error: bool) {
        self.is_error = is_error;
        set_text(self.status, text);
        // SAFETY: plain calls for our own window
        unsafe {
            let _ = InvalidateRect(Some(self.status), None, true);
            // Said by screen readers; the keyboard is somewhere else
            if !text.is_empty() && UiaClientsAreListening().as_bool() {
                let _ = UiaHostProviderFromHwnd(self.status).and_then(|p| UiaRaiseNotificationEvent(&p, NotificationKind_ActionCompleted, NotificationProcessing_MostRecent, &BSTR::from(text), &BSTR::from("search")));
            }
        }
    }

    pub fn update(&mut self, app: &App, letters: &mut Letters) {
        if self.lang != app.lang() {
            self.lang = app.lang();
            let texts = [(self.window, "searchWindowTitle"), (self.heading, "searchHeading"), (self.intro, "searchIntro"), (self.labels[0], "searchTitleLabel"), (self.labels[1], "searchArtistLabel"), (self.buttons[0], "searchClose"), (self.buttons[1], "searchSubmit"), (self.buttons[2], "btnImportLyrics"), (self.list_label, "searchVersionsLabel")];
            for (window, key) in texts {
                set_text(window, &app.t(key));
            }
            for (field, key) in self.fields.into_iter().zip(["searchTitlePh", "searchArtistPh"]) {
                let text = HSTRING::from(app.t(key));
                // SAFETY: the field makes a copy
                unsafe { SendMessageW(field, EM_SETCUEBANNER, Some(WPARAM(1)), Some(LPARAM(text.as_ptr() as isize))) };
            }
            self.arrange(app, letters);
            self.revision = 0;
        }
        // Start from the song that is playing, so a wrong guess only needs a correction
        if let Some(texts) = self.filled.refill(app, &self.fields.map(text_of)) {
            for (field, text) in self.fields.iter().zip(&texts) {
                set_text(*field, text);
                // SAFETY: plain call for our own window
                unsafe { SendMessageW(*field, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1))) };
            }
        }
        // Also without anything done here: the lyrics that were found may correct the names
        let song = app.picking_song();
        if self.shown_song != song {
            set_text(self.song, &song);
            self.shown_song = song;
        }
        if self.revision == app.picking_revision() {
            return;
        }
        self.revision = app.picking_revision();
        self.show_rows(app);
        self.enable_search(!app.is_searching_versions());
        let (number, text, is_error) = app.picking_message().clone();
        if std::mem::replace(&mut self.said, number) != number {
            self.say(&text, is_error);
        }
    }

    fn selected(&self) -> Option<usize> {
        // SAFETY: plain call for our own window
        usize::try_from(unsafe { SendMessageW(self.list, LB_GETCURSEL, None, None) }.0).ok()
    }

    fn show_rows(&mut self, app: &App) {
        let rows = app.picking_rows();
        if rows == self.rows {
            return;
        }
        // Where the keyboard was, if that is still there and nothing else came into use
        let is_same = |a: &Row, b: &Row| (&a.text, &a.details) == (&b.text, &b.details);
        let used = rows.iter().position(|row| row.is_used).unwrap_or(0);
        let is_used_still = self.rows.iter().any(|old| old.is_used && is_same(old, &rows[used]));
        let before = self.selected().and_then(|i| self.rows.get(i)).filter(|_| is_used_still);
        let selected = before.and_then(|old| rows.iter().position(|row| is_same(row, old))).unwrap_or(used);
        let is_other_list = rows.len() != self.rows.len() || !rows.iter().zip(&self.rows).all(|(a, b)| is_same(a, b));
        // SAFETY: plain calls for our own window; the list makes copies of the texts
        unsafe {
            let top = SendMessageW(self.list, LB_GETTOPINDEX, None, None);
            SendMessageW(self.list, WM_SETREDRAW, Some(WPARAM(0)), None);
            SendMessageW(self.list, LB_RESETCONTENT, None, None);
            for row in &rows {
                let used = if row.is_used { app.t("versionInUse") } else { String::new() };
                let said: Vec<&str> = [&row.text, &row.details, &used].into_iter().map(String::as_str).filter(|s| !s.is_empty()).collect();
                let said = HSTRING::from(said.join(", ").replace('\0', ""));
                SendMessageW(self.list, LB_ADDSTRING, None, Some(LPARAM(said.as_ptr() as isize)));
            }
            if !is_other_list {
                SendMessageW(self.list, LB_SETTOPINDEX, Some(WPARAM(top.0.max(0) as usize)), None);
            }
            SendMessageW(self.list, LB_SETCURSEL, Some(WPARAM(selected)), None);
            SendMessageW(self.list, WM_SETREDRAW, Some(WPARAM(1)), None);
            let _ = InvalidateRect(Some(self.list), None, true);
        }
        self.rows = rows;
    }

    fn enable_search(&self, on: bool) {
        // SAFETY: plain calls for our own window
        unsafe {
            if !on && GetFocus() == self.buttons[1] {
                let _ = SetFocus(Some(self.fields[0])); // a button that is switched off cannot keep the keyboard
            }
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

    fn draw_row(&self, item: &DRAWITEMSTRUCT, letters: &mut Letters) {
        let Some(row) = self.rows.get(item.itemID as usize) else { return };
        let (width, height) = ((item.rcItem.right - item.rcItem.left) as usize, (item.rcItem.bottom - item.rcItem.top) as usize);
        let Ok(mut picture) = super::letters::Dib::new(width, height) else { return };
        let k = self.scale;
        let has = |state: windows::Win32::UI::Controls::ODS_FLAGS| item.itemState.0 & state.0 != 0;
        let all = Rect { x: 0.0, y: 0.0, width: width as f64, height: height as f64 };
        let (left, room) = (28.0 * k, width as f64 - 36.0 * k);
        let mark = letters.shape("✓", &font(13.0 * k, 600), Fit::Line, &[]);
        let name = letters.shape(&row.text, &font(13.0 * k, 600), Fit::Ellipsis(room), &[]);
        let details = letters.shape(&row.details, &font(11.5 * k, 400), Fit::Ellipsis(room), &[]);
        let mut canvas = Canvas { width, height, pixels: picture.pixels() };
        let stage = canvas.whole();
        canvas.round_rect(all, 0.0, paint(shell::DARK_FIELD, 1.0), &stage);
        if has(ODS_SELECTED) {
            canvas.round_rect(all, 6.0 * k, paint(WHITE, 0.10), &stage);
        }
        if has(ODS_FOCUS) {
            canvas.frame(all, 6.0 * k, 2.0 * k, paint(ACCENT, 1.0), &stage);
        }
        let top = ((all.height - name.height - details.height) / 2.0).round();
        let (color, muted) = (if row.is_used { ACCENT } else { Rgb(0xf1, 0xf5, 0xf9) }, Rgb(0xcb, 0xd5, 0xe1));
        if row.is_used {
            canvas.mask(&mark.letters, ((left - mark.width) / 2.0).round(), top, paint(ACCENT, 1.0), &stage);
        }
        canvas.mask(&name.letters, left.round(), top, paint(color, 1.0), &stage);
        canvas.mask(&details.letters, left.round(), (top + name.height).round(), paint(muted, 1.0), &stage);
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
        for field in self.fields.into_iter().chain([self.list]) {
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
    let Some(s) = &p.search else { return };
    if !p.app.is_searching_versions() {
        let [title, artist] = s.fields.map(text_of);
        p.app.search_versions(&title, &artist, crate::util::now_ms());
    }
}

fn use_selected(p: &mut Program) {
    if let Some(row) = p.search.as_ref().and_then(SearchWindow::selected) {
        p.app.use_version(row, crate::util::now_ms());
    }
}

/// Asks for a file. Waits for the user, so nothing may be borrowed meanwhile: the lyrics go on.
fn import(window: HWND) {
    let mut was_begun = false;
    super::quietly(|p| was_begun = p.app.hold_song(true)); // the file is for this song, however long it takes to find it
    let Some((name, title)) = read(|p| (p.app.t("importFilter"), p.app.t("btnImportLyrics"))) else { return };
    let filter: Vec<u16> = format!("{name} (*.lrc; *.txt)\0*.lrc;*.txt\0\0").encode_utf16().collect();
    let title = HSTRING::from(title);
    let mut path = vec![0u16; 32768];
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: window,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: windows::core::PWSTR(path.as_mut_ptr()),
        nMaxFile: path.len() as u32,
        lpstrTitle: PCWSTR(title.as_ptr()),
        Flags: OFN_FILEMUSTEXIST | OFN_HIDEREADONLY | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    // SAFETY: the structure and everything it points to live until the call returns
    let is_chosen = unsafe { GetOpenFileNameW(&mut dialog) }.as_bool();
    let path = std::ffi::OsString::from_wide(path.split(|c| *c == 0).next().unwrap_or(&[]));
    with(move |p| {
        if is_chosen {
            p.app.import_lyrics(path.into());
        } else {
            p.app.hold_song(was_begun);
        }
    });
}

/// Tab, Enter and Esc between the parts of the window. True when that was all there is to do.
pub fn take(window: HWND, message: &MSG) -> bool {
    if message.message == WM_KEYDOWN && message.wParam.0 == VK_PROCESSKEY.0 as usize {
        // Bopomofo that is not a letter yet: it cannot be seen in the field, and must not be swept away by the next song
        super::quietly(|p| {
            if let Some(s) = &mut p.search {
                s.filled.touch();
            }
        });
    }
    // SAFETY: our own window
    unsafe { IsDialogMessageW(window, message) }.as_bool()
}

/// A click uses a version at once. The arrow keys only walk through the list, or each one passed would be remembered.
unsafe extern "system" fn handle_list(list: HWND, message: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
    // SAFETY: passes on what was received
    let result = unsafe { DefSubclassProc(list, message, w, l) };
    let is_chosen = match message {
        WM_LBUTTONUP => {
            // On an entry, not below the last one or outside
            let y = (l.0 >> 16) as i16 as i32;
            let mut entry = RECT::default();
            // SAFETY: plain calls for our own window; the rectangle lives until the call returns
            unsafe {
                let nearest = SendMessageW(list, LB_ITEMFROMPOINT, None, Some(l)).0;
                SendMessageW(list, LB_GETITEMRECT, Some(WPARAM(nearest as usize & 0xffff)), Some(LPARAM(&raw mut entry as isize)));
                nearest >> 16 == 0 && (entry.top..entry.bottom).contains(&y)
            }
        }
        WM_KEYDOWN => w.0 == VK_SPACE.0 as usize,
        _ => false,
    };
    if is_chosen {
        with(use_selected);
    }
    result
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
                let item = unsafe { &*(l.0 as *const DRAWITEMSTRUCT) };
                if item.CtlType == ODT_LISTBOX { s.draw_row(item, &mut p.letters) } else { s.draw_button(item, &mut p.letters) }
            }
        }),
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => return shell::dark_control(message, w),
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
            (BUTTON_IMPORT, BN_CLICKED) => import(window),
            // Enter, or what screen readers do to an entry
            (LIST, BN_CLICKED | LBN_DBLCLK) => with(use_selected),
            // SAFETY: our own window
            (BUTTON_CLOSE, BN_CLICKED) => unsafe {
                let _ = DestroyWindow(window);
            },
            // The frame around the field shows where the keyboard is
            // SAFETY: our own window
            (_, EN_SETFOCUS | EN_KILLFOCUS | LBN_SETFOCUS | LBN_KILLFOCUS) => unsafe {
                let _ = InvalidateRect(Some(window), None, false);
            },
            _ => {}
        },
        // What Enter presses. Windows does not know it by itself for buttons that draw themselves.
        DM_GETDEFID => {
            // SAFETY: plain calls
            let focused = unsafe { GetDlgCtrlID(GetFocus()) };
            let pressed = if [BUTTON_CLOSE, BUTTON_IMPORT, LIST].contains(&focused) { focused } else { BUTTON_SEARCH };
            return LRESULT(((DC_HASDEFID as isize) << 16) | pressed as isize);
        }
        // Coming back from another window, the keyboard goes to the first field
        WM_SETFOCUS => {
            if let Some(Some(field)) = read(|p| p.search.as_ref().map(|s| s.fields[0])) {
                // SAFETY: our own window
                let _ = unsafe { SetFocus(Some(field)) };
            }
        }
        WM_DPICHANGED => with(move |p| {
            if let Some(s) = &mut p.search {
                s.scale = (w.0 & 0xffff) as f64 / 96.0;
                s.arrange(&p.app, &mut p.letters);
            }
        }),
        WM_DESTROY => with(|p| {
            p.search = None;
            p.app.close_picking();
        }),
        // SAFETY: passes on what was received
        _ => return unsafe { DefWindowProcW(window, message, w, l) },
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{Action, Effect, Event, Job};
    use serde_json::{json, Value};
    use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_DOWN, VK_RETURN};

    /// As if somebody pressed it there. No other program sees it.
    fn press(at: HWND, key: VIRTUAL_KEY) {
        let window = read(|p| p.search.as_ref().unwrap().window).unwrap();
        let message = MSG { hwnd: at, message: WM_KEYDOWN, wParam: WPARAM(key.0 as usize), ..Default::default() };
        // SAFETY: a plain call for our own window
        if !take(window, &message) {
            unsafe { DispatchMessageW(&message) };
        }
    }
    fn click(list: HWND, x: i32, y: i32) {
        let at = Some(LPARAM(((y << 16) | (x & 0xffff)) as isize));
        // SAFETY: plain calls for our own window
        unsafe {
            SendMessageW(list, WM_LBUTTONDOWN, Some(WPARAM(1)), at);
            SendMessageW(list, WM_LBUTTONUP, None, at);
        }
    }
    fn message() -> String {
        read(|p| p.app.picking_message().1.clone()).unwrap()
    }
    fn used() -> Option<usize> {
        read(|p| p.app.picking_rows().iter().position(|row| row.is_used)).unwrap()
    }
    fn focus(window: HWND) {
        // SAFETY: a plain call for our own window
        let _ = unsafe { SetFocus(Some(window)) };
    }
    /// The answer of LRCLIB, without asking it.
    fn find(versions: Vec<Value>) {
        with(|p| {
            p.app.search_versions("歌", "", 0.0);
            let id = p.app.take_effects().into_iter().find_map(|e| if let Effect::Start(Job::Versions { id, .. }) = e { Some(id) } else { None }).unwrap();
            p.app.handle(Event::Versions { id, result: Ok(versions) }, 0.0);
        });
    }

    #[test]
    fn the_keyboard_and_the_mouse_choose_a_version() {
        let dir = crate::user_file::tests::TempDir::new();
        super::super::tests::with_program(&dir.0, || {
            with(|p| p.act(Action::OpenSearch));
            let (window, [title, _], list) = read(|p| p.search.as_ref().map(|s| (s.window, s.fields, s.list))).unwrap().unwrap();
            let text = |key: &'static str| read(move |p| p.app.t(key)).unwrap();
            // Enter that belongs to Bopomofo looks for nothing, and what is being typed is not swept away
            assert!(read(|p| p.search.as_ref().unwrap().is_untouched()).unwrap());
            focus(title);
            press(title, VK_PROCESSKEY);
            assert_eq!(message(), "");
            assert!(!read(|p| p.search.as_ref().unwrap().is_untouched()).unwrap());
            press(title, VK_RETURN);
            assert_eq!(message(), text("searchNeedTitle"));

            let version = |name: &str| json!({ "trackName": name, "artistName": "A & B", "duration": 61, "syncedLyrics": "[00:01.00]x" });
            find((0..12).map(|i| version(&format!("v{i}"))).collect());
            // SAFETY: plain calls for our own window
            let ask = |message, w: usize| unsafe { SendMessageW(list, message, Some(WPARAM(w)), None) }.0;
            assert_eq!((ask(LB_GETCOUNT, 0), ask(LB_GETCURSEL, 0), used()), (13, 0, Some(0)));
            let said = |i: usize| {
                let mut letters = vec![0u16; ask(LB_GETTEXTLEN, i) as usize + 1];
                // SAFETY: as long as the text
                unsafe { SendMessageW(list, LB_GETTEXT, Some(WPARAM(i)), Some(LPARAM(letters.as_mut_ptr() as isize))) };
                String::from_utf16_lossy(&letters[..letters.len() - 1])
            };
            assert_eq!(said(1), format!("v0 — A & B, 1:01 · {}", text("versionTimed")));
            assert!(said(0).ends_with(&text("versionInUse")));

            // The arrow keys only walk
            focus(list);
            press(list, VK_DOWN);
            press(list, VK_DOWN);
            assert_eq!((ask(LB_GETCURSEL, 0), used()), (2, Some(0)));
            press(list, VK_SPACE);
            assert_eq!((ask(LB_GETCURSEL, 0), used()), (2, Some(2)));
            assert!(said(2).ends_with(&text("versionInUse")) && !said(0).contains(&text("versionInUse")));
            press(list, VK_DOWN);
            press(list, VK_RETURN);
            assert_eq!(used(), Some(3));
            assert_eq!(message(), text("pickPreview"));

            let height = ask(LB_GETITEMHEIGHT, 0) as i32;
            click(list, 20, height / 2);
            assert_eq!(used(), Some(0));
            click(list, 20, height + height / 2);
            assert_eq!(used(), Some(1));
            click(list, 20, -5000);
            assert_eq!(used(), Some(1), "let go somewhere else");
            with(|p| p.app.act(Action::ClearManual, 0.0));
            assert_eq!((ask(LB_GETCURSEL, 0), used()), (0, Some(0)), "from the menu");
            click(list, 20, height + height / 2);
            // A new search shows less than there was
            find(vec![version("v0")]);
            assert_eq!((ask(LB_GETCOUNT, 0), used()), (2, Some(1)));
            click(list, 20, height / 2);
            press(list, VK_DOWN);
            click(list, 20, height * 3);
            assert_eq!(used(), Some(0), "below the last entry");

            // Every language fits, also with the longest texts
            for language in ["zh-TW", "zh-CN", "en", "ja"] {
                with(move |p| p.act(Action::Set(crate::app::Change::Language(language))));
                read(|p| {
                    let s = p.search.as_ref().unwrap();
                    let rect = |window: HWND| {
                        let mut r = RECT::default();
                        // SAFETY: a plain call for our own window
                        unsafe { GetWindowRect(window, &mut r) }.unwrap();
                        r
                    };
                    let [close, search, import] = s.buttons.map(rect);
                    assert!(import.right < search.left && rect(s.status).right <= close.left && rect(s.list).bottom <= close.top, "{language}");
                    assert!(close.right < rect(window).right && close.bottom < rect(window).bottom, "{language}");
                });
            }
            // SAFETY: a plain call for our own window
            let _ = unsafe { DestroyWindow(window) };
            assert!(read(|p| p.search.is_none() && p.app.picking_rows().len() == 1).unwrap());
        });
    }
}

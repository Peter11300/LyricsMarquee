//! The parts of Windows around the windows: tray icon, menu, screens, questions, start with Windows.

use super::with;
use crate::app::menu::{Item, Mark};
use crate::app::{Action, Event};
use crate::appearance::Rgb;
use crate::geometry::{Rect, Screen, Screens};
use crate::paint::{paint, Canvas};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Arc;
use windows::core::{Error, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::{COLORREF, ERROR_SUCCESS, HWND, LPARAM, LRESULT, POINT, RECT, S_OK, WPARAM};
use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
use windows::Win32::Graphics::Gdi::{CreateFontIndirectW, CreateSolidBrush, EnumDisplayMonitors, GetMonitorInfoW, SetBkColor, SetTextColor, HBRUSH, HDC, HFONT, HMONITOR, MONITORINFO};
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetSystemMetricsForDpi, SystemParametersInfoForDpi, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WM_TRAY: u32 = WM_APP + 2;
pub const NIN_SELECT: u32 = WM_USER;
pub const NIN_KEYSELECT: u32 = WM_USER + 1;
const TRAY_ID: u32 = 1;
/// The timer that asks for the tray icon once more.
pub const TRAY_TIMER: usize = 2;
const TRAY_RETRY_MS: u32 = 5000;
/// Where Windows keeps what starts with it.
pub const STARTUP: &str = "Software\\Microsoft\\Windows\\CurrentVersion";
/// Written by the Electron version; the same name so the choice of the user stays, and so there are never two of them.
const RUN_NAME: PCWSTR = windows::core::w!("electron.app.LyricsMarquee");

pub fn class_name(window: HWND) -> String {
    let mut buffer = [0u16; 128];
    // SAFETY: the length goes along with the buffer
    let len = unsafe { GetClassNameW(window, &mut buffer) };
    String::from_utf16_lossy(&buffer[..len.max(0) as usize])
}

/// Language of the menus of Windows, like "zh-TW".
pub fn locale() -> String {
    let (mut count, mut len) = (0, 0);
    // SAFETY: the first call asks for the size of the second
    unsafe {
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, None, &mut len).is_err() {
            return "en".into();
        }
        let mut buffer = vec![0u16; len as usize];
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, Some(windows::core::PWSTR(buffer.as_mut_ptr())), &mut len).is_err() {
            return "en".into();
        }
        String::from_utf16_lossy(buffer.split(|c| *c == 0).next().unwrap_or(&[]))
    }
}

pub fn wants_no_animations() -> bool {
    let mut animates = windows::core::BOOL(1);
    // SAFETY: asks for one BOOL
    let known = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut animates).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    known.is_ok() && !animates.as_bool()
}

pub fn screens() -> Screens {
    unsafe extern "system" fn each(monitor: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> windows::core::BOOL {
        let rect = |r: RECT| Rect { x: r.left as f64, y: r.top as f64, width: (r.right - r.left) as f64, height: (r.bottom - r.top) as f64 };
        // SAFETY: `list` is the vector below, which outlives the enumeration
        unsafe {
            let list = &mut *(list.0 as *mut Vec<(bool, Screen)>);
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let (mut dpi, mut dpi_y) = (96, 96);
            if GetMonitorInfoW(monitor, &mut info).as_bool() {
                let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y);
                list.push((info.dwFlags & MONITORINFOF_PRIMARY == 0, Screen { all: rect(info.rcMonitor), work: rect(info.rcWork), scale: dpi as f64 / 96.0 }));
            }
        }
        true.into()
    }
    let mut list: Vec<(bool, Screen)> = Vec::new();
    // SAFETY: the callback only runs during the call
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(each), LPARAM(&raw mut list as isize)) };
    list.sort_by_key(|(is_other, _)| *is_other);
    if list.is_empty() {
        // Nothing is connected right now (remote desktop, sleeping)
        let all = Rect { x: 0.0, y: 0.0, width: 1280.0, height: 720.0 };
        return Screens(vec![Screen { all, work: all, scale: 1.0 }]);
    }
    Screens(list.into_iter().map(|(_, s)| s).collect())
}

// ---- Tray icon and menu ----

/// Two eighth notes, in the colour that can be seen on the taskbar.
fn note_icon(size: usize) -> Result<HICON> {
    let mut is_light = 0u32;
    let mut len = 4;
    // SAFETY: asks for one DWORD
    let known = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, windows::core::w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"), windows::core::w!("SystemUsesLightTheme"), RRF_RT_REG_DWORD, None, Some((&raw mut is_light).cast()), Some(&mut len))
    };
    let color = paint(if known == ERROR_SUCCESS && is_light == 1 { Rgb(30, 30, 30) } else { Rgb(255, 255, 255) }, 1.0);
    let mut pixels = vec![0u32; size * size];
    Canvas { width: size, height: size, pixels: &mut pixels }.note(color);
    let png = crate::paint::png(size, size, &pixels);
    // SAFETY: the bytes are only read during the call
    unsafe { CreateIconFromResourceEx(&png, true, 0x00030000, size as i32, size as i32, LR_DEFAULTCOLOR) }
}

pub struct Tray {
    window: HWND,
    tip: String,
    icon: Option<HICON>,
}

impl Tray {
    pub fn new(window: HWND) -> Self {
        Self { window, tip: String::new(), icon: None }
    }

    fn data(&self) -> NOTIFYICONDATAW {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.window,
            uID: TRAY_ID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP,
            uCallbackMessage: WM_TRAY,
            hIcon: self.icon.unwrap_or_default(),
            ..Default::default()
        };
        let mut tip: Vec<u16> = self.tip.encode_utf16().take(data.szTip.len() - 1).collect();
        tip.resize(data.szTip.len(), 0);
        data.szTip.copy_from_slice(&tip);
        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        data
    }

    /// Also when the taskbar was started again.
    pub fn show(&mut self) {
        self.drop_icon();
        let dpi = (screens().0[0].scale * 96.0) as u32;
        // SAFETY: plain calls with a structure of the right size
        unsafe {
            self.icon = note_icon(GetSystemMetricsForDpi(SM_CXSMICON, dpi).max(16) as usize).ok();
            let data = self.data();
            let is_there = Shell_NotifyIconW(NIM_ADD, &data).as_bool() || Shell_NotifyIconW(NIM_MODIFY, &data).as_bool();
            if is_there {
                let _ = KillTimer(Some(self.window), TRAY_TIMER);
            } else {
                // The taskbar has no time for it while Windows starts, and without the icon nobody can quit the program
                SetTimer(Some(self.window), TRAY_TIMER, TRAY_RETRY_MS, None);
            }
            let _ = Shell_NotifyIconW(NIM_SETVERSION, &data);
        }
    }

    pub fn set_tip(&mut self, tip: String) {
        if self.tip != tip {
            self.tip = tip;
            // SAFETY: as above
            let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &self.data()) };
        }
    }

    fn drop_icon(&mut self) {
        if let Some(icon) = self.icon.take() {
            // SAFETY: made by `note_icon` and not used any more
            let _ = unsafe { DestroyIcon(icon) };
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        // SAFETY: as above
        let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &self.data()) };
        self.drop_icon();
    }
}

fn fill(menu: HMENU, items: Vec<Item>, actions: &mut Vec<Action>) -> Result<()> {
    let label = |text: &str| HSTRING::from(text.replace('&', "&&"));
    for item in items {
        // SAFETY: the strings live until the call returns
        unsafe {
            match item {
                Item::Separator => AppendMenuW(menu, MF_SEPARATOR, 0, None)?,
                Item::Label(text) => AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, &label(&text))?,
                Item::Submenu { text, items } => {
                    let sub = CreatePopupMenu()?;
                    fill(sub, items, actions)?;
                    AppendMenuW(menu, MF_POPUP, sub.0 as usize, &label(&text))?;
                }
                Item::Entry { mut text, shortcut, mark, is_enabled, action } => {
                    if !shortcut.is_empty() {
                        text += &format!(" ({shortcut})");
                    }
                    actions.push(action);
                    let id = actions.len();
                    let is_on = matches!(mark, Mark::Radio(true) | Mark::Check(true));
                    AppendMenuW(menu, MF_STRING | if is_enabled { MF_ENABLED } else { MF_GRAYED } | if is_on { MF_CHECKED } else { MF_UNCHECKED }, id, &label(&text))?;
                    if matches!(mark, Mark::Radio(true)) {
                        let info = MENUITEMINFOW { cbSize: size_of::<MENUITEMINFOW>() as u32, fMask: MIIM_FTYPE, fType: MFT_RADIOCHECK, ..Default::default() };
                        SetMenuItemInfoW(menu, id as u32, false, &info)?;
                    }
                }
            }
        }
    }
    Ok(())
}

/// Waits for the user, so nothing may be borrowed meanwhile.
pub fn choose_from_menu(window: HWND, at: POINT, items: Vec<Item>) -> Option<Action> {
    let mut actions = Vec::new();
    // SAFETY: the menu and its submenus are destroyed together at the end
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        let filled = fill(menu, items, &mut actions);
        // Without this the menu stays open when the user clicks elsewhere
        let _ = SetForegroundWindow(window);
        let chosen = if filled.is_ok() { TrackPopupMenuEx(menu, (TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON).0, at.x, at.y, window, None).0 } else { 0 };
        let _ = PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        usize::try_from(chosen).ok()?.checked_sub(1).and_then(|i| actions.into_iter().nth(i))
    }
}

// ---- Start with Windows ----

fn own_command() -> Option<String> {
    Some(format!("\"{}\"", std::env::current_exe().ok()?.display()))
}

fn run_key(root: &str) -> HSTRING {
    HSTRING::from(format!("{root}\\Run"))
}

/// Here the task manager notes which entries the user has switched off there.
fn approved_key(root: &str) -> HSTRING {
    HSTRING::from(format!("{root}\\Explorer\\StartupApproved\\Run"))
}

/// `root` is `STARTUP`, except in tests.
pub fn starts_with_windows(root: &str) -> bool {
    let mut buffer = [0u16; 1024];
    let mut len = size_of_val(&buffer) as u32;
    let mut approved = [0u8; 64];
    let mut approved_len = approved.len() as u32;
    // SAFETY: the lengths go along with the buffers
    let (known, noted) = unsafe {
        (RegGetValueW(HKEY_CURRENT_USER, &run_key(root), RUN_NAME, RRF_RT_REG_SZ, None, Some(buffer.as_mut_ptr().cast()), Some(&mut len)),
        RegGetValueW(HKEY_CURRENT_USER, &approved_key(root), RUN_NAME, RRF_RT_REG_BINARY, None, Some(approved.as_mut_ptr().cast()), Some(&mut approved_len)))
    };
    let is_switched_off = noted == ERROR_SUCCESS && approved[0] & 1 == 1;
    let value = String::from_utf16_lossy(buffer.split(|c| *c == 0).next().unwrap_or(&[]));
    // An entry of a program that was moved or replaced starts nothing
    known == ERROR_SUCCESS && !is_switched_off && own_command().is_some_and(|own| value.trim_matches('"').eq_ignore_ascii_case(own.trim_matches('"')))
}

pub fn start_with_windows(root: &str, on: bool) -> Result<()> {
    let forget = |key: HSTRING| {
        // SAFETY: the strings live until the call returns
        match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &key, RUN_NAME) } {
            windows::Win32::Foundation::ERROR_FILE_NOT_FOUND => Ok(()),
            other => other.ok(),
        }
    };
    forget(approved_key(root))?;
    if !on {
        return forget(run_key(root));
    }
    let value: Vec<u16> = own_command().unwrap_or_default().encode_utf16().chain([0]).collect();
    // SAFETY: the value is passed with its size
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &run_key(root), RUN_NAME, REG_SZ.0, Some(value.as_ptr().cast()), size_of_val(&value[..]) as u32).ok() }
}

// ---- Questions and links ----

/// Only addresses of web pages: everything else could start a program.
pub fn open_url(url: &str) -> Result<()> {
    if !url.starts_with("https://") {
        return Err(Error::new(windows::Win32::Foundation::E_INVALIDARG, "not a web address"));
    }
    // SAFETY: the strings live until the call returns
    let result = unsafe { ShellExecuteW(None, windows::core::w!("open"), &HSTRING::from(url), None, None, SW_SHOWNORMAL) };
    if result.0 as isize > 32 { Ok(()) } else { Err(Error::from_thread()) }
}

/// Does not wait for the answer.
pub fn message(is_warning: bool, title: String, message: String, detail: String) {
    std::thread::spawn(move || {
        let (title, message, detail) = (HSTRING::from(title), HSTRING::from(message), HSTRING::from(detail));
        let mut config = TASKDIALOGCONFIG {
            cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
            dwFlags: TDF_ALLOW_DIALOG_CANCELLATION | TDF_SIZE_TO_CONTENT,
            dwCommonButtons: TDCBF_OK_BUTTON,
            pszWindowTitle: PCWSTR(title.as_ptr()),
            pszMainInstruction: PCWSTR(message.as_ptr()),
            pszContent: PCWSTR(detail.as_ptr()),
            pfCallback: Some(bring_to_front),
            ..Default::default()
        };
        config.Anonymous1.pszMainIcon = if is_warning { TD_WARNING_ICON } else { TD_INFORMATION_ICON };
        // SAFETY: everything the structure points to lives until the call returns
        let _ = unsafe { TaskDialogIndirect(&config, None, None, None) };
    });
}

unsafe extern "system" fn bring_to_front(window: HWND, note: u32, _: WPARAM, _: LPARAM, slot: isize) -> windows::core::HRESULT {
    if note == TDN_CREATED.0 as u32 {
        // SAFETY: `slot` is 0 or the number inside the `Arc` that `Question` holds during the dialog
        unsafe {
            if let Some(slot) = (slot as *const AtomicIsize).as_ref() {
                opened(slot, window);
            }
            let _ = SetWindowPos(window, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
            let _ = SetForegroundWindow(window);
        }
    }
    S_OK
}

/// "Install the new version?" on its own thread, so the lyrics go on. Inside is its window, 0 when there is none.
pub struct Question(Arc<AtomicIsize>);

const LATER: i32 = 102;
/// Instead of the window: it is to be closed as soon as it opens.
const UNWANTED: isize = -1;

fn opened(slot: &AtomicIsize, window: HWND) {
    if slot.swap(window.0 as isize, Ordering::SeqCst) == UNWANTED {
        press_later(window);
    }
}

fn press_later(window: HWND) {
    // SAFETY: a message to a window that is gone does nothing
    let _ = unsafe { PostMessageW(Some(window), TDM_CLICK_BUTTON.0 as u32, WPARAM(LATER as usize), LPARAM(0)) };
}

impl Question {
    pub fn ask(id: u64, title: String, message: String, detail: String, buttons: [String; 3]) -> Self {
        let window = Arc::new(AtomicIsize::new(0));
        let slot = window.clone();
        std::thread::spawn(move || {
            let (title, message, detail, buttons) = (HSTRING::from(title), HSTRING::from(message), HSTRING::from(detail), buttons.map(HSTRING::from));
            let buttons: Vec<TASKDIALOG_BUTTON> = buttons.iter().zip(100..).map(|(text, id)| TASKDIALOG_BUTTON { nButtonID: id, pszButtonText: PCWSTR(text.as_ptr()) }).collect();
            let mut config = TASKDIALOGCONFIG {
                cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
                dwFlags: TDF_ALLOW_DIALOG_CANCELLATION | TDF_SIZE_TO_CONTENT,
                pszWindowTitle: PCWSTR(title.as_ptr()),
                pszMainInstruction: PCWSTR(message.as_ptr()),
                pszContent: PCWSTR(detail.as_ptr()),
                cButtons: buttons.len() as u32,
                pButtons: buttons.as_ptr(),
                nDefaultButton: 100,
                pfCallback: Some(bring_to_front),
                lpCallbackData: Arc::as_ptr(&slot) as isize,
                ..Default::default()
            };
            config.Anonymous1.pszMainIcon = TD_INFORMATION_ICON;
            let mut pressed = LATER;
            // SAFETY: everything the structure points to lives until the call returns
            let _ = unsafe { TaskDialogIndirect(&config, Some(&mut pressed), None, None) };
            slot.store(0, Ordering::SeqCst);
            let choice = if (100..LATER).contains(&pressed) { (pressed - 100) as u32 } else { 2 };
            super::send(Event::UpdateAnswer { id, choice });
        });
        Self(window)
    }

    pub fn close(&self) {
        let window = self.0.swap(UNWANTED, Ordering::SeqCst);
        if window != 0 && window != UNWANTED {
            press_later(HWND(window as *mut _));
        }
    }
}

/// `at` comes with the message of the icon: the mouse may be anywhere when the keyboard was used.
pub fn open_menu(window: HWND, at: POINT) {
    let Some(items) = super::read(|p| p.app.menu()) else { return };
    if let Some(action) = choose_from_menu(window, at, items) {
        with(move |p| p.act(action));
    }
}

/// For the case that the program cannot start at all.
pub fn message_and_wait(title: &str, text: &str) {
    // SAFETY: the strings live until the call returns
    unsafe { MessageBoxW(None, &HSTRING::from(text), &HSTRING::from(title), MB_ICONERROR) };
}

// ---- Dark windows ----

/// Behind the search window
pub const DARK: Rgb = Rgb(0x14, 0x17, 0x1f);
pub const DARK_FIELD: Rgb = Rgb(0x22, 0x25, 0x2d);

fn make_font(scale: f64, is_bold: bool) -> HFONT {
    thread_local! {
        static FONTS: std::cell::RefCell<Vec<(u32, bool, HFONT)>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    let dpi = (96.0 * scale) as u32;
    FONTS.with_borrow_mut(|fonts| {
        if let Some((.., font)) = fonts.iter().find(|f| (f.0, f.1) == (dpi, is_bold)) {
            return *font;
        }
        let mut metrics = NONCLIENTMETRICSW { cbSize: size_of::<NONCLIENTMETRICSW>() as u32, ..Default::default() };
        // SAFETY: the structure is as large as it says; the font is kept until the program ends
        let font = unsafe {
            let _ = SystemParametersInfoForDpi(SPI_GETNONCLIENTMETRICS.0, metrics.cbSize, Some((&raw mut metrics).cast()), 0, dpi);
            let mut font = metrics.lfMessageFont;
            font.lfHeight = -((if is_bold { 16.0 } else { 13.0 }) * scale).round() as i32;
            font.lfWeight = if is_bold { 600 } else { 400 };
            CreateFontIndirectW(&font)
        };
        fonts.push((dpi, is_bold, font));
        font
    })
}

/// The font of Windows for controls.
pub fn ui_font(scale: f64) -> HFONT {
    make_font(scale, false)
}
pub fn ui_font_bold(scale: f64) -> HFONT {
    make_font(scale, true)
}

/// Answer to the question what colours a field or text of Windows has.
pub fn dark_control(message: u32, dc: WPARAM) -> LRESULT {
    use std::cell::LazyCell;
    let to_ref = |c: Rgb| COLORREF(u32::from_le_bytes([c.0, c.1, c.2, 0]));
    let is_text = message == WM_CTLCOLORSTATIC;
    let back = if is_text { DARK } else { DARK_FIELD };
    thread_local! {
        // SAFETY: plain calls; the brushes are kept until the program ends
        static BRUSHES: LazyCell<[HBRUSH; 2]> = const { LazyCell::new(|| [DARK, DARK_FIELD].map(|c| unsafe { CreateSolidBrush(COLORREF(u32::from_le_bytes([c.0, c.1, c.2, 0]))) })) };
    }
    // SAFETY: Windows gives the place to draw with the message
    unsafe {
        let dc = HDC(dc.0 as *mut _);
        SetTextColor(dc, to_ref(Rgb(0xf1, 0xf5, 0xf9)));
        SetBkColor(dc, to_ref(back));
    }
    BRUSHES.with(|b| LRESULT(b[usize::from(!is_text)].0 as isize))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_shows_the_shortcut_behind_the_text() {
        let entry = |text: &str, shortcut: &str| Item::Entry { text: text.into(), shortcut: String::from(shortcut), mark: Mark::None, is_enabled: true, action: Action::Quit };
        // SAFETY: plain calls for a menu that is never shown
        unsafe {
            let menu = CreatePopupMenu().unwrap();
            fill(menu, vec![entry("Hide Lyrics", "Ctrl+Shift+L"), entry("Quit", "")], &mut Vec::new()).unwrap();
            let text = |id| {
                let mut letters = [0u16; 64];
                let length = GetMenuStringW(menu, id, Some(&mut letters), MF_BYCOMMAND);
                String::from_utf16_lossy(&letters[..length as usize])
            };
            assert_eq!((text(1), text(2)), ("Hide Lyrics (Ctrl+Shift+L)".into(), "Quit".into()));
            DestroyMenu(menu).unwrap();
        }
    }

    #[test]
    fn a_question_that_is_closed_before_it_opens_closes_as_soon_as_it_does() {
        // SAFETY: plain calls for our own window, which is never shown
        unsafe {
            let window = CreateWindowExW(WS_EX_TOOLWINDOW, windows::core::w!("STATIC"), None, WS_POPUP, 0, 0, 0, 0, None, None, None, None).unwrap();
            let is_pressed = || {
                let mut message = MSG::default();
                PeekMessageW(&mut message, Some(window), TDM_CLICK_BUTTON.0 as u32, TDM_CLICK_BUTTON.0 as u32, PM_REMOVE).as_bool() && message.wParam.0 == LATER as usize
            };
            let question = Question(Arc::default());
            question.close();
            question.close();
            assert!(!is_pressed());
            opened(&question.0, window);
            assert!(is_pressed());

            let question = Question(Arc::default());
            opened(&question.0, window);
            assert!(!is_pressed(), "nobody wants it to close");
            question.close();
            assert!(is_pressed());
            let _ = DestroyWindow(window);
        }
    }

    #[test]
    fn switched_off_in_the_task_manager_can_be_switched_on_again_here() {
        let root = format!("Software\\LyricsMarqueeTest-{}", std::process::id()); // never what really starts with Windows
        let note = |first: u8| {
            let mut value = [0u8; 12];
            value[0] = first;
            // SAFETY: the value is passed with its size
            unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &approved_key(&root), RUN_NAME, REG_BINARY.0, Some(value.as_ptr().cast()), 12) }.ok().unwrap();
        };
        let mut seen = vec![starts_with_windows(&root)];
        start_with_windows(&root, true).unwrap();
        seen.push(starts_with_windows(&root));
        note(3);
        seen.push(starts_with_windows(&root));
        start_with_windows(&root, true).unwrap();
        seen.push(starts_with_windows(&root));
        note(2);
        seen.push(starts_with_windows(&root));
        start_with_windows(&root, false).unwrap();
        seen.push(starts_with_windows(&root));
        // SAFETY: only the key made by this test
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(&root)) }.ok().unwrap();
        assert_eq!(seen, [false, true, false, true, true, false]);
    }
}

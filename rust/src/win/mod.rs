//! Everything that talks to Windows. One thread owns the program and all windows; work that takes time happens on
//! others, which send an [`Event`] when they are done.

mod bar;
pub mod letters;
mod media;
mod reader;
mod search_window;
mod settings_window;
mod shell;

use crate::app::lookup::Sources;
use crate::app::{Action, App, Effect, Event, Job};
use crate::http::Internet;
use crate::storage::{log_error, Storage};
use crate::types::Error;
use crate::update;
use crate::util::now_ms;
use bar::Bar;
use letters::Letters;
use search_window::SearchWindow;
use settings_window::{bring_to_front, SettingsWindow};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use windows::core::{w, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, ERROR_CLASS_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT};
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("LyricsMarqueeMain");
const WM_EVENT: u32 = WM_APP + 3;
const WM_SHOW_SETTINGS: u32 = WM_APP + 4;
const APP_TIMER: usize = 1;
const HOTKEY_VISIBLE: i32 = 1;
const HOTKEY_PLAY: i32 = 2;

pub struct Program {
    app: App,
    window: HWND,
    letters: Letters,
    letters_for: &'static str,
    bar: Bar,
    tray: shell::Tray,
    question: Option<shell::Question>,
    settings: Option<SettingsWindow>,
    search: Option<SearchWindow>,
    sources: Arc<Sources>,
    play_pause: Sender<()>,
}

type Task = Box<dyn FnOnce(&mut Program)>;

thread_local! {
    static PROGRAM: RefCell<Option<Program>> = const { RefCell::new(None) };
    static TASKS: RefCell<VecDeque<Task>> = const { RefCell::new(VecDeque::new()) };
}

/// Where other threads leave their events, and the window that is told about it.
static MAILBOX: OnceLock<(std::sync::Mutex<VecDeque<Event>>, isize)> = OnceLock::new();

/// From any thread.
fn send(event: Event) {
    if let Some((events, window)) = MAILBOX.get() {
        events.lock().unwrap_or_else(|e| e.into_inner()).push_back(event);
        // SAFETY: a message to a window that is gone does nothing
        let _ = unsafe { PostMessageW(Some(HWND(*window as *mut _)), WM_EVENT, WPARAM(0), LPARAM(0)) };
    }
}

/// Runs `task` with the program and shows the outcome everywhere. Windows calls us back in the middle of our own calls;
/// then the task waits until the current one is through.
fn with(task: impl FnOnce(&mut Program) + 'static) {
    TASKS.with_borrow_mut(|tasks| tasks.push_back(Box::new(task)));
    let is_done = PROGRAM.with(|program| {
        let Ok(mut program) = program.try_borrow_mut() else { return false };
        let Some(program) = program.as_mut() else { return false };
        while let Some(task) = TASKS.with_borrow_mut(|tasks| tasks.pop_front()) {
            task(program);
            program.settle();
        }
        true
    });
    if is_done {
        reader::raise_events();
    }
}

/// For what changes nothing that is shown elsewhere. Left out when the program is busy.
fn quietly(task: impl FnOnce(&mut Program)) {
    PROGRAM.with(|program| {
        if let Ok(mut program) = program.try_borrow_mut() {
            if let Some(program) = program.as_mut() {
                task(program);
            }
        }
    });
}

/// `None` when the program is busy.
fn read<T>(look: impl FnOnce(&Program) -> T) -> Option<T> {
    PROGRAM.with(|program| program.try_borrow().ok()?.as_ref().map(look))
}

fn draw_bar() {
    quietly(|p| p.bar.draw(&mut p.letters));
}

type Handler = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

fn register_class(name: PCWSTR, handle: Handler, style: WNDCLASS_STYLES) -> Result<()> {
    // SAFETY: the name is a constant and the function lives as long as the program
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let icon = LoadIconW(Some(instance.into()), PCWSTR(1 as *const u16)).unwrap_or_default();
        let class = WNDCLASSW { style, lpfnWndProc: Some(handle), hInstance: instance.into(), lpszClassName: name, hIcon: icon, hCursor: LoadCursorW(None, IDC_ARROW)?, ..Default::default() };
        if RegisterClassW(&class) == 0 {
            let err = windows::core::Error::from_thread();
            if err.code() != ERROR_CLASS_ALREADY_EXISTS.to_hresult() {
                return Err(err);
            }
        }
    }
    Ok(())
}

impl Program {
    fn new(app: App, window: HWND, play_pause: Sender<()>, dir: &std::path::Path) -> Result<Self> {
        Ok(Self {
            letters: Letters::new(app.lang())?,
            letters_for: app.lang(),
            app,
            window,
            bar: Bar::new()?,
            tray: shell::Tray::new(window),
            question: None,
            settings: None,
            search: None,
            sources: Arc::new(Sources::new(Arc::new(Internet::default()), dir)),
            play_pause,
        })
    }

    fn act(&mut self, action: Action) {
        self.app.act(action, now_ms());
    }

    /// Does what the state machine asked for and brings all windows up to date.
    fn settle(&mut self) {
        loop {
            let effects = self.app.take_effects();
            if effects.is_empty() {
                break;
            }
            effects.into_iter().for_each(|effect| self.run(effect));
        }
        if self.letters_for != self.app.lang() {
            self.letters_for = self.app.lang();
            // Chinese and Japanese share characters that look different
            if let Ok(letters) = Letters::new(self.letters_for) {
                self.letters = letters;
            }
        }
        self.bar.update(&self.app, &mut self.letters);
        if let Some(settings) = &mut self.settings {
            settings.update(&self.app, &mut self.letters);
        }
        if let Some(search) = &mut self.search {
            search.update(&self.app, &mut self.letters);
        }
        self.tray.set_tip(self.app.tooltip());
        // SAFETY: plain calls for our own window
        unsafe {
            match self.app.next_deadline() {
                Some(at) => {
                    SetTimer(Some(self.window), APP_TIMER, (at - now_ms()).clamp(10.0, 1e9) as u32, None);
                }
                None => {
                    let _ = KillTimer(Some(self.window), APP_TIMER);
                }
            }
        }
    }

    fn run(&mut self, effect: Effect) {
        match effect {
            Effect::Start(job) => self.start(job),
            Effect::Layout => {} // `settle` looks at the place every time
            Effect::Notice(text) => self.bar.notice(text),
            Effect::OpenSettings { first_run } => {
                if self.settings.is_none() {
                    match SettingsWindow::new(first_run) {
                        Ok(mut settings) => {
                            settings.update(&self.app, &mut self.letters);
                            self.settings = Some(settings);
                        }
                        Err(err) => self.app.log("settingsWindow", &err),
                    }
                }
                if let Some(settings) = &self.settings {
                    bring_to_front(settings.window);
                }
            }
            Effect::OpenSearch => match &self.search {
                Some(search) => bring_to_front(search.window),
                None => match SearchWindow::new(&self.app, &mut self.letters) {
                    Ok(search) => self.search = Some(search),
                    Err(err) => self.app.log("searchWindow", &err),
                },
            },
            Effect::OpenUrl(url) => {
                if let Err(err) = shell::open_url(&url) {
                    self.app.log("openUrl", &err);
                }
            }
            Effect::SetAutoLaunch(on) => {
                if let Err(err) = shell::start_with_windows(shell::STARTUP, on) {
                    self.app.log("autoLaunch", &err);
                }
                self.app.auto_launch = shell::starts_with_windows(shell::STARTUP);
            }
            Effect::AskUpdate { id, latest, can_install } => {
                let message = self.app.tr("dlgNewVerMsg", &[("latest", &latest), ("current", update::CURRENT_VERSION)]);
                let first = self.app.t(if can_install { "dlgBtnInstallWin" } else { "dlgBtnOpenPage" });
                let detail = self.app.t(if can_install { "dlgNewVerDetailWin" } else { "dlgBtnOpenPage" });
                let buttons = [first, self.app.t("dlgBtnReleaseNotes"), self.app.t("dlgBtnLater")];
                self.question = Some(shell::Question::ask(id, self.app.t("dlgNewVerTitle"), message, detail, buttons));
            }
            Effect::CloseUpdateQuestion => {
                if let Some(question) = self.question.take() {
                    question.close();
                }
            }
            Effect::Message { is_warning, title, message, detail } => shell::message(is_warning, title, message, detail),
            Effect::RunInstaller(file) => {
                let result = std::process::Command::new(&file).spawn().map(drop).map_err(|err| err.to_string());
                send(Event::InstallerStarted(result));
            }
            // SAFETY: plain call for our own window; WM_DESTROY ends the loop
            Effect::Quit => unsafe {
                let _ = PostMessageW(Some(self.window), WM_CLOSE, WPARAM(0), LPARAM(0));
            },
        }
    }

    fn start(&self, job: Job) {
        if let Job::PlayPause = job {
            let _ = self.play_pause.send(());
            return;
        }
        let sources = self.sources.clone();
        std::thread::spawn(move || {
            send(match job {
                Job::Lyrics { id, cancel, track, convert, bypass_cache, captions } => Event::Lyrics { id, result: guarded(|| sources.find_lyrics(&track, convert, bypass_cache, captions, &cancel)) },
                Job::Words { id, cancel, track, base, convert, bypass_cache } => Event::Words { id, result: guarded(|| sources.find_words(&track, base.as_ref(), convert, bypass_cache, &cancel)) },
                Job::Sync { id, cancel, track, lyrics, bypass_cache } => Event::Sync { id, result: guarded(|| sources.mv.resolve(&track, &lyrics, &cancel, bypass_cache)) },
                Job::UpdateCheck { by } => Event::UpdateCheck { by, result: guarded(|| update::check(&Internet::default(), update::CURRENT_VERSION)) },
                Job::Download(installer) => {
                    let folder = std::env::temp_dir();
                    Event::Downloaded(guarded(|| update::download(&Internet::default(), &installer, &folder, &mut |percent| send(Event::Downloading(percent)))))
                }
                Job::EngineStatus => Event::EngineStatus(sources.mv.engine_status()),
                Job::EngineInstall => Event::EngineInstalled(guarded(|| sources.mv.install_engine(&mut |step| send(Event::EngineStep(step))).map_err(Error::Failed)).map_err(|err| err.to_string())),
                Job::PlayPause => return,
            });
        });
    }
}

/// Lyrics come from strangers: when one of them brings a lookup down, the program must hear of an end all the same.
fn guarded<T>(work: impl FnOnce() -> std::result::Result<T, Error>) -> std::result::Result<T, Error> {
    catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|_| Err(Error::Failed("It broke down, see app-error.log".into())))
}

unsafe extern "system" fn handle(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_EVENT => with(|p| {
            while let Some(event) = MAILBOX.get().and_then(|(events, _)| events.lock().unwrap_or_else(|e| e.into_inner()).pop_front()) {
                p.app.handle(event, now_ms());
            }
        }),
        WM_TIMER if w.0 == shell::TRAY_TIMER => with(|p| p.tray.show()),
        WM_TIMER => with(|p| p.app.tick(now_ms())),
        shell::WM_TRAY if matches!(l.0 as u32 & 0xffff, WM_CONTEXTMENU | shell::NIN_SELECT | shell::NIN_KEYSELECT) => {
            let at = POINT { x: w.0 as i16 as i32, y: (w.0 >> 16) as i16 as i32 };
            shell::open_menu(window, at)
        }
        WM_HOTKEY => with(move |p| p.act(if w.0 as i32 == HOTKEY_PLAY { Action::PlayPause } else { Action::ToggleVisible })),
        WM_SHOW_SETTINGS => with(|p| p.act(Action::OpenSettings)),
        WM_DISPLAYCHANGE => with(|p| p.tray.show()),
        WM_SETTINGCHANGE => with(|p| {
            p.bar.set_calm(shell::wants_no_animations());
            p.tray.show();
        }),
        // Windows shuts down: it does not wait for the end of the message loop
        WM_ENDSESSION if w.0 != 0 => quietly(|p| p.app.close()),
        // SAFETY: our own window
        WM_CLOSE => unsafe {
            let _ = DestroyWindow(window);
        },
        // SAFETY: plain call
        WM_DESTROY => unsafe { PostQuitMessage(0) },
        // SAFETY: passes on what was received
        _ if message == taskbar_was_made() => with(|p| p.tray.show()),
        // SAFETY: passes on what was received
        _ => return unsafe { DefWindowProcW(window, message, w, l) },
    }
    LRESULT(0)
}

/// Explorer sends this when it was started again, and all icons are gone.
fn taskbar_was_made() -> u32 {
    static MESSAGE: OnceLock<u32> = OnceLock::new();
    // SAFETY: plain call
    *MESSAGE.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) })
}

/// Settings and caches, the same folder as the Electron version. Another one for trying things out.
fn data_dir() -> PathBuf {
    match std::env::var_os("LYRICSMARQUEE_DATA_DIR").filter(|dir| !dir.is_empty()) {
        Some(dir) => dir.into(),
        None => PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("lyrics-marquee"),
    }
}

/// True when the program already runs with the same folder; that one then shows its settings.
fn is_second(dir: &HSTRING) -> bool {
    let name = HSTRING::from(format!("Local\\LyricsMarquee-{}", crate::util::sha1_hex(&dir.to_string_lossy().to_lowercase())));
    // SAFETY: the mutex stays until the program ends; the strings live until the calls return
    unsafe {
        let mutex = CreateMutexW(None, false, &name);
        let exists = mutex.is_ok() && windows::Win32::Foundation::GetLastError() == ERROR_ALREADY_EXISTS;
        if exists {
            if let Ok(window) = FindWindowW(CLASS, dir) {
                let mut process = 0;
                GetWindowThreadProcessId(window, Some(&mut process));
                let _ = AllowSetForegroundWindow(process);
                let _ = PostMessageW(Some(window), WM_SHOW_SETTINGS, WPARAM(0), LPARAM(0));
            }
        }
        exists
    }
}

pub fn run() {
    let dir = data_dir();
    let log_dir = dir.clone();
    std::panic::set_hook(Box::new(move |info| log_error(&log_dir, "panic", &format!("{info}\n{}", std::backtrace::Backtrace::force_capture()))));
    if let Err(err) = try_run(dir.clone()) {
        log_error(&dir, "start", &err);
        shell::message_and_wait("LyricsMarquee", &err.to_string());
    }
}

fn try_run(dir: PathBuf) -> Result<()> {
    let title = HSTRING::from(dir.as_os_str());
    if is_second(&title) {
        return Ok(());
    }
    // SAFETY: plain calls; the window procedure is ready for messages before the program exists
    let window = unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        register_class(CLASS, handle, WNDCLASS_STYLES(0))?;
        // Not a message-only window: those do not hear that the taskbar was started again
        CreateWindowExW(WS_EX_TOOLWINDOW, CLASS, &title, WS_POPUP, 0, 0, 0, 0, None, None, None, None)?
    };
    let _ = MAILBOX.set((Default::default(), window.0 as isize));

    let mut app = App::new(Storage::new(dir.clone()), &shell::locale(), now_ms());
    app.auto_launch = shell::starts_with_windows(shell::STARTUP);
    // SAFETY: plain calls for our own window
    unsafe {
        app.shortcut_ok = RegisterHotKey(Some(window), HOTKEY_VISIBLE, MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT, 'L' as u32).is_ok();
        app.play_shortcut_ok = RegisterHotKey(Some(window), HOTKEY_PLAY, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, 'P' as u32).is_ok();
    }
    let (play_pause, requests) = channel();
    let program = Program::new(app, window, play_pause, &dir)?;
    PROGRAM.with_borrow_mut(|p| *p = Some(program));
    std::thread::spawn(move || {
        while catch_unwind(AssertUnwindSafe(|| media::watch(&requests, send))).is_err() {
            std::thread::sleep(Duration::from_secs(3)); // it is in the log; the next look may go well
        }
    });
    with(|p| {
        p.tray.show();
        p.app.start();
    });

    let mut message = MSG::default();
    // SAFETY: the usual message loop
    unsafe {
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            // Tab, Enter and Esc between the fields of the search window
            let search = read(|p| p.search.as_ref().map(|s| s.window)).flatten();
            if search.is_some_and(|search| IsDialogMessageW(search, &message).as_bool()) {
                continue;
            }
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    if let Some(mut program) = PROGRAM.with_borrow_mut(Option::take) {
        program.app.close();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs `test` with a program whose files are in `dir`; nobody looks for players or runs its message loop.
    pub fn with_program(dir: &std::path::Path, test: impl FnOnce()) {
        // SAFETY: a window without a procedure of its own, for timers and messages nobody waits for
        let window = unsafe { CreateWindowExW(WS_EX_TOOLWINDOW, w!("STATIC"), None, WS_POPUP, 0, 0, 0, 0, None, None, None, None) }.unwrap();
        let app = App::new(Storage::new(dir.into()), "en", now_ms());
        let program = Program::new(app, window, channel().0, dir).unwrap();
        PROGRAM.with_borrow_mut(|p| *p = Some(program));
        test();
        PROGRAM.with_borrow_mut(Option::take);
    }

    #[test]
    fn a_lookup_that_breaks_down_ends_as_a_failure() {
        assert!(matches!(guarded(|| -> std::result::Result<(), Error> { panic!("on purpose") }), Err(Error::Failed(_))));
        assert_eq!(guarded(|| Ok(1)), Ok(1));
    }
}

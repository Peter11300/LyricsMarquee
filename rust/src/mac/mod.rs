//! Everything that talks to macOS. The main thread owns the program and all windows; work that takes time happens on
//! others, which send an [`Event`] when they are done.

mod bar;
pub mod letters;
mod media;
mod reader;
mod scripts;
mod search_window;
mod settings_window;
mod shell;
mod shortcuts;
mod surface;
mod timer;

use crate::app::lookup::Sources;
use crate::app::{jobs, Action, App, Effect, Event, Job};
use crate::http::Internet;
use crate::storage::{log_error, Storage};
use crate::update;
use crate::util::{now_ms, sha1_hex};
use bar::Bar;
use dispatch2::DispatchQueue;
use letters::Letters;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject};
use objc2::{define_class, msg_send, sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::*;
use objc2_foundation::*;
use search_window::SearchWindow;
use settings_window::SettingsWindow;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::fs::File;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use timer::{later, Timer};

const SHORTCUT_VISIBLE: u32 = 1;
const SHORTCUT_PLAY: u32 = 2;
/// How a second start tells the first one to show its settings.
const SHOW: &str = "com.lyricsmarquee.app.show";

pub struct Program {
    app: App,
    mtm: MainThreadMarker,
    letters: Letters,
    letters_for: &'static str,
    bar: Bar,
    tray: shell::Tray,
    settings: Option<SettingsWindow>,
    search: Option<SearchWindow>,
    sources: Arc<Sources>,
    play_pause: Sender<()>,
    /// With the time it is for.
    deadline: Option<(f64, Timer)>,
}

type Task = Box<dyn FnOnce(&mut Program)>;

thread_local! {
    static PROGRAM: RefCell<Option<Program>> = const { RefCell::new(None) };
    static TASKS: RefCell<VecDeque<Task>> = const { RefCell::new(VecDeque::new()) };
}

/// Where other threads leave their events.
static MAILBOX: Mutex<VecDeque<Event>> = Mutex::new(VecDeque::new());

fn next_event() -> Option<Event> {
    MAILBOX.lock().unwrap_or_else(|e| e.into_inner()).pop_front()
}

/// From any thread.
fn send(event: Event) {
    MAILBOX.lock().unwrap_or_else(|e| e.into_inner()).push_back(event);
    DispatchQueue::main().exec_async(|| {
        with(|p| {
            while let Some(event) = next_event() {
                p.app.handle(event, now_ms());
            }
        });
    });
}

/// Runs `task` with the program and shows the outcome everywhere. macOS calls us back in the middle of our own calls;
/// then the task waits until the current one is through.
fn with(task: impl FnOnce(&mut Program) + 'static) {
    TASKS.with_borrow_mut(|tasks| tasks.push_back(Box::new(task)));
    run_tasks();
}

fn run_tasks() {
    let is_done = PROGRAM.with(|program| {
        let Ok(mut program) = program.try_borrow_mut() else { return false };
        let Some(program) = program.as_mut() else { return false };
        while let Some(task) = TASKS.with_borrow_mut(|tasks| tasks.pop_front()) {
            // One song that breaks this must not take the program away with it; what went wrong is in the log by now
            let result = catch_unwind(AssertUnwindSafe(|| {
                task(program);
                program.settle();
            }));
            if result.is_err() {
                program.bar.start_over();
            }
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
                if catch_unwind(AssertUnwindSafe(|| task(program))).is_err() {
                    program.bar.start_over();
                }
            }
        }
    });
    if TASKS.with_borrow(|tasks| !tasks.is_empty()) {
        run_tasks(); // macOS called back meanwhile
    }
}

/// `None` when the program is busy.
fn read<T>(look: impl FnOnce(&Program) -> T) -> Option<T> {
    PROGRAM.with(|program| program.try_borrow().ok()?.as_ref().map(look))
}

fn draw_bar() {
    quietly(|p| p.bar.draw(&mut p.letters));
}

impl Program {
    fn new(app: App, play_pause: Sender<()>, dir: &Path, mtm: MainThreadMarker) -> Self {
        Self {
            letters: Letters::new(app.lang()),
            letters_for: app.lang(),
            app, mtm,
            bar: Bar::new(mtm),
            tray: shell::Tray::new(mtm),
            settings: None,
            search: None,
            sources: Arc::new(Sources::new(Arc::new(Internet::default()), dir)),
            play_pause,
            deadline: None,
        }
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
            self.letters = Letters::new(self.letters_for);
        }
        if let Some(settings) = &mut self.settings {
            settings.update(&self.app, &mut self.letters);
        }
        if let Some(search) = &mut self.search {
            search.update(&self.app);
        }
        self.tray.set_tip(self.app.tooltip(), self.mtm);
        let next = self.app.next_deadline();
        if next != self.deadline.as_ref().map(|(at, _)| *at) {
            self.deadline = next.map(|at| (at, Timer::after((at - now_ms()).clamp(10.0, 1e9), tick)));
        }
        // Last, as it has the most to do: if something breaks down here, everything else is up to date
        self.bar.update(&self.app, &mut self.letters);
    }

    fn run(&mut self, effect: Effect) {
        match effect {
            Effect::Start(Job::PlayPause) => {
                let _ = self.play_pause.send(()); // that thread lives as long as the program
            }
            Effect::Start(job) => jobs::start(job, self.sources.clone(), send),
            Effect::Layout => {} // `settle` looks at the place every time
            Effect::Notice(text) => self.bar.notice(text),
            Effect::OpenSettings { first_run } => {
                let settings = self.settings.get_or_insert_with(|| SettingsWindow::new(first_run, self.mtm));
                settings.update(&self.app, &mut self.letters);
                shell::bring_to_front(&settings.window);
            }
            Effect::OpenSearch => {
                let search = self.search.get_or_insert_with(|| SearchWindow::new(&self.app, self.mtm));
                shell::bring_to_front(&search.window);
            }
            Effect::OpenUrl(url) => self.note("openUrl", shell::open_url(&url)),
            Effect::Copy(text) => shell::copy(&text),
            Effect::SetAutoLaunch(on) => {
                if let Err(err) = shell::launch_at_login(on) {
                    self.app.log("autoLaunch", &err);
                    shell::message(true, "LyricsMarquee", &err, "", &self.app.t("dlgBtnOk"), self.mtm); // in the language of the system
                }
                self.app.auto_launch = shell::launches_at_login();
            }
            Effect::AskUpdate { id, latest, can_install } => {
                let message = self.app.tr("dlgNewVerMsg", &[("latest", &latest), ("current", update::CURRENT_VERSION)]);
                let first = self.app.t(if can_install { "dlgBtnInstallMac" } else { "dlgBtnOpenPage" });
                let detail = self.app.t(if can_install { "dlgNewVerDetailMac" } else { "dlgBtnOpenPage" });
                let buttons = [first, self.app.t("dlgBtnReleaseNotes"), self.app.t("dlgBtnLater")];
                shell::ask(id, &self.app.t("dlgNewVerTitle"), &message, &detail, &buttons, self.mtm);
            }
            Effect::CloseUpdateQuestion => shell::close_question(),
            Effect::Message { is_warning, title, message, detail } => shell::message(is_warning, &title, &message, &detail, &self.app.t("dlgBtnOk"), self.mtm),
            // Opens the disk image; the program ends soon after, or the Finder could not replace it
            Effect::RunInstaller(file) => send(Event::InstallerStarted(shell::open_file(&file))),
            // Not from here: at its end the program needs itself once more
            Effect::Quit => {
                let mtm = self.mtm;
                later(move || NSApplication::sharedApplication(mtm).terminate(None));
            }
        }
    }

    fn note(&self, tag: &str, result: Result<(), String>) {
        if let Err(err) = result {
            self.app.log(tag, &err);
        }
    }
}

fn tick() {
    with(|p| {
        p.deadline = None;
        p.app.tick(now_ms());
    });
}

fn shortcut(id: u32) {
    with(move |p| p.act(if id == SHORTCUT_PLAY { Action::PlayPause } else { Action::ToggleVisible }));
}

define_class!(
    /// Hears what happens to the program as a whole.
    // SAFETY: NSObject may be subclassed, and there is no Drop
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl NSApplicationDelegate for Delegate {
        /// Opened once more, from the Finder or the Launchpad.
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn reopened(&self, _: &NSApplication, _: bool) -> bool {
            with(|p| p.act(Action::OpenSettings));
            false
        }
        #[unsafe(method(applicationDidChangeScreenParameters:))]
        fn screens_changed(&self, _: &NSNotification) {
            with(|_| {}); // `settle` looks at the place every time
        }
        #[unsafe(method(applicationWillTerminate:))]
        fn will_terminate(&self, _: &NSNotification) {
            quietly(|p| p.app.close());
            media::stop();
        }
    }

    impl Delegate {
        #[unsafe(method(show:))]
        fn show(&self, _: &AnyObject) {
            with(|p| p.act(Action::OpenSettings));
        }
        #[unsafe(method(motionChanged:))]
        fn motion_changed(&self, _: &AnyObject) {
            with(|p| p.bar.set_calm(shell::wants_no_animations()));
        }
    }
);

/// Settings and caches, the same folder as the Electron version. Another one for trying things out.
fn data_dir() -> PathBuf {
    match std::env::var_os("LYRICSMARQUEE_DATA_DIR").filter(|dir| !dir.is_empty()) {
        Some(dir) => dir.into(),
        None => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("Library/Application Support/lyrics-marquee"),
    }
}

/// Says which folder a message between two of us is about.
fn folder_id(dir: &Path) -> Retained<NSString> {
    let dir = dir.canonicalize().unwrap_or_else(|_| dir.into());
    NSString::from_str(&sha1_hex(&dir.to_string_lossy()))
}

/// Locked as long as the program runs. `None`: it runs already with the same folder, and that one now shows its settings.
fn only_one(dir: &Path) -> std::io::Result<Option<File>> {
    std::fs::create_dir_all(dir)?;
    let file = File::create(dir.join("running.lock"))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(std::fs::TryLockError::WouldBlock) => {
            // SAFETY: plain call
            unsafe { NSDistributedNotificationCenter::defaultCenter().postNotificationName_object_userInfo_deliverImmediately(&NSString::from_str(SHOW), Some(&folder_id(dir)), None, true) };
            Ok(None)
        }
        // Some network folders cannot lock anything. Better two programs than none
        Err(std::fs::TryLockError::Error(err)) => {
            log_error(dir, "lock", &err);
            Ok(Some(file))
        }
    }
}

/// The Electron version knows nothing of our lock: there would be two bars, and both would write the settings. It gets
/// a moment to save them and end.
fn end_other_version(dir: &Path) {
    let myself = NSRunningApplication::currentApplication();
    let others: Vec<_> = NSRunningApplication::runningApplicationsWithBundleIdentifier(ns_string!("com.lyricsmarquee.app")).iter().filter(|app| *app != myself).collect();
    others.iter().for_each(|app| {
        app.terminate();
    });
    let have_ended = |within: Duration| {
        let start = Instant::now();
        while !others.iter().all(|app| app.isTerminated()) {
            if start.elapsed() > within {
                return false;
            }
            // Only here macOS tells what has become of them. It returns at once when there is nothing to wait for
            NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.05));
            std::thread::sleep(Duration::from_millis(50));
        }
        true
    };
    if !have_ended(Duration::from_secs(10)) {
        // It hangs or is very busy. Its settings are safe: it swaps whole files in
        others.iter().filter(|app| !app.isTerminated()).for_each(|app| {
            app.forceTerminate();
        });
        let what = if have_ended(Duration::from_secs(5)) { "had to be stopped" } else { "did not end" };
        log_error(dir, "start", &format!("another version {what}"));
    }
}

pub fn run() {
    let dir = data_dir();
    let log_dir = dir.clone();
    std::panic::set_hook(Box::new(move |info| log_error(&log_dir, "panic", &format!("{info}\n{}", std::backtrace::Backtrace::force_capture()))));
    let mtm = MainThreadMarker::new().expect("called by main");
    match only_one(&dir) {
        Ok(Some(_lock)) => {
            // Something tried out in a folder of its own leaves the installed one alone
            if std::env::var_os("LYRICSMARQUEE_DATA_DIR").is_none() {
                end_other_version(&dir);
            }
            run_with(&dir, mtm);
        }
        Ok(None) => {}
        Err(err) => {
            log_error(&dir, "start", &err);
            shell::message_and_wait(&err.to_string());
        }
    }
}

/// Again and again, as long as it breaks down. That is in the log, and the next time may go well.
fn on_its_own(work: impl Fn() + Send + 'static) {
    std::thread::spawn(move || {
        while catch_unwind(AssertUnwindSafe(&work)).is_err() {
            std::thread::sleep(Duration::from_secs(3));
        }
    });
}

/// Returns what presses play / pause.
fn watch_players() -> Sender<()> {
    let ((wake, wakes), (press, presses)) = (channel(), channel());
    let heard = media::listen_always(wake.clone());
    let last = media::Last::default();
    let seen = last.clone();
    on_its_own(move || media::watch(&wakes, &heard, &seen, send));
    on_its_own(move || media::play_and_pause(&presses, &last, &wake, send));
    press
}

fn run_with(dir: &Path, mtm: MainThreadMarker) {
    let ns_app = NSApplication::sharedApplication(mtm);
    ns_app.setActivationPolicy(NSApplicationActivationPolicy::Accessory); // no place in the Dock
    // SAFETY: the usual way to make an object
    let delegate: Retained<Delegate> = unsafe { msg_send![Delegate::alloc(mtm), init] };
    ns_app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    shell::main_menu(mtm);
    // SAFETY: the methods exist, and the delegate lives until the program ends
    unsafe {
        NSDistributedNotificationCenter::defaultCenter().addObserver_selector_name_object_suspensionBehavior(
            &delegate, sel!(show:), Some(&NSString::from_str(SHOW)), Some(&folder_id(dir)), NSNotificationSuspensionBehavior::DeliverImmediately,
        );
        NSWorkspace::sharedWorkspace().notificationCenter().addObserver_selector_name_object(&delegate, sel!(motionChanged:), Some(NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification), None);
    }
    // While the bar is hidden macOS would let the program sleep, and the next song would be noticed late
    let _awake = NSProcessInfo::processInfo().beginActivityWithOptions_reason(NSActivityOptions::UserInitiatedAllowingIdleSystemSleep, ns_string!("shows the lyrics of what is playing"));

    let mut app = App::new(Storage::new(dir.into()), &shell::locale(), now_ms());
    app.auto_launch = shell::launches_at_login();
    app.media_control = Some(media::media_control().is_some());
    shortcuts::listen(shortcut);
    app.shortcut_ok = shortcuts::register(SHORTCUT_VISIBLE, shortcuts::KEY_L, shortcuts::COMMAND | shortcuts::SHIFT);
    app.play_shortcut_ok = shortcuts::register(SHORTCUT_PLAY, shortcuts::KEY_P, shortcuts::COMMAND | shortcuts::OPTION);
    let program = Program::new(app, watch_players(), dir, mtm);
    PROGRAM.with_borrow_mut(|p| *p = Some(program));
    with(|p| p.app.start());
    ns_app.run(); // `terminate` ends the process
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_one_with_the_same_folder_is_noticed() {
        let dir = crate::user_file::tests::TempDir::new();
        let first = only_one(&dir.0).unwrap();
        assert!(first.is_some());
        assert!(only_one(&dir.0).unwrap().is_none());
        let other = crate::user_file::tests::TempDir::new();
        assert!(only_one(&other.0).unwrap().is_some());
        drop(first);
        assert!(only_one(&dir.0).unwrap().is_some(), "the first one has ended");
    }
}

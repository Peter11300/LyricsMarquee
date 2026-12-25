//! The parts of macOS around the windows: menu bar, menus, screens, shortcuts, questions, launch at login.

use super::timer::later;
use super::{media, read, send, shortcuts, with};
use crate::app::menu::{Item, Mark};
use crate::app::{Action, Event};
use crate::appearance::Rgb;
use crate::geometry::{Rect, Screen, Screens};
use crate::paint::{paint, png, Canvas};
use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2::{define_class, msg_send, sel, AnyThread, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::*;
use objc2_foundation::*;
use objc2_service_management::{SMAppService, SMAppServiceStatus};
use std::cell::RefCell;

// ---- Screens ----

fn height_of_first(mtm: MainThreadMarker) -> f64 {
    NSScreen::screens(mtm).firstObject().map_or(0.0, |s| s.frame().size.height)
}

/// macOS counts from the lower left corner of the first screen upwards, this program from the upper left one down.
fn turned(r: Rect, height: f64) -> Rect {
    Rect { y: height - r.bottom(), ..r }
}

pub fn to_screen(r: Rect, mtm: MainThreadMarker) -> NSRect {
    let r = turned(r, height_of_first(mtm));
    NSRect::new(NSPoint::new(r.x, r.y), NSSize::new(r.width, r.height))
}

pub fn from_screen(r: NSRect, mtm: MainThreadMarker) -> Rect {
    turned(Rect { x: r.origin.x, y: r.origin.y, width: r.size.width, height: r.size.height }, height_of_first(mtm))
}

pub fn mouse() -> (f64, f64) {
    let at = NSEvent::mouseLocation();
    (at.x, MainThreadMarker::new().map_or(0.0, height_of_first) - at.y)
}

/// In points, which are the same size on all screens; how many pixels they have only matters for drawing.
pub fn screens(mtm: MainThreadMarker) -> Screens {
    let list: Vec<Screen> = NSScreen::screens(mtm).iter().map(|s| Screen { all: from_screen(s.frame(), mtm), work: from_screen(s.visibleFrame(), mtm), scale: 1.0 }).collect();
    if list.is_empty() {
        // Nothing is connected right now (remote desktop, sleeping)
        let all = Rect { x: 0.0, y: 0.0, width: 1280.0, height: 720.0 };
        return Screens(vec![Screen { all, work: all, scale: 1.0 }]);
    }
    Screens(list)
}

/// Pixels in a point on the screen with the middle of `rect`.
pub fn scale_at(rect: Rect, mtm: MainThreadMarker) -> f64 {
    let all = screens(mtm);
    let near = all.around(rect).all;
    NSScreen::screens(mtm).iter().find(|s| from_screen(s.frame(), mtm) == near).map_or(1.0, |s| s.backingScaleFactor())
}

/// Language the user prefers, like "zh-Hant-TW".
pub fn locale() -> String {
    NSLocale::preferredLanguages().firstObject().map_or("en".into(), |l| l.to_string())
}

pub fn wants_no_animations() -> bool {
    NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

// ---- Menus ----

/// What the entries of the menu that is open mean, by their tag.
#[derive(Clone)]
enum Choice {
    Act(Action),
    /// "" = the font of the system
    Font(String),
}

thread_local! {
    static CHOICES: RefCell<Vec<Choice>> = const { RefCell::new(Vec::new()) };
    static DIALOGS: RefCell<Vec<Dialog>> = const { RefCell::new(Vec::new()) };
    static TARGET: Retained<Target> = {
        let mtm = MainThreadMarker::new().expect("menus belong to the main thread");
        // SAFETY: the usual way to make an object
        unsafe { msg_send![Target::alloc(mtm), init] }
    };
}

define_class!(
    /// Hears about menus and buttons.
    // SAFETY: NSObject may be subclassed, and there is no Drop
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    pub struct Target;

    unsafe impl NSObjectProtocol for Target {}

    unsafe impl NSMenuDelegate for Target {
        /// The menu is about to open: it shows how things are now.
        #[unsafe(method(menuNeedsUpdate:))]
        fn menu_needs_update(&self, menu: &NSMenu) {
            let is_there = media::media_control().is_some();
            let is_on = launches_at_login(); // also switched in the System Settings
            with(move |p| {
                p.app.media_control = Some(is_there);
                p.app.auto_launch = is_on;
            });
            if let Some(items) = read(|p| p.app.menu()) {
                CHOICES.take();
                menu.removeAllItems();
                fill(menu, items);
            }
        }
        #[unsafe(method(menuWillOpen:))]
        fn menu_will_open(&self, _: &NSMenu) {
            shortcuts::pause();
        }
        #[unsafe(method(menuDidClose:))]
        fn menu_did_close(&self, _: &NSMenu) {
            shortcuts::resume().into_iter().for_each(super::shortcut_lost);
        }
    }

    impl Target {
        #[unsafe(method(chosen:))]
        fn chosen(&self, item: &NSMenuItem) {
            let choice = CHOICES.with_borrow(|all| all.get(item.tag() as usize).cloned());
            match choice {
                Some(Choice::Act(action)) => with(move |p| p.act(action)),
                Some(Choice::Font(name)) => super::settings_window::set_font(name),
                None => {}
            }
        }
        #[unsafe(method(answered:))]
        fn answered(&self, button: &NSButton) {
            answer(button);
        }
    }
);

fn entry(title: &str, tag: Option<usize>, mtm: MainThreadMarker) -> Retained<NSMenuItem> {
    // SAFETY: `chosen:` exists on the target, which lives as long as the thread
    unsafe {
        let item = NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &NSString::from_str(title), tag.map(|_| sel!(chosen:)), ns_string!(""));
        if let Some(tag) = tag {
            item.setTag(tag as isize);
            TARGET.with(|target| item.setTarget(Some(target)));
        }
        item
    }
}

fn add_choice(choice: Choice) -> usize {
    CHOICES.with_borrow_mut(|all| {
        all.push(choice);
        all.len() - 1
    })
}

/// Those that write nothing have characters of their own in menus.
fn menu_key(name: &str) -> String {
    let named = [
        ("↑", 0xf700), ("↓", 0xf701), ("←", 0xf702), ("→", 0xf703), ("Home", 0xf729), ("End", 0xf72b), ("PageUp", 0xf72c), ("PageDown", 0xf72d), ("Space", 0x20),
    ];
    let special = named.into_iter().find(|(n, _)| *n == name).map(|(_, code)| code);
    let code = special.or_else(|| name.strip_prefix('F')?.parse::<u32>().ok().map(|n| 0xf703 + n));
    code.and_then(char::from_u32).map_or_else(|| name.to_lowercase(), String::from) // a capital letter would mean Shift once more
}

/// "⇧⌘L" as macOS wants it. It draws them at the right end of the menu.
fn keys_of(shortcut: &str) -> (String, NSEventModifierFlags) {
    let mut modifiers = NSEventModifierFlags::empty();
    let key = shortcut.trim_start_matches(|c| {
        let modifier = match c {
            '⌘' => NSEventModifierFlags::Command,
            '⇧' => NSEventModifierFlags::Shift,
            '⌥' => NSEventModifierFlags::Option,
            '⌃' => NSEventModifierFlags::Control,
            _ => return false,
        };
        modifiers |= modifier;
        true
    });
    (menu_key(key), modifiers)
}

fn fill(menu: &NSMenu, items: Vec<Item>) {
    let mtm = menu.mtm();
    menu.setAutoenablesItems(false);
    for item in items {
        let new = match item {
            Item::Separator => NSMenuItem::separatorItem(mtm),
            Item::Label(text) => {
                let item = entry(&text, None, mtm);
                item.setEnabled(false);
                item
            }
            Item::Submenu { text, items } => {
                let (item, sub) = (entry(&text, None, mtm), NSMenu::new(mtm));
                fill(&sub, items);
                item.setSubmenu(Some(&sub));
                item
            }
            Item::Entry { text, shortcut, mark, is_enabled, action } => {
                let item = entry(&text, Some(add_choice(Choice::Act(action))), mtm);
                let (key, modifiers) = keys_of(&shortcut);
                item.setKeyEquivalent(&NSString::from_str(&key));
                item.setKeyEquivalentModifierMask(modifiers);
                item.setEnabled(is_enabled);
                if matches!(mark, Mark::Radio(true) | Mark::Check(true)) {
                    item.setState(NSControlStateValueOn);
                }
                item
            }
        };
        menu.addItem(&new);
    }
}

/// Waits for the user, so nothing may be borrowed meanwhile. Typing finds a name.
pub fn choose_font(view: &NSView, at: NSPoint, system: &str, names: &[String], current: &str) {
    CHOICES.take();
    let mtm = view.mtm();
    let menu = NSMenu::new(mtm);
    let mut chosen = None;
    for (title, name) in std::iter::once((system, "")).chain(names.iter().map(|n| (n.as_str(), n.as_str()))) {
        let item = entry(title, Some(add_choice(Choice::Font(name.into()))), mtm);
        if name == current {
            item.setState(NSControlStateValueOn);
            chosen = Some(item.clone());
        }
        menu.addItem(&item);
    }
    menu.popUpMenuPositioningItem_atLocation_inView(chosen.as_deref(), at, Some(view));
}

/// Never seen, as the program has no place in the Dock, but it is where Cmd+C, Cmd+V, Cmd+W, Cmd+Q and Cmd+comma come from.
pub fn main_menu(mtm: MainThreadMarker) {
    let bar = NSMenu::new(mtm);
    let groups: [&[(objc2::runtime::Sel, &str)]; 3] = [
        &[(sel!(openSettings:), ","), (sel!(terminate:), "q")], // the first one is for the delegate
        &[(sel!(undo:), "z"), (sel!(redo:), "Z"), (sel!(cut:), "x"), (sel!(copy:), "c"), (sel!(paste:), "v"), (sel!(selectAll:), "a")],
        &[(sel!(performClose:), "w"), (sel!(performMiniaturize:), "m")],
    ];
    for group in groups {
        let (holder, menu) = (NSMenuItem::new(mtm), NSMenu::new(mtm));
        for (action, key) in group {
            // SAFETY: without a target it goes to whatever has the keyboard and knows the action
            let item = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), ns_string!(""), Some(*action), &NSString::from_str(key)) };
            menu.addItem(&item);
        }
        holder.setSubmenu(Some(&menu));
        bar.addItem(&holder);
    }
    NSApplication::sharedApplication(mtm).setMainMenu(Some(&bar));
}

// ---- The icon in the menu bar ----

/// Two eighth notes; macOS gives them the colour that can be seen.
fn note_icon() -> Option<Retained<NSImage>> {
    const POINTS: f64 = 18.0;
    let size = 2 * POINTS as usize;
    let mut pixels = vec![0u32; size * size];
    Canvas { width: size, height: size, pixels: &mut pixels }.note(paint(Rgb(0, 0, 0), 1.0));
    let image = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(&png(size, size, &pixels)))?;
    image.setSize(NSSize::new(POINTS, POINTS));
    image.setTemplate(true);
    Some(image)
}

pub struct Tray {
    item: Retained<NSStatusItem>,
    tip: String,
}

impl Tray {
    pub fn new(mtm: MainThreadMarker) -> Self {
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSSquareStatusItemLength);
        let menu = NSMenu::new(mtm);
        TARGET.with(|target| menu.setDelegate(Some(ProtocolObject::from_ref(&**target))));
        item.setMenu(Some(&menu));
        if let Some(button) = item.button(mtm) {
            match note_icon() {
                Some(icon) => button.setImage(Some(&icon)),
                None => button.setTitle(ns_string!("♫")),
            }
            button.setAccessibilityLabel(Some(ns_string!("LyricsMarquee")));
        }
        Self { item, tip: String::new() }
    }

    pub fn set_tip(&mut self, tip: String, mtm: MainThreadMarker) {
        if self.tip != tip {
            if let Some(button) = self.item.button(mtm) {
                button.setToolTip(Some(&NSString::from_str(&tip)));
            }
            self.tip = tip;
        }
    }
}

// ---- Launch at login ----

pub fn launches_at_login() -> bool {
    // SAFETY: plain calls
    unsafe { SMAppService::mainAppService().status() == SMAppServiceStatus::Enabled }
}

pub fn launch_at_login(on: bool) -> Result<(), String> {
    // SAFETY: plain calls
    unsafe {
        let service = SMAppService::mainAppService();
        let result = if on { service.registerAndReturnError() } else { service.unregisterAndReturnError() };
        if on && service.status() == SMAppServiceStatus::RequiresApproval {
            SMAppService::openSystemSettingsLoginItems(); // the user has switched it off there, and only there it goes on
            return Ok(());
        }
        result.map_err(|err| err.localizedDescription().to_string())
    }
}

// ---- Questions, links, clipboard ----

/// Only addresses of web pages: everything else could start a program.
pub fn open_url(url: &str) -> Result<(), String> {
    let address = Some(url).filter(|url| url.starts_with("https://")).and_then(|url| NSURL::URLWithString(&NSString::from_str(url))).ok_or("not a web address")?;
    if NSWorkspace::sharedWorkspace().openURL(&address) { Ok(()) } else { Err("no browser took it".into()) }
}

pub fn open_file(file: &std::path::Path) -> Result<(), String> {
    let address = NSURL::fileURLWithPath(&NSString::from_str(&file.to_string_lossy()));
    if NSWorkspace::sharedWorkspace().openURL(&address) { Ok(()) } else { Err(format!("{} could not be opened", file.display())) }
}

pub fn copy(text: &str) {
    let board = NSPasteboard::generalPasteboard();
    board.clearContents();
    // SAFETY: a name of the system
    board.setString_forType(&NSString::from_str(text), unsafe { NSPasteboardTypeString });
}

pub fn bring_to_front(window: &NSWindow) {
    let app = NSApplication::sharedApplication(window.mtm());
    #[allow(deprecated)] // the new one only asks, and is refused when the user clicked on the menu bar
    app.activateIgnoringOtherApps(true);
    window.makeKeyAndOrderFront(None);
}

/// Stays open without stopping anything else: the lyrics go on, and so do all other windows.
struct Dialog {
    alert: Retained<NSAlert>,
    question: Option<u64>,
}

fn alert(is_warning: bool, message: &str, detail: &str, buttons: &[String], mtm: MainThreadMarker) -> Retained<NSAlert> {
    let alert = NSAlert::new(mtm);
    alert.setAlertStyle(if is_warning { NSAlertStyle::Warning } else { NSAlertStyle::Informational });
    alert.setMessageText(&NSString::from_str(message));
    alert.setInformativeText(&NSString::from_str(detail));
    for title in buttons {
        alert.addButtonWithTitle(&NSString::from_str(title));
    }
    alert
}

fn open_dialog(alert: Retained<NSAlert>, title: &str, question: Option<u64>) {
    for (i, button) in alert.buttons().iter().enumerate() {
        button.setTag(i as isize);
        // SAFETY: `answered:` exists on the target, which lives as long as the thread
        unsafe {
            TARGET.with(|target| button.setTarget(Some(target)));
            button.setAction(Some(sel!(answered:)));
        }
        if i == 2 {
            button.setKeyEquivalent(ns_string!("\u{1b}")); // Esc: later
        }
    }
    alert.layout();
    let window = alert.window();
    window.setTitle(&NSString::from_str(title));
    window.setLevel(NSFloatingWindowLevel);
    window.center();
    DIALOGS.with_borrow_mut(|all| all.push(Dialog { alert, question }));
    bring_to_front(&window);
}

fn answer(button: &NSButton) {
    let window = button.window();
    let dialog = DIALOGS.with_borrow_mut(|all| {
        let at = all.iter().position(|d| Some(d.alert.window()) == window)?;
        Some(all.swap_remove(at))
    });
    if let Some(dialog) = dialog {
        dialog.alert.window().orderOut(None);
        if let Some(id) = dialog.question {
            send(Event::UpdateAnswer { id, choice: button.tag() as u32 });
        }
        later(move || drop(dialog)); // its button is still in the middle of its own work
    }
}

pub fn message(is_warning: bool, title: &str, message: &str, detail: &str, ok: &str, mtm: MainThreadMarker) {
    // The button macOS adds by itself is not among `buttons`, so nothing would hear it
    open_dialog(alert(is_warning, message, detail, &[ok.into()], mtm), title, None);
}

pub fn ask(id: u64, title: &str, message: &str, detail: &str, buttons: &[String; 3], mtm: MainThreadMarker) {
    open_dialog(alert(false, message, detail, buttons, mtm), title, Some(id));
}

pub fn close_question() {
    DIALOGS.with_borrow_mut(|all| {
        all.retain(|d| {
            if d.question.is_some() {
                d.alert.window().orderOut(None);
            }
            d.question.is_none()
        });
    });
}

/// For the end of a program that could not start.
pub fn message_and_wait(message: &str) {
    if let Some(mtm) = MainThreadMarker::new() {
        alert(true, "LyricsMarquee", message, &[], mtm).runModal();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_are_turned_and_turned_back() {
        // A second screen above the first one
        let above = Rect { x: 100.0, y: 1107.0, width: 1920.0, height: 1080.0 };
        assert_eq!(turned(above, 1107.0), Rect { y: -1080.0, ..above });
        assert_eq!(turned(turned(above, 1107.0), 1107.0), above);
    }

    #[test]
    fn shortcuts_are_what_macos_shows() {
        use NSEventModifierFlags as Keys;
        assert_eq!(keys_of("⇧⌘L"), ("l".into(), Keys::Shift | Keys::Command));
        assert_eq!(keys_of("⌥⌘P"), ("p".into(), Keys::Option | Keys::Command));
        assert_eq!(keys_of("⌘,"), (",".into(), Keys::Command));
        assert_eq!(keys_of("⌃⌥F9"), ("\u{f70c}".into(), Keys::Control | Keys::Option));
        assert_eq!(keys_of("⌃⌥F"), ("f".into(), Keys::Control | Keys::Option));
        assert_eq!((keys_of("⌥⌘PageDown").0, keys_of("⌥⌘←").0), ("\u{f72d}".into(), "\u{f702}".into()));
        assert_eq!(keys_of(""), (String::new(), Keys::empty()));
    }

    #[test]
    fn only_web_pages_are_opened() {
        for bad in ["file:///Applications", "http://example.com", ""] {
            assert!(open_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_note_is_an_image() {
        assert!(note_icon().is_some());
        assert!(!locale().is_empty());
    }
}

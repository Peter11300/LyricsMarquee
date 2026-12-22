//! The window to look for a song by hand. Its fields and buttons are those of macOS, so every way to enter Chinese works.

use super::settings_window::{darken, new_window};
use super::timer::{later, Timer};
use super::{read, shell, with, Program};
use crate::app::{App, LyricsStatus};
use crate::appearance::Rgb;
use crate::geometry::Rect;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject};
use objc2::{define_class, msg_send, sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::*;
use objc2_foundation::*;

const WIDTH: f64 = 424.0;
const EDGE: f64 = 22.0;
const CLOSE_AFTER_MS: f64 = 1600.0; // long enough to read the message
const LONGEST: usize = 200;

define_class!(
    /// Holds the fields and hears about the buttons.
    // SAFETY: NSView may be subclassed, and there is no Drop
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    struct SearchView;

    unsafe impl NSObjectProtocol for SearchView {}

    unsafe impl NSWindowDelegate for SearchView {
        #[unsafe(method(windowWillClose:))]
        fn will_close(&self, _: &NSNotification) {
            with(|p| {
                let search = p.search.take();
                later(move || drop(search)); // macOS is still busy with the window
            });
        }
    }

    impl SearchView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }
        #[unsafe(method(search:))]
        fn search(&self, _: &AnyObject) {
            with(submit);
        }
        #[unsafe(method(close:))]
        fn close(&self, _: &AnyObject) {
            close();
        }
    }
);

pub struct SearchWindow {
    pub window: Retained<NSWindow>,
    view: Retained<SearchView>,
    heading: Retained<NSTextField>,
    intro: Retained<NSTextField>,
    labels: [Retained<NSTextField>; 2],
    fields: [Retained<NSTextField>; 2],
    /// Close, search
    buttons: [Retained<NSButton>; 2],
    status: Retained<NSTextField>,
    /// The search was started here, and its end was not seen yet.
    is_waiting: bool,
    /// The song that is playing was offered.
    is_filled: bool,
    lang: &'static str,
    closing: Option<Timer>,
}

fn set_text(field: &NSTextField, text: &str) {
    field.setStringValue(&NSString::from_str(text));
}

fn text_of(field: &NSTextField) -> String {
    let text: String = field.stringValue().to_string().chars().take(LONGEST).collect();
    text.trim().to_string()
}

fn color(c: Rgb) -> Retained<NSColor> {
    let part = |v: u8| v as f64 / 255.0;
    NSColor::colorWithSRGBRed_green_blue_alpha(part(c.0), part(c.1), part(c.2), 1.0)
}

/// Nothing is borrowed while it closes, as that calls back.
fn close() {
    if let Some(Some(window)) = read(|p| p.search.as_ref().map(|s| s.window.clone())) {
        window.close();
    }
}

impl SearchWindow {
    pub fn new(app: &App, mtm: MainThreadMarker) -> Self {
        let window = new_window(NSWindowStyleMask::empty(), mtm);
        darken(&window, crate::panel::BACK);
        window.setLevel(NSFloatingWindowLevel);
        // SAFETY: the usual way to make a view
        let view: Retained<SearchView> = unsafe { msg_send![SearchView::alloc(mtm), initWithFrame: NSRect::ZERO] };
        let text = |size: f64, weight: f64, c: Rgb| {
            let label = NSTextField::wrappingLabelWithString(ns_string!(""), mtm);
            label.setFont(Some(&NSFont::systemFontOfSize_weight(size, weight)));
            label.setTextColor(Some(&color(c)));
            label.setSelectable(false);
            view.addSubview(&label);
            label
        };
        let (light, muted) = (Rgb(0xf1, 0xf5, 0xf9), Rgb(0xcb, 0xd5, 0xe1));
        // SAFETY: weights of the system
        let (regular, bold) = unsafe { (NSFontWeightRegular, NSFontWeightSemibold) };
        let (heading, intro) = (text(17.0, bold, light), text(12.0, regular, muted));
        let labels = [text(12.0, regular, muted), text(12.0, regular, muted)];
        let fields = [(); 2].map(|()| {
            let field = NSTextField::textFieldWithString(ns_string!(""), mtm);
            field.setFont(Some(&NSFont::systemFontOfSize(13.0)));
            field.setBezelStyle(NSTextFieldBezelStyle::RoundedBezel);
            if let Some(cell) = field.cell() {
                cell.setScrollable(true); // one line, however long
            }
            view.addSubview(&field);
            field
        });
        // SAFETY: both methods exist on the view, which lives as long as its buttons
        let buttons = [(sel!(close:), "\u{1b}"), (sel!(search:), "\r")].map(|(action, key)| unsafe {
            let button = NSButton::buttonWithTitle_target_action(ns_string!(""), Some(&view), Some(action), mtm);
            button.setKeyEquivalent(&NSString::from_str(key)); // Esc and Enter
            view.addSubview(&button);
            button
        });
        let status = text(12.0, regular, crate::panel::ACCENT);
        window.setContentView(Some(&view));
        window.setDelegate(Some(ProtocolObject::from_ref(&*view)));
        window.setInitialFirstResponder(Some(&fields[0]));
        let mut new = Self { window, view, heading, intro, labels, fields, buttons, status, is_waiting: false, is_filled: false, lang: "", closing: None };
        new.update(app);
        new
    }

    fn arrange(&mut self, app: &App) {
        let width = WIDTH - 2.0 * EDGE;
        let place = |view: &NSView, x: f64, y: f64, w: f64, h: f64| view.setFrame(NSRect::new(NSPoint::new(x, y), NSSize::new(w, h)));
        let height_of = |label: &NSTextField| label.sizeThatFits(NSSize::new(width, 1000.0)).height.ceil();
        let mut y = 6.0;
        for (label, gap) in [(&self.heading, 6.0), (&self.intro, 14.0)] {
            let h = height_of(label);
            place(label, EDGE, y, width, h);
            y += h + gap;
        }
        for (label, field) in self.labels.iter().zip(&self.fields) {
            let h = height_of(label);
            place(label, EDGE, y, width, h);
            y += h + 4.0;
            let h = field.intrinsicContentSize().height.max(24.0);
            place(field, EDGE, y, width, h);
            y += h + 12.0;
        }
        let mut right = EDGE + width;
        for button in self.buttons.iter().rev() {
            let size = button.intrinsicContentSize();
            let w = size.width.max(80.0);
            place(button, right - w, y, w, size.height);
            right -= w + 8.0;
        }
        y += self.buttons[1].intrinsicContentSize().height + 10.0;
        // Room for the longest of its texts, so nothing moves later
        let now = self.status.stringValue();
        let h = ["searchFound", "searchNotFound", "searchError"].into_iter().map(|key| {
            set_text(&self.status, &app.t(key));
            height_of(&self.status)
        }).fold(0.0, f64::max);
        self.status.setStringValue(&now);
        place(&self.status, EDGE, y, width, h);
        y += h + 16.0;

        let mtm = self.window.mtm();
        let bars = self.window.frameRectForContentRect(NSRect::ZERO).size.height;
        let work = shell::screens(mtm).0[0].work;
        let before = shell::from_screen(self.window.frame(), mtm);
        let (x, top) = if self.window.isVisible() { (before.x, before.y) } else { (work.x + (work.width - WIDTH) / 2.0, work.y + (work.height - y - bars) / 2.0) };
        self.window.setFrame_display(shell::to_screen(Rect { x: x.round(), y: top.round(), width: WIDTH, height: y + bars }, mtm), true);
    }

    fn say(&self, app: &App, key: &str, is_error: bool) {
        let text = app.t(key);
        self.status.setTextColor(Some(&color(if is_error { Rgb(0xfd, 0xba, 0x74) } else { crate::panel::ACCENT })));
        set_text(&self.status, &text);
        // Said by VoiceOver; the keyboard is somewhere else
        // SAFETY: names of the system, with the values they ask for
        unsafe {
            let text = NSString::from_str(&text);
            let details = NSDictionary::<NSString, AnyObject>::from_slices(&[NSAccessibilityAnnouncementKey], &[&*text as &AnyObject]);
            NSAccessibilityPostNotificationWithUserInfo(&self.window, NSAccessibilityAnnouncementRequestedNotification, Some(&details));
        }
    }

    pub fn update(&mut self, app: &App) {
        if self.lang != app.lang() {
            self.lang = app.lang();
            self.window.setTitle(&NSString::from_str(&app.t("searchWindowTitle")));
            for (label, key) in [(&self.heading, "searchHeading"), (&self.intro, "searchIntro"), (&self.labels[0], "searchTitleLabel"), (&self.labels[1], "searchArtistLabel")] {
                set_text(label, &app.t(key));
            }
            for (button, key) in self.buttons.iter().zip(["searchClose", "searchSubmit"]) {
                button.setTitle(&NSString::from_str(&app.t(key)));
            }
            for (field, (hint, label)) in self.fields.iter().zip([("searchTitlePh", "searchTitleLabel"), ("searchArtistPh", "searchArtistLabel")]) {
                field.setPlaceholderString(Some(&NSString::from_str(&app.t(hint))));
                field.setAccessibilityLabel(Some(&NSString::from_str(&app.t(label))));
            }
            self.arrange(app);
        }
        // Start from the song that is playing, so a wrong guess only needs a correction
        if let Some(track) = app.shown_track().filter(|_| !self.is_filled) {
            self.is_filled = true;
            if self.fields.iter().all(|f| text_of(f).is_empty()) {
                set_text(&self.fields[0], &track.title);
                set_text(&self.fields[1], &track.artist);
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
        self.buttons[1].setEnabled(true);
        if key == "searchFound" {
            self.closing = Some(Timer::after(CLOSE_AFTER_MS, close));
        }
    }
}

impl Drop for SearchWindow {
    fn drop(&mut self) {
        self.window.setDelegate(None);
        // SAFETY: nobody hears the buttons any more
        self.buttons.iter().for_each(|button| unsafe { button.setTarget(None) });
        self.view.removeFromSuperview();
    }
}

fn submit(p: &mut Program) {
    let Some(s) = &mut p.search else { return };
    if s.is_waiting {
        return;
    }
    let [title, artist] = s.fields.each_ref().map(|f| text_of(f));
    if !p.app.search_by_hand(&title, &artist, crate::util::now_ms()) {
        s.say(&p.app, "searchNeedTitle", true);
        return;
    }
    s.is_waiting = true;
    s.closing = None;
    s.say(&p.app, "searchSearching", false);
    s.buttons[1].setEnabled(false);
}

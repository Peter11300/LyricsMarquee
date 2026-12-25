//! The window to choose other lyrics: another version, or a file. Its fields and buttons are those of macOS, so every way
//! to enter Chinese works, and so do the keyboard and VoiceOver.

use super::settings_window::{darken, new_window};
use super::timer::later;
use super::{read, shell, with, Program};
use crate::app::{App, Fields, Row};
use crate::appearance::Rgb;
use crate::geometry::Rect;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject};
use objc2::{define_class, msg_send, sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::*;
use objc2_foundation::*;

const WIDTH: f64 = 424.0;
const EDGE: f64 = 22.0;
const LIST_HEIGHT: f64 = 196.0;
const ROW: f64 = 24.0;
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
                p.app.close_picking();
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
        #[unsafe(method(importFile:))]
        fn import_file(&self, _: &AnyObject) {
            import(self.mtm());
        }
        #[unsafe(method(useVersion:))]
        fn use_version(&self, entry: &NSButton) {
            let row = entry.tag() as usize;
            with(move |p| p.app.use_version(row, crate::util::now_ms()));
        }
    }
);

pub struct SearchWindow {
    pub window: Retained<NSWindow>,
    view: Retained<SearchView>,
    heading: Retained<NSTextField>,
    intro: Retained<NSTextField>,
    /// Which song the lyrics are for
    song: Retained<NSTextField>,
    shown_song: String,
    labels: [Retained<NSTextField>; 2],
    fields: [Retained<NSTextField>; 2],
    filled: Fields,
    /// Close, search, import
    buttons: [Retained<NSButton>; 3],
    list_label: Retained<NSTextField>,
    scroller: Retained<NSScrollView>,
    /// Holds one button for each entry; macOS sees to it that only one of them is on.
    list: Retained<SearchView>,
    entries: Vec<Retained<NSButton>>,
    rows: Vec<Row>,
    status: Retained<NSTextField>,
    /// The numbers of what is shown already.
    revision: u64,
    said: u64,
    lang: &'static str,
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
        let [view, list]: [Retained<SearchView>; 2] = [(); 2].map(|()| unsafe { msg_send![SearchView::alloc(mtm), initWithFrame: NSRect::ZERO] });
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
        let (heading, intro, song) = (text(17.0, bold, light), text(12.0, regular, muted), text(12.0, bold, light));
        song.setUsesSingleLineMode(true);
        song.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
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
        // SAFETY: the methods exist on the view, which lives as long as its buttons
        let buttons = [(sel!(close:), "\u{1b}"), (sel!(search:), "\r"), (sel!(importFile:), "")].map(|(action, key)| unsafe {
            let button = NSButton::buttonWithTitle_target_action(ns_string!(""), Some(&view), Some(action), mtm);
            button.setKeyEquivalent(&NSString::from_str(key)); // Esc and Enter
            view.addSubview(&button);
            button
        });
        let list_label = text(12.0, regular, muted);
        let scroller = NSScrollView::new(mtm);
        scroller.setHasVerticalScroller(true);
        scroller.setAutohidesScrollers(true);
        scroller.setBorderType(NSBorderType::BezelBorder);
        scroller.setDocumentView(Some(&list));
        view.addSubview(&scroller);
        let status = text(12.0, regular, crate::panel::ACCENT);
        window.setContentView(Some(&view));
        window.setDelegate(Some(ProtocolObject::from_ref(&*view)));
        window.setInitialFirstResponder(Some(&fields[0]));
        let mut new = Self {
            window, view, heading, intro, song, shown_song: String::new(), labels, fields, filled: Fields::default(), buttons, list_label, scroller, list, entries: vec![], rows: vec![], status,
            revision: 0, said: app.picking_message().0, lang: "",
        };
        new.update(app);
        new
    }

    fn arrange(&mut self, app: &App) {
        let width = WIDTH - 2.0 * EDGE;
        let place = |view: &NSView, x: f64, y: f64, w: f64, h: f64| view.setFrame(NSRect::new(NSPoint::new(x, y), NSSize::new(w, h)));
        let height_of = |label: &NSTextField| label.sizeThatFits(NSSize::new(width, 1000.0)).height.ceil();
        let mut y = 6.0;
        for (label, gap) in [(&self.heading, 6.0), (&self.intro, 10.0)] {
            let h = height_of(label);
            place(label, EDGE, y, width, h);
            y += h + gap;
        }
        place(&self.song, EDGE, y, width, 18.0);
        y += 18.0 + 12.0;
        for (label, field) in self.labels.iter().zip(&self.fields) {
            let h = height_of(label);
            place(label, EDGE, y, width, h);
            y += h + 4.0;
            let h = field.intrinsicContentSize().height.max(24.0);
            place(field, EDGE, y, width, h);
            y += h + 12.0;
        }
        let [close, search, import] = self.buttons.each_ref().map(|button| {
            let size = button.intrinsicContentSize();
            (size.width.max(80.0), size.height)
        });
        place(&self.buttons[2], EDGE, y, import.0, import.1);
        place(&self.buttons[1], EDGE + width - search.0, y, search.0, search.1);
        y += search.1 + 12.0;
        let h = height_of(&self.list_label);
        place(&self.list_label, EDGE, y, width, h);
        y += h + 4.0;
        place(&self.scroller, EDGE, y, width, LIST_HEIGHT);
        y += LIST_HEIGHT + 12.0;
        // What happened last, next to the button to close. Room for the longest of its texts, so nothing moves later
        let beside = width - close.0 - 12.0;
        let now = self.status.stringValue();
        let h = ["searchFound", "searchNotFound", "searchError", "pickUsedShifted", "pickNotSaved", "pickPreview", "importUnreadable", "importTooLarge"].into_iter().map(|key| {
            set_text(&self.status, &app.t(key));
            self.status.sizeThatFits(NSSize::new(beside, 1000.0)).height.ceil()
        }).fold(close.1, f64::max);
        self.status.setStringValue(&now);
        place(&self.status, EDGE, y, beside, h);
        place(&self.buttons[0], EDGE + width - close.0, y, close.0, close.1);
        y += h + 16.0;

        let mtm = self.window.mtm();
        let bars = self.window.frameRectForContentRect(NSRect::ZERO).size.height;
        let work = shell::screens(mtm).0[0].work;
        let before = shell::from_screen(self.window.frame(), mtm);
        let (x, top) = if self.window.isVisible() { (before.x, before.y) } else { (work.x + (work.width - WIDTH) / 2.0, work.y + (work.height - y - bars) / 2.0) };
        self.window.setFrame_display(shell::to_screen(Rect { x: x.round(), y: top.round(), width: WIDTH, height: y + bars }, mtm), true);
    }

    fn say(&self, text: &str, is_error: bool) {
        self.status.setTextColor(Some(&color(if is_error { Rgb(0xfd, 0xba, 0x74) } else { crate::panel::ACCENT })));
        set_text(&self.status, text);
        if text.is_empty() {
            return;
        }
        // Said by VoiceOver; the keyboard is somewhere else
        // SAFETY: names of the system, with the values they ask for
        unsafe {
            let text = NSString::from_str(text);
            let details = NSDictionary::<NSString, AnyObject>::from_slices(&[NSAccessibilityAnnouncementKey], &[&*text as &AnyObject]);
            NSAccessibilityPostNotificationWithUserInfo(&self.window, NSAccessibilityAnnouncementRequestedNotification, Some(&details));
        }
    }

    pub fn update(&mut self, app: &App) {
        if self.lang != app.lang() {
            self.lang = app.lang();
            self.window.setTitle(&NSString::from_str(&app.t("searchWindowTitle")));
            for (label, key) in [(&self.heading, "searchHeading"), (&self.intro, "searchIntro"), (&self.labels[0], "searchTitleLabel"), (&self.labels[1], "searchArtistLabel"), (&self.list_label, "searchVersionsLabel")] {
                set_text(label, &app.t(key));
            }
            for (button, key) in self.buttons.iter().zip(["searchClose", "searchSubmit", "btnImportLyrics"]) {
                button.setTitle(&NSString::from_str(&app.t(key)));
            }
            for (field, (hint, label)) in self.fields.iter().zip([("searchTitlePh", "searchTitleLabel"), ("searchArtistPh", "searchArtistLabel")]) {
                field.setPlaceholderString(Some(&NSString::from_str(&app.t(hint))));
                field.setAccessibilityLabel(Some(&NSString::from_str(&app.t(label))));
            }
            self.scroller.setAccessibilityLabel(Some(&NSString::from_str(&app.t("searchVersionsLabel"))));
            self.arrange(app);
            self.revision = 0;
        }
        // Start from the song that is playing, so a wrong guess only needs a correction
        if let Some(texts) = self.filled.refill(app, &self.fields.each_ref().map(|f| text_of(f))) {
            for (field, text) in self.fields.iter().zip(&texts) {
                set_text(field, text);
            }
        }
        // Also without anything done here: the lyrics that were found may correct the names
        let song = app.picking_song();
        if self.shown_song != song {
            set_text(&self.song, &song);
            self.shown_song = song;
        }
        if self.revision == app.picking_revision() {
            return;
        }
        self.revision = app.picking_revision();
        self.show_rows(app);
        self.buttons[1].setEnabled(!app.is_searching_versions());
        let (number, text, is_error) = app.picking_message().clone();
        if std::mem::replace(&mut self.said, number) != number {
            self.say(&text, is_error);
        }
    }

    /// The user has not typed anything for the song the window is about.
    pub fn is_untouched(&self) -> bool {
        // Bopomofo that is not a letter yet must not be swept away by the next song
        let is_composing = self.fields.iter().filter_map(|f| f.currentEditor()).filter_map(|e| e.downcast::<NSTextView>().ok()).any(|e| NSTextInputClient::hasMarkedText(&*e));
        !is_composing && self.filled.are_untouched(&self.fields.each_ref().map(|f| text_of(f)))
    }

    fn show_rows(&mut self, app: &App) {
        let rows = app.picking_rows();
        let is_same_list = rows.len() == self.rows.len() && rows.iter().zip(&self.rows).all(|(a, b)| (&a.text, &a.details) == (&b.text, &b.details));
        if !is_same_list {
            self.make_entries(&rows);
        }
        for (entry, row) in self.entries.iter().zip(&rows) {
            entry.setState(if row.is_used { NSControlStateValueOn } else { NSControlStateValueOff });
        }
        self.rows = rows;
    }

    fn make_entries(&mut self, rows: &[Row]) {
        let mtm = self.window.mtm();
        // One of them may be in the middle of its own work
        let old = std::mem::take(&mut self.entries);
        let had_keyboard = self.window.firstResponder().is_some_and(|now| old.iter().any(|entry| std::ptr::eq(Retained::as_ptr(entry).cast(), Retained::as_ptr(&now).cast::<AnyObject>())));
        old.iter().for_each(|entry| entry.removeFromSuperview());
        later(move || drop(old));
        let room = self.scroller.contentSize();
        self.list.setFrame(NSRect::new(NSPoint::ZERO, NSSize::new(room.width, (rows.len() as f64 * ROW + 8.0).max(room.height))));
        self.entries = rows.iter().enumerate().map(|(i, row)| {
            let text = NSString::from_str(&format!("{} · {}", row.text, row.details));
            // SAFETY: the method exists on the view, which lives as long as its buttons
            let entry = unsafe { NSButton::radioButtonWithTitle_target_action(&text, Some(&self.view), Some(sel!(useVersion:)), mtm) };
            entry.setTag(i as isize);
            entry.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
            entry.setToolTip(Some(&text));
            entry.setFrame(NSRect::new(NSPoint::new(8.0, 4.0 + i as f64 * ROW), NSSize::new(room.width - 16.0, ROW)));
            self.list.addSubview(&entry);
            entry
        }).collect();
        let used = rows.iter().position(|row| row.is_used).unwrap_or(0);
        if let Some(entry) = self.entries.get(used) {
            entry.scrollRectToVisible(entry.bounds());
            if had_keyboard {
                self.window.makeFirstResponder(Some(entry));
            }
        }
    }
}

impl Drop for SearchWindow {
    fn drop(&mut self) {
        self.window.setDelegate(None);
        // SAFETY: nobody hears the buttons any more
        self.buttons.iter().chain(&self.entries).for_each(|button| unsafe { button.setTarget(None) });
        self.view.removeFromSuperview();
    }
}

fn submit(p: &mut Program) {
    let Some(s) = &p.search else { return };
    if !p.app.is_searching_versions() {
        let [title, artist] = s.fields.each_ref().map(|f| text_of(f));
        p.app.search_versions(&title, &artist, crate::util::now_ms());
    }
}

/// Asks for a file. Waits for the user, so nothing may be borrowed meanwhile: the lyrics go on.
fn import(mtm: MainThreadMarker) {
    let mut was_begun = false;
    super::quietly(|p| was_begun = p.app.hold_song(true)); // the file is for this song, however long it takes to find it
    let panel = NSOpenPanel::openPanel(mtm);
    #[allow(deprecated)] // the new way asks for types that macOS knows, and it has none for these files
    panel.setAllowedFileTypes(Some(&NSArray::from_retained_slice(&["lrc", "txt"].map(NSString::from_str))));
    let is_chosen = panel.runModal() == NSModalResponseOK;
    let path = panel.URL().and_then(|url| url.path()).filter(|_| is_chosen);
    with(move |p| match path {
        Some(path) => p.app.import_lyrics(path.to_string().into()),
        None => {
            p.app.hold_song(was_begun);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2::ClassType;

    #[test]
    fn somebody_hears_every_button() {
        for method in [sel!(close:), sel!(search:), sel!(importFile:), sel!(useVersion:)] {
            assert!(SearchView::class().instance_method(method).is_some(), "{method:?}");
        }
    }
}

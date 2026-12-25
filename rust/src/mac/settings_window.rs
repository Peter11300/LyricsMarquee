//! The settings window: gives the content of [`crate::panel`] a place, a mouse and a keyboard.

use super::letters::Letters;
use super::reader::Reader;
use super::surface::{at_once, Surface};
use super::timer::{later, Timer};
use super::{read, shell, shortcuts, with, Program};
use crate::app::{Action, App};
use crate::appearance::{sanitize_font, Rgb};
use crate::geometry::Rect;
use crate::paint::Canvas;
use crate::panel::{Msg, News, Panel, Request, Slider, WIDTH};
use crate::reader::{self, Wish};
use crate::shortcuts::Held;
use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2::{define_class, msg_send, sel, AnyThread, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::*;
use objc2_foundation::*;
use objc2_quartz_core::CALayer;

const SAVE_DELAY_MS: f64 = 120.0; // a slider changes many times a second; the sample follows at once, saving waits
/// Shorter than anybody holds down a key.
const LOOK_AT_KEYS_MS: f64 = 20.0;
const LINE: f64 = 48.0;
/// Around the window, at least.
const ROOM: f64 = 60.0;

/// Places on the keyboard, whatever is printed on them.
mod keys {
    pub const RETURN: u16 = 36;
    pub const TAB: u16 = 48;
    pub const SPACE: u16 = 49;
    pub const ENTER: u16 = 76;
    pub const HOME: u16 = 115;
    pub const PAGE_UP: u16 = 116;
    pub const END: u16 = 119;
    pub const PAGE_DOWN: u16 = 121;
    pub const LEFT: u16 = 123;
    pub const RIGHT: u16 = 124;
    pub const DOWN: u16 = 125;
    pub const UP: u16 = 126;
}

define_class!(
    /// As high as the whole content; only the part that can be seen is drawn.
    // SAFETY: NSView may be subclassed, and there is no Drop
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    struct PanelView;

    unsafe impl NSObjectProtocol for PanelView {}

    unsafe impl NSWindowDelegate for PanelView {
        #[unsafe(method(windowWillClose:))]
        fn will_close(&self, _: &NSNotification) {
            with(|p| {
                if let Some(mut s) = p.settings.take() {
                    s.close_colors();
                    if let Some(action) = s.panel.take_draft() {
                        p.act(action);
                    }
                    later(move || drop(s)); // macOS is still busy with the window
                }
            });
        }
        #[unsafe(method(windowDidBecomeKey:))]
        fn became_key(&self, _: &NSNotification) {
            here(|s, _| {
                s.has_focus = true;
                s.reader.window_has_focus(true);
            });
        }
        #[unsafe(method(windowDidResignKey:))]
        fn resigned_key(&self, _: &NSNotification) {
            look_at_keys(true); // they may have opened the window of the program they belong to
            here(|s, _| {
                s.has_focus = false;
                s.reader.window_has_focus(false);
            });
        }
    }

    impl PanelView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }
        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }
        #[unsafe(method(scrolled:))]
        fn scrolled(&self, _: &NSNotification) {
            super::quietly(|p| {
                if let Some(s) = &mut p.settings {
                    s.draw(&mut p.letters);
                }
            });
        }
        #[unsafe(method(viewDidChangeBackingProperties))]
        fn backing_changed(&self) {
            here(|s, _| s.panel.scale = s.window.backingScaleFactor()); // `update` finds everything in another place now
        }
        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, event: &NSEvent) {
            let (x, y) = self.place(event);
            hover(move |s| {
                s.panel.pressed = None; // no button is down when this comes, even if nobody told it was let go
                s.msg_at(x, y)
            });
        }
        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _: &NSEvent) {
            hover(|_| None);
        }
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            let (x, y) = self.place(event);
            here(move |s, app| {
                s.panel.pressed = s.msg_at(x, y);
                s.panel.hover = s.panel.pressed.clone();
                s.panel.shows_focus = false;
                if s.panel.pressed.is_some() {
                    s.panel.focus = s.panel.pressed.clone();
                }
                if let Some(Msg::Slide(slider)) = s.panel.pressed {
                    s.slide(app, slider, x);
                }
                s.is_stale = true;
            });
        }
        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            let (x, y) = self.place(event);
            here(move |s, app| {
                if let Some(Msg::Slide(slider)) = s.panel.pressed {
                    s.slide(app, slider, x);
                    return;
                }
                let now = s.msg_at(x, y); // macOS does not tell `mouseMoved:` meanwhile
                s.is_stale |= s.panel.hover != now;
                s.panel.hover = now;
            });
        }
        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            let (x, y) = self.place(event);
            with(move |p| {
                let Some(s) = &mut p.settings else { return };
                let pressed = s.panel.pressed.take();
                s.is_stale = true;
                // Let go somewhere else: the user thought better of it
                if let Some(msg) = pressed.filter(|m| s.msg_at(x, y).as_ref() == Some(m)) {
                    press(p, &msg);
                }
            });
        }
        /// Comes before the menu gets the key: Cmd+Q cannot be chosen, but it must not end the program either.
        #[unsafe(method(performKeyEquivalent:))]
        fn key_equivalent(&self, event: &NSEvent) -> bool {
            // SAFETY: passes on what was received
            shortcut_key(event) || unsafe { msg_send![super(self), performKeyEquivalent: event] }
        }
        /// While Command is held, this is all macOS tells when keys are let go.
        #[unsafe(method(flagsChanged:))]
        fn flags_changed(&self, event: &NSEvent) {
            keys_let_go();
            // SAFETY: passes on what was received
            unsafe { msg_send![super(self), flagsChanged: event] }
        }
        #[unsafe(method(keyUp:))]
        fn key_up(&self, event: &NSEvent) {
            keys_let_go();
            // SAFETY: passes on what was received
            unsafe { msg_send![super(self), keyUp: event] }
        }
        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            if shortcut_key(event) {
                return;
            }
            let is_ours = !event.modifierFlags().intersects(NSEventModifierFlags::Command | NSEventModifierFlags::Control);
            if !(is_ours && key(event.keyCode(), event.modifierFlags().contains(NSEventModifierFlags::Shift))) {
                // SAFETY: passes on what was received
                unsafe { msg_send![super(self), keyDown: event] }
            }
        }
        #[unsafe(method(colorPicked:))]
        fn color_picked(&self, colors: &NSColorPanel) {
            let Some(color) = colors.color().colorUsingColorSpace(&NSColorSpace::sRGBColorSpace()) else { return };
            let part = |v: f64| (v * 255.0).round().clamp(0.0, 255.0) as u8;
            let color = Rgb(part(color.redComponent()), part(color.greenComponent()), part(color.blueComponent()));
            here(move |s, app| {
                if let Some(index) = s.picking {
                    s.panel.set_color(app, index, color);
                    s.save_soon();
                }
            });
        }
    }
);

impl PanelView {
    /// Where the mouse is, in pixels of the whole content.
    fn place(&self, event: &NSEvent) -> (f64, f64) {
        let at = self.convertPoint_fromView(event.locationInWindow(), None);
        let scale = self.window().map_or(1.0, |w| w.backingScaleFactor());
        (at.x * scale, at.y * scale)
    }
}

pub struct SettingsWindow {
    pub window: Retained<NSWindow>,
    scroller: Retained<NSScrollView>,
    view: Retained<PanelView>,
    /// Always lies where the content can be seen.
    picture: Retained<CALayer>,
    surface: Option<Surface>,
    panel: Panel,
    reader: Reader,
    title: String,
    is_placed: bool,
    /// The picture is not what it should be any more.
    is_stale: bool,
    /// Which of the colours the colour window is for.
    picking: Option<usize>,
    save: Option<Timer>,
    has_focus: bool,
    /// There while keys are waited for
    looks_at_keys: Option<Timer>,
    /// The last ones that were brought into sight
    news: Option<News>,
}

/// So that the title bar fits to the dark content.
pub fn darken(window: &NSWindow, back: Rgb) {
    let part = |v: u8| v as f64 / 255.0;
    // SAFETY: a name of the system
    window.setAppearance(NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua }).as_deref());
    window.setBackgroundColor(Some(&NSColor::colorWithSRGBRed_green_blue_alpha(part(back.0), part(back.1), part(back.2), 1.0)));
    window.setTitlebarAppearsTransparent(true);
}

pub fn new_window(style: NSWindowStyleMask, mtm: MainThreadMarker) -> Retained<NSWindow> {
    let style = NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | style;
    let anywhere = NSRect::new(NSPoint::ZERO, NSSize::new(WIDTH, 100.0));
    // SAFETY: the usual way to make a window; whoever keeps it decides when it goes
    unsafe {
        let window = NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(mtm), anywhere, style, NSBackingStoreType::Buffered, true);
        window.setReleasedWhenClosed(false);
        window.setCollectionBehavior(NSWindowCollectionBehavior::MoveToActiveSpace);
        window
    }
}

impl SettingsWindow {
    pub fn new(is_first_run: bool, mtm: MainThreadMarker) -> Self {
        let window = new_window(NSWindowStyleMask::Miniaturizable, mtm);
        darken(&window, crate::panel::BACK);
        // SAFETY: the usual way to make a view
        let view: Retained<PanelView> = unsafe { msg_send![PanelView::alloc(mtm), initWithFrame: NSRect::ZERO] };
        let reader = Reader::new(&view, wished); // before anything else knows the view
        view.setWantsLayer(true);
        view.setLayerContentsRedrawPolicy(NSViewLayerContentsRedrawPolicy::Never);
        let picture = CALayer::new();
        if let Some(layer) = view.layer() {
            layer.addSublayer(&picture);
        }
        let options = NSTrackingAreaOptions::MouseMoved | NSTrackingAreaOptions::MouseEnteredAndExited | NSTrackingAreaOptions::ActiveInKeyWindow | NSTrackingAreaOptions::InVisibleRect;
        // SAFETY: the view is the owner of its own area
        let area = unsafe { NSTrackingArea::initWithRect_options_owner_userInfo(NSTrackingArea::alloc(), NSRect::ZERO, options, Some(&view), None) };
        view.addTrackingArea(&area);

        let scroller = NSScrollView::new(mtm);
        scroller.setHasVerticalScroller(true);
        scroller.setScrollerStyle(NSScrollerStyle::Overlay); // takes no room from the content
        scroller.setDrawsBackground(false);
        scroller.setDocumentView(Some(&view));
        let clip = scroller.contentView();
        clip.setPostsBoundsChangedNotifications(true);
        // SAFETY: the method exists; the view and its scroller go together, which ends the observation
        unsafe { NSNotificationCenter::defaultCenter().addObserver_selector_name_object(&view, sel!(scrolled:), Some(NSViewBoundsDidChangeNotification), Some(&clip)) };
        window.setContentView(Some(&scroller));
        window.setDelegate(Some(ProtocolObject::from_ref(&*view)));
        window.makeFirstResponder(Some(&view));
        let panel = Panel::new(is_first_run, window.backingScaleFactor());
        Self { window, scroller, view, picture, surface: None, panel, reader, title: String::new(), is_placed: false, is_stale: true, picking: None, save: None, has_focus: false, looks_at_keys: None, news: None }
    }

    pub fn tree(&self) -> accesskit::TreeUpdate {
        reader::tree(&self.panel, 0.0, &self.title)
    }

    /// While a shortcut is chosen.
    pub fn takes_all_keys(&mut self) -> bool {
        let takes_them = self.panel.takes_all_keys(self.has_focus);
        if self.looks_at_keys.is_some() != self.panel.recording.is_some() {
            self.looks_at_keys = self.panel.recording.map(|_| Timer::after(LOOK_AT_KEYS_MS, look_again));
        }
        takes_them
    }

    /// Something changed: look at everything again.
    pub fn update(&mut self, app: &App, letters: &mut Letters) {
        let title = app.t("controlCenterTitle");
        if self.title != title {
            self.window.setTitle(&NSString::from_str(&title));
            self.title = title;
        }
        if self.panel.update(app, letters) {
            self.fit();
            self.is_stale = true;
            let news = self.panel.news();
            let before = std::mem::replace(&mut self.news, news.map(|(which, _)| which));
            if let Some((_, rect)) = news.filter(|(which, _)| before != Some(*which)) {
                self.reveal(rect);
            }
        }
        if std::mem::take(&mut self.is_stale) {
            self.reader.update(&self.panel, &self.title);
            self.draw(letters);
        }
    }

    /// As high as the content, but never higher than the screen.
    fn fit(&mut self) {
        let mtm = self.window.mtm();
        let content = self.panel.height / self.panel.scale;
        self.view.setFrameSize(NSSize::new(WIDTH, content));
        let before = shell::from_screen(self.window.frame(), mtm);
        let screens = shell::screens(mtm);
        let work = if self.is_placed { screens.around(before).work } else { screens.0[0].work };
        let bars = self.window.frameRectForContentRect(NSRect::ZERO).size.height;
        let height = content.min(work.height - ROOM - bars).round() + bars;
        let (x, y) = if self.is_placed {
            (before.x, before.y.min(work.bottom() - height).max(work.y))
        } else {
            (work.x + (work.width - WIDTH) / 2.0, work.y + (work.height - height) / 2.0)
        };
        self.is_placed = true;
        self.window.setFrame_display(shell::to_screen(Rect { x: x.round(), y: y.round(), width: WIDTH, height }, mtm), false);
        self.scroller.flashScrollers();
    }

    fn draw(&mut self, letters: &mut Letters) {
        let k = self.panel.scale;
        let seen = self.scroller.documentVisibleRect();
        let (width, height) = ((WIDTH * k).round() as usize, (seen.size.height * k).round() as usize);
        if width == 0 || height == 0 {
            return;
        }
        // The content may be pulled further than its end, and springs back
        let top = (seen.origin.y * k).round().clamp(0.0, (self.panel.height - height as f64).max(0.0));
        if self.surface.as_ref().is_none_or(|s| (s.width, s.height) != (width, height)) {
            self.surface = Some(Surface::new(width, height));
        }
        let Some(surface) = &mut self.surface else { return };
        self.panel.draw(&mut Canvas { width, height, pixels: &mut surface.pixels }, top, letters);
        at_once(|| {
            self.picture.setContentsScale(k);
            self.picture.setFrame(NSRect::new(NSPoint::new(0.0, top / k), NSSize::new(width as f64 / k, height as f64 / k)));
        });
        let whole = surface.whole();
        surface.show_in(&self.picture, whole);
    }

    fn scroll_to(&mut self, top: f64) {
        let clip = self.scroller.contentView();
        let furthest = (self.view.frame().size.height - clip.bounds().size.height).max(0.0);
        clip.scrollToPoint(NSPoint::new(0.0, top.clamp(0.0, furthest).round()));
        self.scroller.reflectScrolledClipView(&clip);
        self.is_stale = true;
    }

    /// The focus went somewhere: it has to be seen.
    fn show_focus(&mut self) {
        if let Some(rect) = self.panel.focus.as_ref().and_then(|f| self.panel.find(f)).map(|e| e.rect) {
            self.reveal(rect);
        }
        self.is_stale = true;
    }

    fn reveal(&mut self, rect: Rect) {
        let k = self.panel.scale;
        let seen = self.scroller.documentVisibleRect();
        let (top, bottom) = (rect.y / k - LINE / 2.0, rect.bottom() / k + LINE / 2.0);
        let scroll = if top < seen.origin.y { top } else { seen.origin.y.max(bottom - seen.size.height) };
        self.scroll_to(scroll);
    }

    fn msg_at(&self, x: f64, y: f64) -> Option<Msg> {
        self.panel.at(x, y)?.msg.clone()
    }

    fn slide(&mut self, app: &App, slider: Slider, x: f64) {
        if let Some(rect) = self.panel.find(&Msg::Slide(slider)).map(|e| e.rect) {
            let knob = 7.0 * self.panel.scale;
            self.panel.slide(app, slider, (x - rect.x - knob) / (rect.width - 2.0 * knob));
            self.save_soon();
        }
    }

    /// What was changed only here is written after a moment.
    fn save_soon(&mut self) {
        if self.panel.draft.is_some() {
            self.save = Some(Timer::after(SAVE_DELAY_MS, save));
        }
    }

    fn close_colors(&mut self) {
        if self.picking.take().is_some() {
            let colors = NSColorPanel::sharedColorPanel(self.window.mtm());
            // SAFETY: nobody hears it any more
            unsafe { colors.setTarget(None) };
            colors.orderOut(None);
        }
    }
}

impl Drop for SettingsWindow {
    fn drop(&mut self) {
        self.window.setDelegate(None);
        // SAFETY: the view was made an observer in `new`
        unsafe { NSNotificationCenter::defaultCenter().removeObserver(&self.view) };
    }
}

/// Runs `task` when the window is still there.
fn here(task: impl FnOnce(&mut SettingsWindow, &App) + 'static) {
    with(move |p| {
        if let Some(s) = &mut p.settings {
            task(s, &p.app);
        }
    });
}

fn save() {
    with(|p| {
        let Some(s) = &mut p.settings else { return };
        s.save = None;
        if let Some(action) = s.panel.take_draft() {
            p.act(action);
        }
    });
}

/// Most movements change nothing, so not everything is looked at again.
fn hover(find: impl FnOnce(&mut SettingsWindow) -> Option<Msg>) {
    let mut is_link = false;
    super::quietly(|p| {
        let Some(s) = &mut p.settings else { return };
        let was_pressed = s.panel.pressed.is_some();
        let now = find(s);
        is_link = matches!(&now, Some(Msg::Act(Action::OpenUrl(_)))); // buttons have the arrow on a Mac
        if s.panel.hover != now || was_pressed != s.panel.pressed.is_some() {
            s.panel.hover = now;
            s.draw(&mut p.letters);
        }
    });
    if is_link { NSCursor::pointingHandCursor() } else { NSCursor::arrowCursor() }.set();
}

fn press(p: &mut Program, msg: &Msg) {
    let Some(s) = &mut p.settings else { return };
    let request = s.panel.press(msg, &p.app);
    s.is_stale = true;
    s.save_soon();
    // Windows and menus are opened when nothing is borrowed any more
    match request {
        Request::Act(action) => p.act(action),
        Request::PickColor(i) => later(move || pick_color(i)),
        Request::PickFont => later(open_fonts),
        Request::Keys(command, keys) => {
            if let Some(action) = s.panel.choose_keys(&p.app, command, Ok(keys), shortcuts::check) {
                p.act(action);
            }
        }
        Request::Close => {
            let window = s.window.clone();
            later(move || window.close());
        }
        Request::Nothing => {}
    }
}

fn wished(node: u64, wish: Wish) {
    with(move |p| {
        let Some(s) = &mut p.settings else { return };
        match reader::request(&s.panel, node, wish) {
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
    });
}

fn pick_color(index: usize) {
    let known = read(|p| {
        let s = p.settings.as_ref()?;
        let draft = s.panel.draft.as_ref().map(|(look, _)| look.colors());
        Some((s.view.clone(), draft.unwrap_or_else(|| p.app.settings.appearance.colors())[index]))
    });
    let Some(Some((view, color))) = known else { return };
    let part = |v: u8| v as f64 / 255.0;
    let colors = NSColorPanel::sharedColorPanel(view.mtm());
    // SAFETY: `colorPicked:` exists; the target is taken away before the view goes
    unsafe {
        colors.setTarget(None); // the colour it gets now was not chosen by the user
        colors.setShowsAlpha(false);
        colors.setColor(&NSColor::colorWithSRGBRed_green_blue_alpha(part(color.0), part(color.1), part(color.2), 1.0));
        colors.setAction(Some(sel!(colorPicked:)));
        colors.setTarget(Some(&view));
    }
    here(move |s, _| s.picking = Some(index));
    colors.makeKeyAndOrderFront(None);
}

fn open_fonts() {
    let known = read(|p| {
        let s = p.settings.as_ref()?;
        let rect = s.panel.find(&Msg::PickFont)?.rect;
        let at = NSPoint::new(rect.x / s.panel.scale, rect.y / s.panel.scale);
        Some((s.view.clone(), at, p.app.t("apFontSystem"), p.app.settings.appearance.font_family.clone()))
    });
    let Some(Some((view, at, system, current))) = known else { return };
    // Names the settings would alter could not be applied, so they are not offered
    let names: Vec<String> = Letters::families().into_iter().filter(|name| sanitize_font(name) == *name).collect();
    shell::choose_font(&view, at, &system, &names, &current);
}

pub fn set_font(name: String) {
    here(move |s, app| {
        s.panel.set_font(app, name);
        s.save_soon();
    });
}

/// True when a key that goes down is for a shortcut that is being chosen, and nothing else may be done with it.
fn shortcut_key(event: &NSEvent) -> bool {
    let is_down = |flag| event.modifierFlags().contains(flag);
    let held = Held {
        control: is_down(NSEventModifierFlags::Control),
        alt: is_down(NSEventModifierFlags::Option),
        shift: is_down(NSEventModifierFlags::Shift),
        command: is_down(NSEventModifierFlags::Command),
    };
    let (code, is_repeat) = (event.keyCode(), event.isARepeat());
    let is_ours = read(|p| p.settings.as_ref().is_some_and(|s| s.panel.wants_key(code, held, is_repeat))).unwrap_or(false);
    if is_ours {
        with(move |p| {
            let Some(s) = &mut p.settings else { return };
            if let Some(action) = s.panel.key_down(&p.app, code, held, is_repeat, shortcuts::check) {
                p.act(action);
            }
        });
    }
    is_ours
}

/// See [`Panel::see_keys`].
fn look_at_keys(is_leaving: bool) {
    let mut has_news = false;
    super::quietly(|p| {
        if let Some(s) = p.settings.as_mut().filter(|s| s.panel.recording.is_some()) {
            has_news = s.panel.see_keys(shortcuts::down(), is_leaving, shortcuts::check);
        }
    });
    if has_news {
        with(|_| {}); // shows it
    }
}

fn look_again() {
    look_at_keys(false);
    let mut is_done = false;
    super::quietly(|p| {
        if let Some(s) = &mut p.settings {
            s.looks_at_keys = s.panel.recording.map(|_| Timer::after(LOOK_AT_KEYS_MS, look_again));
        }
        is_done = true;
    });
    if !is_done {
        here(|s, _| s.looks_at_keys = None); // the program was busy; `takes_all_keys` starts it once more
    }
}

fn keys_let_go() {
    if read(|p| p.settings.as_ref().is_some_and(|s| s.panel.are_keys_down)).unwrap_or(false) {
        here(|s, _| s.panel.are_keys_down = false);
    }
}

/// False when the key means nothing here.
fn key(code: u16, is_back: bool) -> bool {
    use keys::*;
    if ![RETURN, TAB, SPACE, ENTER, HOME, PAGE_UP, END, PAGE_DOWN, LEFT, RIGHT, DOWN, UP].contains(&code) {
        return false;
    }
    with(move |p| {
        let Some(s) = &mut p.settings else { return };
        let seen = s.scroller.documentVisibleRect();
        let (top, page) = (seen.origin.y, seen.size.height - LINE);
        let slider = match &s.panel.focus {
            Some(Msg::Slide(slider)) if s.panel.shows_focus => Some(*slider),
            _ => None,
        };
        match (code, slider) {
            (TAB, _) => {
                s.panel.move_focus(if is_back { -1 } else { 1 });
                s.show_focus();
            }
            (LEFT | DOWN, Some(slider)) => s.panel.step(&p.app, slider, -1.0),
            (RIGHT | UP, Some(slider)) => s.panel.step(&p.app, slider, 1.0),
            (UP, _) => s.scroll_to(top - LINE),
            (DOWN, _) => s.scroll_to(top + LINE),
            (PAGE_UP, _) => s.scroll_to(top - page),
            (PAGE_DOWN, _) => s.scroll_to(top + page),
            (HOME, _) => s.scroll_to(0.0),
            (END, _) => s.scroll_to(f64::MAX),
            (SPACE | RETURN | ENTER, _) => {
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
    true
}

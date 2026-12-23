//! The window of the lyrics bar.

use super::letters::Letters;
use super::surface::{at_once, Surface};
use super::timer::Timer;
use super::{read, shell, with, Program};
use crate::app::{Action, App};
use crate::geometry::{resize_from_edge, Edge, Rect};
use crate::overlay::{Next, Overlay, Zone};
use crate::settings::Position;
use crate::paint::Area;
use crate::util::now_ms;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol};
use objc2::{define_class, msg_send, sel, AnyThread, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::*;
use objc2_foundation::{NSRunLoop, NSRunLoopCommonModes};
use objc2_quartz_core::{CADisplayLink, CAFrameRateRange};

const FRAME_MS: f64 = 1000.0 / 60.0;

define_class!(
    /// Hears the mouse and the screen for the bar.
    // SAFETY: NSView may be subclassed, and there is no Drop
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    struct BarView;

    unsafe impl NSObjectProtocol for BarView {}

    impl BarView {
        #[unsafe(method(frame:))]
        fn frame_wanted(&self, _: &AnyObject) {
            super::draw_bar();
        }
        /// Clicks work although another program has the keyboard.
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _: Option<&NSEvent>) -> bool {
            true
        }
        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, _: &NSEvent) {
            #[allow(deprecated)] // the new one needs macOS 15
            let cursor = match zone_here() {
                Zone::Bar => NSCursor::openHandCursor(),
                Zone::Lock => NSCursor::pointingHandCursor(),
                Zone::Left | Zone::Right => NSCursor::resizeLeftRightCursor(),
            };
            cursor.set();
        }
        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _: &NSEvent) {
            NSCursor::arrowCursor().set();
        }
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            let (zone, clicks) = (zone_here(), event.clickCount());
            with(move |p| p.bar.take(zone, clicks, &mut p.app));
        }
        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, _: &NSEvent) {
            with(follow_mouse);
        }
        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, _: &NSEvent) {
            with(let_go);
        }
        #[unsafe(method(viewDidChangeBackingProperties))]
        fn backing_changed(&self) {
            with(|_| {}); // `settle` looks at the place and the scale
        }
    }
);

fn zone_here() -> Zone {
    let (x, y) = shell::mouse();
    read(|p| p.bar.content.zone((x - p.bar.rect.x) * p.bar.scale, (y - p.bar.rect.y) * p.bar.scale)).unwrap_or(Zone::Bar)
}

/// Asks for the next picture when the screen is ready for it, or after a while.
struct Pacer {
    /// Before macOS 14 there is none.
    link: Option<Retained<CADisplayLink>>,
    timer: Option<Timer>,
}

impl Pacer {
    fn new(view: &BarView) -> Self {
        let link = view.respondsToSelector(sel!(displayLinkWithTarget:selector:)).then(|| {
            // SAFETY: the view has this method; it lives as long as the program
            unsafe {
                let link = view.displayLinkWithTarget_selector(view, sel!(frame:));
                // Screens with 120 pictures a second do not need all of them
                link.setPreferredFrameRateRange(CAFrameRateRange { minimum: 30.0, maximum: 60.0, preferred: 60.0 });
                link.setPaused(true);
                link.addToRunLoop_forMode(&NSRunLoop::mainRunLoop(), NSRunLoopCommonModes);
                link
            }
        });
        Self { link, timer: None }
    }
    fn wait_for(&mut self, next: Next) {
        self.timer = match (&next, &self.link) {
            (Next::Frame, Some(_)) => None,
            (Next::Frame, None) => Some(Timer::after(FRAME_MS, super::draw_bar)),
            (Next::After(ms), _) => Some(Timer::after(*ms, super::draw_bar)),
        };
        self.pause(!matches!(next, Next::Frame));
    }
    fn pause(&self, on: bool) {
        if let Some(link) = self.link.as_ref().filter(|link| link.isPaused() != on) {
            link.setPaused(on);
        }
    }
    fn stop(&mut self) {
        self.timer = None;
        self.pause(true);
    }
}

pub struct Bar {
    window: Retained<NSPanel>,
    view: Retained<BarView>,
    content: Overlay,
    surface: Option<Surface>,
    pacer: Pacer,
    /// In points, from the upper left corner of the first screen
    rect: Rect,
    /// Pixels in a point
    scale: f64,
    is_visible: bool,
    is_clickable: bool,
    /// Where it was and where the mouse was when the user took it in the hand; until it is let go it must not be put
    /// anywhere else.
    dragged: Option<(Rect, (f64, f64))>,
    /// With the way from the mouse to the edge, so the bar does not jump when a handle is taken, and its width then.
    pulled: Option<(Edge, f64, f64)>,
}

impl Bar {
    pub fn new(mtm: MainThreadMarker) -> Self {
        let zero = shell::to_screen(Rect { width: 1.0, height: 1.0, ..Rect::default() }, mtm);
        let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;
        // SAFETY: the usual way to make a window and a view; both are kept in `Bar`
        let (window, view) = unsafe {
            let window: Retained<NSPanel> = msg_send![NSPanel::alloc(mtm), initWithContentRect: zero, styleMask: style, backing: NSBackingStoreType::Buffered, defer: true];
            window.setReleasedWhenClosed(false);
            let view: Retained<BarView> = msg_send![BarView::alloc(mtm), initWithFrame: zero];
            (window, view)
        };
        window.setOpaque(false);
        window.setBackgroundColor(Some(&NSColor::clearColor()));
        window.setHasShadow(false);
        window.setHidesOnDeactivate(false);
        window.setAnimationBehavior(NSWindowAnimationBehavior::None);
        window.setLevel(NSFloatingWindowLevel + 1);
        // On every desktop, and above programs that fill the screen
        window.setCollectionBehavior(NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::FullScreenAuxiliary | NSWindowCollectionBehavior::Stationary | NSWindowCollectionBehavior::IgnoresCycle);
        window.setIgnoresMouseEvents(true);
        window.setAccessibilityElement(false); // the lyrics change all the time; nobody wants them read out over the song
        view.setWantsLayer(true);
        view.setLayerContentsRedrawPolicy(NSViewLayerContentsRedrawPolicy::Never);
        let options = NSTrackingAreaOptions::MouseMoved | NSTrackingAreaOptions::MouseEnteredAndExited | NSTrackingAreaOptions::ActiveAlways | NSTrackingAreaOptions::InVisibleRect;
        // SAFETY: the view is the owner of its own area
        let area = unsafe { NSTrackingArea::initWithRect_options_owner_userInfo(NSTrackingArea::alloc(), zero, options, Some(&view), None) };
        view.addTrackingArea(&area);
        window.setContentView(Some(&view));
        let mut content = Overlay::default();
        content.is_calm = shell::wants_no_animations();
        Self { pacer: Pacer::new(&view), window, view, content, surface: None, rect: Rect::default(), scale: 1.0, is_visible: false, is_clickable: false, dragged: None, pulled: None }
    }

    pub fn set_calm(&mut self, is_calm: bool) {
        self.content.is_calm = is_calm;
    }

    /// Something went wrong while it was drawn, perhaps before it was on the screen.
    pub fn start_over(&mut self) {
        self.content.start_over();
        self.is_visible &= self.window.isVisible();
    }

    pub fn notice(&mut self, text: String) {
        self.content.notice(text, now_ms());
    }

    fn move_to(&mut self, rect: Rect) {
        let mtm = self.window.mtm();
        // macOS may have moved it as well, when a screen came or went
        let place = shell::to_screen(rect, mtm);
        if self.window.frame() != place {
            self.window.setFrame_display(place, false);
        }
        self.rect = rect;
        self.scale = shell::scale_at(rect, mtm);
        self.content.resize((rect.width * self.scale) as usize, (rect.height * self.scale) as usize, self.scale);
    }

    /// Something changed: look at everything again.
    pub fn update(&mut self, app: &App, letters: &mut Letters) {
        if self.dragged.is_none() && self.pulled.is_none() {
            let (rect, _) = shell::screens(self.window.mtm()).place_bar(&app.settings.shape(), app.settings.place());
            self.move_to(rect);
        }
        self.content.update(app);
        if self.is_clickable != app.is_unlocked() {
            self.is_clickable = app.is_unlocked();
            self.window.setIgnoresMouseEvents(!self.is_clickable);
        }
        if self.is_visible != app.is_shown() {
            self.is_visible = app.is_shown();
            if self.is_visible {
                self.draw(letters); // first, or the old picture is seen for a moment
                self.window.orderFrontRegardless();
            } else {
                self.window.orderOut(None);
                self.pacer.stop();
                self.surface = None;
            }
        } else {
            self.draw(letters);
        }
    }

    pub fn draw(&mut self, letters: &mut Letters) {
        if !self.is_visible {
            return;
        }
        let (width, height) = ((self.rect.width * self.scale) as usize, (self.rect.height * self.scale) as usize);
        if self.surface.as_ref().is_none_or(|s| (s.width, s.height) != (width, height)) {
            self.surface = Some(Surface::new(width, height));
            self.content.forget_picture();
        }
        if let (Some(surface), Some(layer)) = (&mut self.surface, self.view.layer()) {
            if let Some(changed) = self.content.frame(&mut surface.pixels, now_ms(), letters).into_iter().reduce(Area::with) {
                at_once(|| layer.setContentsScale(self.scale));
                surface.show_in(&layer, changed);
            }
        }
        self.pacer.wait_for(self.content.next());
    }

    fn take(&mut self, zone: Zone, clicks: isize, app: &mut App) {
        let (x, y) = shell::mouse();
        match zone {
            Zone::Lock => app.act(Action::ToggleDrag, now_ms()),
            // Twice on a handle: as wide as it wants to be
            Zone::Left | Zone::Right if clicks == 2 => self.finish_pull(app, true),
            Zone::Left => self.pulled = Some((Edge::Left, self.rect.x - x, self.rect.width)),
            Zone::Right => self.pulled = Some((Edge::Right, self.rect.right() - x, self.rect.width)),
            Zone::Bar => self.dragged = Some((self.rect, (x, y))),
        }
    }

    /// `x` of the screen.
    fn pull(&mut self, x: f64, keep_centered: bool, letters: &mut Letters) {
        let Some((edge, grip, _)) = self.pulled else { return };
        let area = shell::screens(self.window.mtm()).around(self.rect).work.width;
        let (left, width) = resize_from_edge(self.rect, edge, x + grip, keep_centered, area);
        self.move_to(Rect { x: left.round(), width: width.round(), ..self.rect });
        self.draw(letters);
    }

    fn finish_pull(&mut self, app: &mut App, is_automatic: bool) {
        let was_pulled = self.pulled.take().is_some_and(|(.., width)| width != self.rect.width);
        if !was_pulled && !is_automatic {
            return; // only a click
        }
        let (x, y) = shell::screens(self.window.mtm()).corner(self.rect);
        app.resized((!is_automatic).then_some(self.rect.width.round()), x, y);
    }
}

fn follow_mouse(p: &mut Program) {
    let (x, y) = shell::mouse();
    if let Some((from, start)) = p.bar.dragged {
        p.bar.move_to(Rect { x: (from.x + x - start.0).round(), y: (from.y + y - start.1).round(), ..from });
    }
    if p.bar.pulled.is_some() {
        let is_centered = p.app.settings.position != Position::Custom;
        p.bar.pull(x, is_centered, &mut p.letters);
    }
}

fn let_go(p: &mut Program) {
    if let Some((from, _)) = p.bar.dragged.take() {
        if (p.bar.rect.x, p.bar.rect.y) != (from.x, from.y) {
            let (x, y) = shell::screens(p.bar.window.mtm()).corner(p.bar.rect);
            p.app.moved(x, y);
        }
    }
    p.bar.finish_pull(&mut p.app, false);
}

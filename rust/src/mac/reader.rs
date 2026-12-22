//! Brings what [`crate::reader`] tells about the settings window to VoiceOver.

use super::read;
use crate::panel::Panel;
use crate::reader::{self, tree, Wish};
use accesskit::{ActionHandler, ActionRequest, ActivationHandler, TreeUpdate};
use accesskit_macos::{QueuedEvents, SubclassingAdapter};
use objc2_app_kit::NSView;
use std::cell::RefCell;

thread_local! {
    static EVENTS: RefCell<Vec<QueuedEvents>> = const { RefCell::new(Vec::new()) };
}

/// macOS may ask back in the middle of this, so nothing may be borrowed.
pub fn raise_events() {
    EVENTS.take().into_iter().for_each(QueuedEvents::raise);
}

pub struct Reader(SubclassingAdapter);

struct Now;

impl ActivationHandler for Now {
    /// `None` when the program is busy: then the next `update` tells everything.
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        read(|p| p.settings.as_ref().map(|s| s.tree())).flatten()
    }
}

struct Passer(fn(u64, Wish));

impl ActionHandler for Passer {
    fn do_action(&mut self, request: ActionRequest) {
        if let Some((node, wish)) = reader::wish(&request) {
            (self.0)(node, wish);
        }
    }
}

impl Reader {
    /// Before the view is in a window. `on_wish` is called on the main thread.
    pub fn new(view: &NSView, on_wish: fn(u64, Wish)) -> Self {
        // SAFETY: the view is alive, and the adapter keeps it so
        Self(unsafe { SubclassingAdapter::new(std::ptr::from_ref(view).cast_mut().cast(), Now, Passer(on_wish)) })
    }

    /// Costs nothing as long as nobody asked. The view is as high as the panel, so nothing is scrolled away in it.
    pub fn update(&mut self, panel: &Panel, title: &str) {
        let events = self.0.update_if_active(|| tree(panel, 0.0, title));
        EVENTS.with_borrow_mut(|all| all.extend(events));
    }

    pub fn window_has_focus(&mut self, has: bool) {
        let events = self.0.update_view_focus_state(has);
        EVENTS.with_borrow_mut(|all| all.extend(events));
    }
}

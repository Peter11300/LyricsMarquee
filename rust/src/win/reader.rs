//! Brings what [`crate::reader`] tells about the settings window to the screen readers of Windows.

use crate::panel::Panel;
pub use crate::reader::Request;
use crate::reader::{self, tree, Wish};
use accesskit::{ActionHandler, ActionRequest, ActivationHandler, TreeUpdate};
use accesskit_windows::{Adapter, QueuedEvents};
use std::cell::RefCell;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub const WM_READER: u32 = WM_APP + 7;
const VALUE_STEPS: f64 = 1000.0;

thread_local! {
    static EVENTS: RefCell<Vec<QueuedEvents>> = const { RefCell::new(Vec::new()) };
}

/// Windows may ask back in the middle of this, so nothing may be borrowed.
pub fn raise_events() {
    EVENTS.take().into_iter().for_each(QueuedEvents::raise);
}

pub struct Reader(Adapter);

struct Passer(isize);

impl ActionHandler for Passer {
    /// From any thread.
    fn do_action(&mut self, request: ActionRequest) {
        let Some((node, wish)) = reader::wish(&request) else { return };
        let (what, value) = match wish {
            Wish::Press => (0, 0.0),
            Wish::Focus => (1, 0.0),
            Wish::Value(value) => (2, value),
        };
        let value = (value * VALUE_STEPS) as isize;
        // SAFETY: a message to a window that is gone does nothing
        let _ = unsafe { PostMessageW(Some(HWND(self.0 as *mut _)), WM_READER, WPARAM(node as usize), LPARAM(value << 2 | what)) };
    }
}

struct Now(Option<TreeUpdate>);

impl ActivationHandler for Now {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        self.0.take()
    }
}

impl Reader {
    pub fn new(window: HWND) -> Self {
        Self(Adapter::new(accesskit_windows::HWND(window.0), false, Passer(window.0 as isize)))
    }

    /// Costs nothing as long as nobody asked.
    pub fn update(&mut self, panel: &Panel, scroll: f64, title: &str) {
        let events = self.0.update_if_active(|| tree(panel, scroll, title));
        EVENTS.with_borrow_mut(|all| all.extend(events));
    }

    pub fn window_has_focus(&mut self, has: bool) {
        let events = self.0.update_window_focus_state(has);
        EVENTS.with_borrow_mut(|all| all.extend(events));
    }

    /// The answer has to be made (`into`) when nothing is borrowed any more.
    pub fn object(&mut self, w: WPARAM, l: LPARAM, panel: &Panel, scroll: f64, title: &str) -> Option<Later> {
        let mut now = Now(Some(tree(panel, scroll, title)));
        self.0.handle_wm_getobject(accesskit_windows::WPARAM(w.0), accesskit_windows::LPARAM(l.0), &mut now)
            .map(|answer| Box::new(move || answer.into()) as Box<dyn FnOnce() -> accesskit_windows::LRESULT>)
            .map(Later)
    }
}

pub struct Later(Box<dyn FnOnce() -> accesskit_windows::LRESULT>);

impl Later {
    pub fn answer(self) -> LRESULT {
        LRESULT(self.0().0)
    }
}

/// What a [`WM_READER`] message means. `None`: that part is gone or switched off meanwhile.
pub fn request(panel: &Panel, w: WPARAM, l: LPARAM) -> Option<Request> {
    let wish = match l.0 & 3 {
        0 => Wish::Press,
        1 => Wish::Focus,
        _ => Wish::Value((l.0 >> 2) as f64 / VALUE_STEPS),
    };
    reader::request(panel, w.0 as u64, wish)
}

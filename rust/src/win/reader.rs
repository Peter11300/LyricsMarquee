//! Tells screen readers what the self-drawn settings window shows, and does what they ask for.

use crate::panel::{Element, Msg, Panel, Role};
use accesskit::{Action, ActionData, ActionHandler, ActionRequest, ActivationHandler, Node, NodeId, Rect, Toggled, TreeId, TreeInfo, TreeUpdate};
use accesskit_windows::{Adapter, QueuedEvents};
use std::cell::RefCell;
use std::hash::{DefaultHasher, Hash, Hasher};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub const WM_READER: u32 = WM_APP + 7;
const ROOT: NodeId = NodeId(0);
const VALUE_STEPS: f64 = 1000.0;

thread_local! {
    static EVENTS: RefCell<Vec<QueuedEvents>> = const { RefCell::new(Vec::new()) };
}

/// Windows may ask back in the middle of this, so nothing may be borrowed.
pub fn raise_events() {
    EVENTS.take().into_iter().for_each(QueuedEvents::raise);
}

pub enum Request {
    Press(Msg),
    Focus(Msg),
    /// 0..=1
    Value(Msg, f64),
}

pub struct Reader(Adapter);

struct Passer(isize);

impl ActionHandler for Passer {
    /// From any thread.
    fn do_action(&mut self, request: ActionRequest) {
        let (what, value) = match (request.action, request.data) {
            (Action::Click | Action::Expand | Action::Collapse, _) => (0, 0.0),
            (Action::Focus, _) => (1, 0.0),
            (Action::SetValue, Some(ActionData::NumericValue(value))) => (2, value),
            _ => return,
        };
        let value = (value.clamp(0.0, 1.0) * VALUE_STEPS) as isize;
        // SAFETY: a message to a window that is gone does nothing
        let _ = unsafe { PostMessageW(Some(HWND(self.0 as *mut _)), WM_READER, WPARAM(request.target_node.0 as usize), LPARAM(value << 2 | what)) };
    }
}

struct Now(Option<TreeUpdate>);

impl ActivationHandler for Now {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        self.0.take()
    }
}

/// The same for the same part, also when something else appears above it.
fn id_of(element: &Element) -> NodeId {
    let mut hasher = DefaultHasher::new();
    match &element.msg {
        Some(msg) => format!("{msg:?}").hash(&mut hasher),
        None => element.name.hash(&mut hasher),
    }
    NodeId(hasher.finish() >> 1 | 1)
}

fn tree(panel: &Panel, scroll: f64, title: &str) -> TreeUpdate {
    let mut nodes: Vec<(NodeId, Node)> = Vec::new();
    let mut focus = ROOT;
    for e in panel.elements.iter().filter(|e| !e.name.is_empty()) {
        let id = id_of(e);
        if nodes.iter().any(|(other, _)| *other == id) {
            continue; // the same text twice, like title and button of a download
        }
        let mut node = Node::new(match e.role {
            Role::Text => accesskit::Role::Label,
            Role::Heading => accesskit::Role::Heading,
            Role::Button => accesskit::Role::Button,
            Role::Section(_) => accesskit::Role::DisclosureTriangle,
            Role::Radio(_) => accesskit::Role::RadioButton,
            Role::Check(_) => accesskit::Role::CheckBox,
            Role::Slider => accesskit::Role::Slider,
        });
        if e.role == Role::Text {
            node.set_value(e.name.clone());
        } else {
            node.set_label(e.name.clone());
        }
        let top = e.rect.y - scroll;
        node.set_bounds(Rect { x0: e.rect.x, y0: top, x1: e.rect.right(), y1: top + e.rect.height });
        match e.role {
            Role::Section(is_open) => {
                node.set_expanded(is_open);
                node.add_action(if is_open { Action::Collapse } else { Action::Expand });
            }
            Role::Radio(is_on) | Role::Check(is_on) => node.set_toggled(Toggled::from(is_on)),
            _ => {}
        }
        if let Some(value) = e.value() {
            node.set_numeric_value(value);
            node.set_min_numeric_value(0.0);
            node.set_max_numeric_value(1.0);
            node.add_action(Action::SetValue);
        }
        if e.msg.is_some() {
            node.add_action(Action::Focus);
            if e.role != Role::Slider {
                node.add_action(Action::Click);
            }
            if e.msg == panel.focus {
                focus = id;
            }
        }
        if !e.is_enabled {
            node.set_disabled();
        }
        nodes.push((id, node));
    }
    let mut root = Node::new(accesskit::Role::Window);
    root.set_label(title);
    root.set_children(nodes.iter().map(|(id, _)| *id).collect::<Vec<_>>());
    nodes.push((ROOT, root));
    TreeUpdate { nodes, tree: Some(TreeInfo::new(ROOT)), tree_id: TreeId::ROOT, focus }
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
    let element = panel.elements.iter().find(|e| e.is_enabled && e.msg.is_some() && id_of(e).0 as usize == w.0)?;
    let msg = element.msg.clone()?;
    Some(match l.0 & 3 {
        0 => Request::Press(msg),
        1 => Request::Focus(msg),
        _ => Request::Value(msg, (l.0 >> 2) as f64 / VALUE_STEPS),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use crate::storage::Storage;
    use crate::text::tests::Squares;

    #[test]
    fn a_screen_reader_finds_and_uses_every_part() {
        let app = App::new(Storage::nowhere(), "zh-TW", 0.0);
        let mut panel = Panel::new(false, 1.0);
        panel.press(&Msg::Custom, &app);
        panel.update(&app, &mut Squares);
        let usable: Vec<Msg> = panel.elements.iter().filter_map(|e| e.msg.clone()).collect();
        panel.focus = Some(usable[5].clone());
        let update = tree(&panel, 100.0, "title");
        let root = &update.nodes.last().unwrap().1;
        assert_eq!(root.children().len(), update.nodes.len() - 1);
        for msg in &usable {
            let element = panel.find(msg).unwrap();
            let id = id_of(element);
            let (_, node) = update.nodes.iter().find(|(i, _)| *i == id).unwrap_or_else(|| panic!("{msg:?} is missing"));
            assert_eq!(node.bounds().unwrap().y0, element.rect.y - 100.0);
            assert!(node.label().is_some_and(|l| !l.is_empty()));
            let found = request(&panel, WPARAM(id.0 as usize), LPARAM(0));
            assert!(matches!(found, Some(Request::Press(m)) if m == *msg));
        }
        assert_eq!(update.focus, id_of(panel.find(&usable[5]).unwrap()));
        assert!(request(&panel, WPARAM(12345), LPARAM(0)).is_none());
    }
}

//! Tells screen readers what the self-drawn settings window shows. How they are reached is up to the system.

use crate::panel::{Element, Msg, Panel, Role};
use accesskit::{Action, ActionData, ActionRequest, Node, NodeId, Rect, Toggled, TreeId, TreeInfo, TreeUpdate};
use std::hash::{DefaultHasher, Hash, Hasher};

const ROOT: NodeId = NodeId(0);

/// What a screen reader wants from a part of the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wish {
    Press,
    Focus,
    /// 0..=1
    Value(f64),
}

pub enum Request {
    Press(Msg),
    Focus(Msg),
    /// 0..=1
    Value(Msg, f64),
}

/// The same for the same part, also when something else appears above it.
pub fn id_of(element: &Element) -> NodeId {
    let mut hasher = DefaultHasher::new();
    match &element.msg {
        Some(msg) => format!("{msg:?}").hash(&mut hasher),
        None => element.name.hash(&mut hasher),
    }
    NodeId(hasher.finish() >> 1 | 1)
}

pub fn tree(panel: &Panel, scroll: f64, title: &str) -> TreeUpdate {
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
            Role::Status => accesskit::Role::Status,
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
            Role::Status => node.set_live(accesskit::Live::Assertive),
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

/// `None`: nothing this program knows.
pub fn wish(request: &ActionRequest) -> Option<(u64, Wish)> {
    let wish = match (request.action, &request.data) {
        (Action::Click | Action::Expand | Action::Collapse, _) => Wish::Press,
        (Action::Focus, _) => Wish::Focus,
        (Action::SetValue, Some(ActionData::NumericValue(value))) => Wish::Value(value.clamp(0.0, 1.0)),
        _ => return None,
    };
    Some((request.target_node.0, wish))
}

/// `None`: that part is gone or switched off meanwhile.
pub fn request(panel: &Panel, node: u64, wish: Wish) -> Option<Request> {
    let element = panel.elements.iter().find(|e| e.is_enabled && e.msg.is_some() && id_of(e).0 == node)?;
    let msg = element.msg.clone()?;
    Some(match wish {
        Wish::Press => Request::Press(msg),
        Wish::Focus => Request::Focus(msg),
        Wish::Value(value) => Request::Value(msg, value),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use crate::shortcuts::{Command, Refused};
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
            let found = request(&panel, id.0, Wish::Press);
            assert!(matches!(found, Some(Request::Press(m)) if m == *msg));
        }
        assert_eq!(update.focus, id_of(panel.find(&usable[5]).unwrap()));
        assert!(request(&panel, 12345, Wish::Press).is_none());
    }

    #[test]
    fn what_became_of_new_keys_is_read_aloud_at_once() {
        let app = App::new(Storage::nowhere(), "en", 0.0);
        let mut panel = Panel::new(false, 1.0);
        let said = |panel: &mut Panel| {
            panel.update(&app, &mut Squares);
            tree(panel, 0.0, "").nodes.into_iter().filter(|(_, n)| n.live() == Some(accesskit::Live::Assertive)).filter_map(|(id, n)| Some((id, n.label()?.to_string()))).collect::<Vec<_>>()
        };
        assert!(said(&mut panel).is_empty());
        panel.press(&Msg::Record(Command::Next), &app);
        let waits = said(&mut panel);
        assert!(matches!(&waits[..], [(_, text)] if *text == app.t("shortcutHint")));
        assert_eq!(tree(&panel, 0.0, "").focus, id_of(panel.find(&Msg::Record(Command::Next)).unwrap()));
        panel.choose_keys(&app, Command::Next, Err(Refused::Unusable), |_| None);
        let refused = said(&mut panel);
        assert!(refused.len() == 1 && refused != waits, "another node, so it is told as new");
        panel.choose_keys(&app, Command::Next, Err(Refused::Unusable), |_| None);
        let again = said(&mut panel);
        assert!(again.len() == 1 && again[0].0 != refused[0].0, "the same answer to other keys is news as well");
    }
}

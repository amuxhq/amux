//! The screen for a screen reader: every control and every run of words by
//! name, from the same finished places that are drawn and pressed.

use accesskit::{
    Action, HasPopup, Node as Told, NodeId, Rect as Bounds, Role, TreeId, TreeInfo, TreeUpdate,
};

use crate::el::{Id, Is};
use crate::ui::{Geometry, Place};

const ROOT: NodeId = NodeId(0);

/// The button that opens an element's second menu, by the id a screen reader
/// knows it by.
pub(crate) fn menu_of(element: Id) -> Id {
    element.within("second menu")
}

impl<A> Place<A> {
    /// What it is to somebody who cannot see it, if it is anything: a box
    /// that only holds others is not.
    pub(crate) fn role(&self) -> Option<Role> {
        let node = &self.node;
        node.says.role.or(match &node.is {
            _ if node.is_control() => Some(Role::Button),
            Is::Words(_) => Some(Role::Label),
            Is::Slot(kept) => Some(kept.borrow().role()),
            Is::Page(_) => Some(Role::WebView),
            Is::Picture(_) => Some(Role::Image),
            Is::List(_) if node.kids.is_empty() => Some(Role::List),
            Is::List(_) | Is::Sideways(_) => Some(Role::ScrollView),
            _ => node.says.name.as_ref().map(|_| Role::Group),
        })
    }

    /// What it is called. Only a control and what holds words of its own are
    /// called by those: a chat is not called by all that was ever said in it.
    pub(crate) fn called(&self) -> String {
        let node = &self.node;
        let by_words = match &node.is {
            _ if node.is_control() => true,
            // What is in a field is told line by line.
            Is::Slot(kept) => kept.borrow().typing().is_none(),
            Is::Words(_) => true,
            _ => false,
        };
        let given = node.says.name.clone();
        given.unwrap_or_else(|| if by_words { node.said() } else { String::new() })
    }
}

impl<A> Geometry<A> {
    /// Each place that is something, by its number, with the nearest such
    /// place it is in. What is in a control is part of its name.
    pub(crate) fn told(&self) -> Vec<(usize, Role, Option<usize>)> {
        let mut near: Vec<(Option<usize>, bool)> = Vec::with_capacity(self.places.len());
        let mut told = Vec::new();
        for (at, place) in self.places.iter().enumerate() {
            let (parent, within) = place.parent.map_or((None, false), |up| near[up]);
            let control = place.node.is_control();
            let role = place.role().filter(|_| !within || control);
            let role = role.filter(|_| self.lives(at) && !place.node.says.for_pointer);
            if let Some(role) = role {
                told.push((at, role, parent));
            }
            near.push((role.map(|_| at).or(parent), within || control));
        }
        told
    }

    pub(crate) fn access(&self, focus: Option<Id>, scale: f32) -> TreeUpdate {
        let told = self.told();
        let bounds = |at: crate::geom::Rect| {
            let at = at * scale;
            Bounds {
                x0: at.x.into(),
                y0: at.y.into(),
                x1: at.right().into(),
                y1: at.bottom().into(),
            }
        };
        let id = |at: usize| NodeId(self.places[at].node.id.0);
        let mut nodes: Vec<(NodeId, Told)> = vec![(ROOT, Told::new(Role::Window))];
        let mut kids: Vec<Vec<NodeId>> = vec![Vec::new()];
        let mut number = vec![0; self.places.len()];
        for (at, role, parent) in &told {
            let place = &self.places[*at];
            let mut one = Told::new(*role);
            let field = match &place.node.is {
                Is::Slot(kept) if kept.borrow().typing().is_some() => Some(kept),
                _ => None,
            };
            let name = place.called();
            match role {
                Role::Label => one.set_value(name),
                _ if !name.is_empty() => one.set_label(name),
                _ => {}
            }
            one.set_bounds(bounds(place.at));
            if let Some(help) = place.node.why_not().or(place.node.says.help.as_deref()) {
                one.set_description(help);
            }
            match (place.node.says.on, role) {
                (Some(on), Role::Tab | Role::ListBoxOption) => one.set_selected(on),
                (Some(on), _) => one.set_toggled(on.into()),
                (None, _) => {}
            }
            if place.node.style.clips || matches!(place.node.is, Is::List(_)) {
                one.set_clips_children();
            }
            if place.node.takes_keys() {
                one.add_action(Action::Focus);
            }
            if place.node.is_ready() {
                one.add_action(Action::Click);
            } else if place.node.is_control() {
                one.set_disabled();
            }
            let lines = field.map(|kept| {
                let kept = kept.borrow();
                kept.lines_told(place.node.id, &mut one)
            });
            let lines = lines.unwrap_or_default();
            number[*at] = nodes.len();
            kids[parent.map_or(0, |up| number[up])].push(id(*at));
            let menu = (!place.node.says.second.is_empty()).then(|| {
                let mut button = Told::new(Role::Button);
                button.set_label(match place.called() {
                    called if called.is_empty() => "Actions".to_owned(),
                    called => format!("Actions for {called}"),
                });
                button.set_has_popup(HasPopup::Menu);
                button.add_action(Action::Click);
                // A sliver at its end: what is under the pointer is still the
                // element itself.
                let whole = bounds(place.at);
                button.set_bounds(Bounds {
                    x0: whole.x1 - 1.0,
                    ..whole
                });
                (NodeId(menu_of(place.node.id).0), button)
            });
            nodes.push((id(*at), one));
            let links = place.links().into_iter().filter_map(|(link, at)| {
                let mut one = Told::new(Role::Link);
                one.set_label(place.node.link_said(link));
                one.set_description(&*place.node.says.links.get(link)?.help);
                one.set_bounds(bounds(*at.first()?));
                one.add_action(Action::Click);
                Some((NodeId(place.node.id.within(("link", link)).0), one))
            });
            // What a run of words or a field has in it of its own.
            let links: Vec<_> = links.chain(lines).collect();
            kids.push(links.iter().map(|(id, _)| *id).collect());
            kids.extend(links.iter().map(|_| Vec::new()));
            nodes.extend(links);
            // The systems' own way to ask for such a menu does not come through
            // AccessKit, so it is a button of its own, after what it is about.
            if let Some(menu) = menu {
                kids[parent.map_or(0, |up| number[up])].push(menu.0);
                kids.push(Vec::new());
                nodes.push(menu);
            }
        }
        for ((_, node), kids) in nodes.iter_mut().zip(kids) {
            node.set_children(kids);
        }
        let focus = focus.map(|focus| NodeId(focus.0));
        let focus = focus.filter(|focus| nodes.iter().any(|(id, _)| id == focus));
        TreeUpdate {
            nodes,
            tree: Some(TreeInfo::new(ROOT)),
            tree_id: TreeId::ROOT,
            focus: focus.unwrap_or(ROOT),
        }
    }
}

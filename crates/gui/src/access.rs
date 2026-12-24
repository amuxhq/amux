//! The screen for a screen reader: every control and every run of words by
//! name, from the same finished places that are drawn and pressed.

use accesskit::{Action, Node as Told, NodeId, Rect as Bounds, Role, TreeId, TreeInfo, TreeUpdate};

use crate::el::{Id, Is};
use crate::ui::{Geometry, Place};

const ROOT: NodeId = NodeId(0);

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

/// Which ways there is more of it, and how much.
fn scrolls<A>(is: &Is<A>, told: &mut Told) {
    let (gone, left, ways) = match is {
        Is::List(roll) => {
            let [above, below] = roll.borrow().beyond().map(|it| it.max(0) as f64);
            told.set_scroll_y(above);
            told.set_scroll_y_min(0.0);
            told.set_scroll_y_max(above + below);
            (above, below, [Action::ScrollUp, Action::ScrollDown])
        }
        Is::Sideways(aside) => {
            let [gone, left] = aside.borrow().room().map(f64::from);
            told.set_scroll_x(gone);
            told.set_scroll_x_min(0.0);
            told.set_scroll_x_max(gone + left);
            (gone, left, [Action::ScrollLeft, Action::ScrollRight])
        }
        _ => return,
    };
    if gone > 0.0 {
        told.add_action(ways[0]);
    }
    if left > 0.0 {
        told.add_action(ways[1]);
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
                (Some(on), Role::DisclosureTriangle) => {
                    one.set_toggled(on.into());
                    one.set_expanded(on);
                }
                (Some(on), _) => one.set_toggled(on.into()),
                (None, _) => {}
            }
            if place.node.style.clips || matches!(place.node.is, Is::List(_)) {
                one.set_clips_children();
            }
            scrolls(&place.node.is, &mut one);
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

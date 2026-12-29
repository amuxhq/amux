//! The screen for a screen reader: every control and every run of words by
//! name, from the same finished places that are drawn and pressed.

use std::collections::{HashMap, HashSet};

use accesskit::{
    Action, CustomAction, HasPopup, Node as Told, NodeId, Rect as Bounds, Role, Toggled, TreeId,
    TreeInfo, TreeUpdate,
};

use crate::el::{Id, Is, Item, Offer};
use crate::ui::{Geometry, Place};
use crate::window::Fingers;

const ROOT: NodeId = NodeId(0);

/// The button that opens an element's second menu, by the id a screen reader
/// knows it by.
pub(crate) fn menu_of(element: Id) -> Id {
    element.within("second menu")
}

/// What the place of a native view is known by, for whoever shows that view
/// to put it there for a screen reader too.
pub fn page_name(page: u64) -> String {
    format!("page {page}")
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

/// What a phone's screen reader is told differently: a control is as large as
/// a finger finds it, and on an iPhone a choice among several is selected
/// rather than switched on, and links follow the words they are in. A phone's
/// reader offers the actions an element has, its menu's among them, so the
/// button that opens the menu would only be one more stop.
pub fn for_fingers(told: &mut TreeUpdate, fingers: Fingers, scale: f32) {
    let menus = told.nodes.iter().map(|(id, _)| menu_of(Id(id.0)));
    let menus: HashSet<_> = menus.map(|id| NodeId(id.0)).collect();
    told.nodes.retain(|(id, _)| !menus.contains(id));
    for (_, node) in &mut told.nodes {
        if node.children().iter().any(|kid| menus.contains(kid)) {
            let kids = node.children().iter().copied();
            let kids: Vec<_> = kids.filter(|kid| !menus.contains(kid)).collect();
            node.set_children(kids);
        }
    }
    let least = f64::from(fingers.ways().least * scale);
    if fingers == Fingers::Apple {
        links_follow(&mut told.nodes);
    }
    for (_, node) in &mut told.nodes {
        if fingers == Fingers::Apple
            && node.role() == Role::RadioButton
            && let Some(on) = node.toggled()
        {
            node.clear_toggled();
            node.set_selected(on == Toggled::True);
        }
        // Neither reader has a word for a row of a list of choices, and would
        // read it as words that do nothing.
        if node.role() == Role::ListBoxOption {
            node.set_role(Role::Button);
        }
        // A link among words is as large as the words.
        let pressed = node.supports_action(Action::Click) || node.is_disabled();
        if pressed
            && node.role() != Role::Link
            && let Some(at) = node.bounds()
        {
            let wider = (least - (at.x1 - at.x0)).max(0.0) / 2.0;
            let taller = (least - (at.y1 - at.y0)).max(0.0) / 2.0;
            node.set_bounds(Bounds {
                x0: at.x0 - wider,
                y0: at.y0 - taller,
                x1: at.x1 + wider,
                y1: at.y1 + taller,
            });
        }
    }
}

/// VoiceOver finds nothing inside what it reads, and it reads words whole, so
/// a link in them stands after them instead.
fn links_follow(nodes: &mut [(NodeId, Told)]) {
    let links: HashSet<NodeId> = nodes
        .iter()
        .filter(|(_, node)| node.role() == Role::Link)
        .map(|(id, _)| *id)
        .collect();
    let mut inside = HashMap::new();
    for (id, node) in nodes.iter_mut() {
        let (out, left): (Vec<_>, Vec<_>) =
            node.children().iter().partition(|kid| links.contains(kid));
        if !out.is_empty() && matches!(node.role(), Role::Label | Role::Heading) {
            node.set_children(left);
            inside.insert(*id, out);
        }
    }
    for (_, node) in nodes {
        if node.children().iter().any(|kid| inside.contains_key(kid)) {
            let kids = node.children().iter();
            let kids = kids.flat_map(|kid| {
                let links = inside.get(kid).into_iter().flatten();
                std::iter::once(*kid).chain(links.copied())
            });
            let kids: Vec<_> = kids.collect();
            node.set_children(kids);
        }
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

fn can_do<A: Clone>(items: &[Item<A>], offered: &mut Vec<(String, A)>) {
    for item in items {
        match item {
            Item::Do(it) => {
                if let Offer::Ready(does) = &it.offer {
                    offered.push((it.name.clone(), does.clone()));
                }
            }
            Item::Under(_, items) => can_do(items, offered),
            Item::Line | Item::Title(_) | Item::Edit { .. } | Item::Words { .. } => {}
        }
    }
}

impl<A> Geometry<A> {
    /// Each place that is something, by its number, with the nearest such
    /// place it is in. What is in a control is part of its name, and so is
    /// what is in a heading, a label or a choice that was given one.
    pub(crate) fn told(&self) -> Vec<(usize, Role, Option<usize>)> {
        // For each place: the nearest that is something, whether a control's
        // or a name's words stand for it, and whether nothing is said of it.
        let mut near: Vec<(Option<usize>, bool, bool)> = Vec::with_capacity(self.places.len());
        let mut told = Vec::new();
        for (at, place) in self.places.iter().enumerate() {
            let up = place.parent.map_or((None, false, false), |up| near[up]);
            let (parent, within, unsaid) = up;
            let says = &place.node.says;
            let unsaid = unsaid || says.unsaid;
            let control = place.node.is_control();
            let role = place.role().filter(|_| !within || control);
            let role = role.filter(|_| self.lives(at) && !says.for_pointer && !unsaid);
            if let Some(role) = role {
                told.push((at, role, parent));
            }
            let stands = matches!(
                says.role,
                Some(Role::Heading | Role::Label | Role::RadioButton)
            );
            let whole = control || (stands && says.name.is_some());
            near.push((role.map(|_| at).or(parent), within || whole, unsaid));
        }
        told
    }
}

impl<A: Clone> Geometry<A> {
    /// The place whose menu is also of this one: its own or that of what it
    /// is in, whether it opens over the whole or over words selected there.
    pub(crate) fn offers_from(&self, at: usize) -> Option<Id> {
        let mut around = self.within(at).map(|at| &self.places[at].node);
        let found = around.find(|node| {
            let says = &node.says;
            let some = !says.second.is_empty() || !says.by_reader.is_empty();
            some || says.selects.is_some() || says.aside
        });
        found.map(|node| node.id)
    }

    /// What that menu can do now, by name. Nobody who cannot see the screen
    /// finds out that something is there to be held or selected, so a reader
    /// is told of it with the words.
    pub(crate) fn offered(&self, from: Id) -> Vec<(String, A)> {
        let Some(place) = self.find(from) else {
            return Vec::new();
        };
        let says = &place.node.says;
        let of_words = says.selects.as_ref().and_then(|it| it.as_ref());
        let mut offered = Vec::new();
        can_do(&says.by_reader, &mut offered);
        if says.second.is_empty() {
            let items = of_words.map(|menu| menu(&self.words_in(from)));
            can_do(&items.unwrap_or_default(), &mut offered);
        } else {
            can_do(&says.second, &mut offered);
        }
        offered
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
        let mut offered = HashMap::new();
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
            if let Is::Page(page) = &place.node.is {
                one.set_author_id(page_name(*page));
            }
            if let Some(help) = place.node.why_not().or(place.node.says.help.as_deref()) {
                one.set_description(help);
            }
            match (place.node.says.on, role) {
                (Some(on), Role::Tab | Role::ListBoxOption) => one.set_selected(on),
                (Some(on), Role::DisclosureTriangle) => one.set_expanded(on),
                (Some(on), _) => one.set_toggled(on.into()),
                (None, _) => {}
            }
            if let Some(from) = self.offers_from(*at) {
                let offered = offered.entry(from).or_insert_with(|| {
                    let names = self.offered(from).into_iter().zip(0..);
                    let named =
                        names.map(|((description, _), id)| CustomAction { id, description });
                    named.collect::<Vec<_>>()
                });
                if !offered.is_empty() {
                    one.add_action(Action::CustomAction);
                    one.set_custom_actions(offered.clone());
                }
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
            } else if place.node.is_control()
                && !(*role == Role::RadioButton && place.node.says.on == Some(true))
            {
                // A choice that is made already is not one that cannot be.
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

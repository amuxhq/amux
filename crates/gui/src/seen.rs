//! The screen for somebody who works on it: what is there in words, what is
//! at a place and which line of source made it, and what looks wrong.

use std::collections::HashMap;
use std::fmt::{Debug, Display, Formatter, Write};
use std::panic::Location;
use std::time::Duration;

use crate::el::{Id, Is, Offer};
use crate::geom::{Point, Rect};
use crate::ui::{Geometry, Place, Ui};

/// What one stretch of an app's work took on its thread, from when there was
/// something to do until there was nothing left.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Took {
    /// The thread's own time, whatever else the device is busy with.
    pub cpu: Duration,
    pub wall: Duration,
}

/// What the whole process has used.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Used {
    pub cpu: Duration,
    /// Bytes of memory that are its own, as the system's monitor counts them.
    pub memory: u64,
}

/// One thing on screen.
#[derive(Clone, Debug)]
pub struct Seen<A> {
    pub id: Id,
    pub kind: &'static str,
    pub name: String,
    pub at: Rect,
    pub offer: Option<Offer<A>>,
    pub from: &'static Location<'static>,
}

impl<A: Debug> Display for Seen<A> {
    fn fmt(&self, to: &mut Formatter) -> std::fmt::Result {
        let (kind, name, r) = (self.kind, &self.name, self.at);
        write!(
            to,
            "{kind} {name:?} [{},{} {}x{}] {}",
            r.x,
            r.y,
            r.width,
            r.height,
            line_of(self.from)
        )?;
        match &self.offer {
            Some(Offer::Ready(action)) => write!(to, " does {action:?}"),
            Some(Offer::Off(why)) => write!(to, " off: {why}"),
            Some(Offer::Hidden) | None => Ok(()),
        }
    }
}

/// Buck2 names a file from the folder it builds the crate in.
fn line_of(from: &Location) -> String {
    let file = from.file();
    let file = file.rfind("crates/").map_or(file, |at| &file[at..]);
    format!("{file}:{}", from.line())
}

fn kind<A>(is: &Is<A>) -> &'static str {
    match is {
        Is::Row => "row",
        Is::Column => "column",
        Is::Layers => "layers",
        Is::Hand(_) => "by hand",
        Is::Words(_) => "words",
        Is::Mark(..) => "icon",
        Is::Picture(_) => "picture",
        Is::Page(_) => "page",
        Is::List(_) => "list",
        Is::Sideways(_) => "sideways",
        Is::Swiped(_) => "swiped",
        Is::Bar(_) => "scroll bar",
        Is::Slot(_) => "slot",
    }
}

impl<A: Clone + 'static> Ui<A> {
    fn seen(&self, place: &Place<A>) -> Seen<A> {
        let node = &place.node;
        Seen {
            id: node.id,
            kind: kind(&node.is),
            name: node.name(),
            at: place.at,
            offer: node.says.press.clone(),
            from: node.says.from,
        }
    }

    /// Everything on screen, in the order it is painted.
    pub fn all_seen(&mut self) -> Vec<Seen<A>> {
        let geometry = self.level(std::time::Duration::ZERO);
        geometry.places.iter().map(|it| self.seen(it)).collect()
    }

    /// What is at a place, in points, from the innermost out.
    pub fn seen_at(&mut self, at: Point) -> Vec<Seen<A>> {
        let geometry = self.level(std::time::Duration::ZERO);
        let innermost = (0..geometry.places.len()).rev().find(|&it| {
            let place = &geometry.places[it];
            place.at.holds(at) && place.clip.holds(at)
        });
        let mut seen = Vec::new();
        let mut up = innermost;
        while let Some(it) = up {
            seen.push(self.seen(&geometry.places[it]));
            up = geometry.places[it].parent;
        }
        seen
    }

    /// The control of this name that a press at its middle reaches; or why
    /// there is none.
    pub fn named(&mut self, name: &str) -> Result<Seen<A>, String> {
        let geometry = self.level(std::time::Duration::ZERO);
        if let Some(link) = self.link_named(name) {
            return Ok(link);
        }
        let controls = geometry.live_places();
        let controls = controls.filter(|it| it.node.is_control() || it.node.takes_keys());
        let controls: Vec<_> = controls.collect();
        let same = |place: &&&Place<A>| place.node.name() == name;
        let starts = |place: &&&Place<A>| place.node.name().starts_with(name);
        let found = controls.iter().find(same);
        let Some(place) = found.or_else(|| controls.iter().find(starts)) else {
            let names: Vec<_> = controls.iter().map(|it| it.node.name()).collect();
            return Err(format!("nothing is called {name:?}; there is {names:?}"));
        };
        if let Some(why) = place.node.why_not() {
            return Err(format!("{name:?} cannot be pressed: {why}"));
        }
        if !geometry.reaches(place) {
            return Err(format!("{name:?} is covered or cut off at its middle"));
        }
        Ok(self.seen(place))
    }

    /// A link in some words by what those words are.
    fn link_named(&self, name: &str) -> Option<Seen<A>> {
        self.geometry.places.iter().find_map(|place| {
            let mut links = place.links().into_iter();
            let (link, at) = links.find(|(link, _)| place.node.link_said(*link) == name)?;
            let offer = place.node.says.links.get(link)?.press.clone();
            Some(Seen {
                id: place.node.id.within(("link", link)),
                kind: "link",
                name: name.to_owned(),
                at: *at.first()?,
                offer: Some(offer),
                from: place.node.says.from,
            })
        })
    }

    /// The screen in words, a line for each thing with a name.
    pub fn in_words(&mut self) -> String {
        let geometry = self.level(std::time::Duration::ZERO);
        let mut out = String::new();
        let mut deep: HashMap<usize, usize> = HashMap::new();
        for (at, role, parent) in geometry.told() {
            let place = &geometry.places[at];
            let depth = parent.map_or(0, |up| deep[&up] + 1);
            deep.insert(at, depth);
            let r = place.at;
            if r.both(place.clip.rect).is_empty() {
                continue;
            }
            let name = place.called();
            let _ = write!(
                out,
                "{:indent$}{role:?} {name:?} [{:.0},{:.0} {:.0}x{:.0}]",
                "",
                r.x,
                r.y,
                r.width,
                r.height,
                indent = depth * 2
            );
            match place.node.says.on {
                Some(true) => out.push_str(" on"),
                Some(false) => out.push_str(" not on"),
                None => {}
            }
            if let Is::Slot(kept) = &place.node.is
                && kept.borrow().typing().is_some()
            {
                let mut field = accesskit::Node::new(role);
                kept.borrow().lines_told(place.node.id, &mut field);
                if let Some(words) = field.value().filter(|words| !words.is_empty()) {
                    let _ = write!(out, " holds {words:?}");
                }
            }
            if let Some(why) = place.node.why_not() {
                let _ = write!(out, " cannot: {why}");
            }
            let (over, focused) = self.state_of(place.node.id);
            if place.node.is_control() && over {
                out.push_str(" hovered");
            }
            if focused {
                out.push_str(" focused");
            }
            out.push('\n');
        }
        out
    }

    /// What is wrong whatever the screen was meant to be.
    pub fn faults(&mut self) -> Vec<String> {
        let geometry = self.level(std::time::Duration::ZERO);
        let mut faults = Vec::new();
        let mut ids: HashMap<Id, &'static Location<'static>> = HashMap::new();
        for place in geometry.live_places() {
            let node = &place.node;
            let from = node.says.from;
            if let Some(other) = ids.insert(node.id, from) {
                let (other, from) = (line_of(other), line_of(from));
                faults.push(format!("two things have one id: {other} and {from}"));
            }
            if node.is_control() && node.name().is_empty() {
                faults.push(format!("a control without a name: {}", line_of(from)));
            }
        }
        faults
    }

    /// What a careful reader of the picture would ask about. Many are meant.
    pub fn doubts(&mut self) -> Vec<String> {
        let mut doubts = self.faults();
        let geometry = self.level(std::time::Duration::ZERO);
        for place in geometry.live_places() {
            let node = &place.node;
            let from = line_of(node.says.from);
            if place.at.both(place.clip.rect).is_empty() {
                continue;
            }
            let name = node.name();
            if node.is_ready() && !geometry.reaches(place) {
                doubts.push(format!("covered or cut off at its middle: {name:?} {from}"));
            }
            if let Is::Words(said) = &node.is {
                let width = place.at.width - node.style.pad[1] - node.style.pad[3];
                if said.borrow_mut().lines(&mut self.shop.fonts, width).cut {
                    doubts.push(format!("words cut short: {name:?} {from}"));
                }
            }
        }
        doubts
    }
}

impl<A> Geometry<A> {
    /// Whether a press at its middle comes to it.
    pub(crate) fn reaches(&self, place: &Place<A>) -> bool {
        let over = self.over(place.at.centre());
        over.iter()
            .map(|&at| &self.places[at].node)
            .find(|node| node.is_control() || node.takes_keys())
            .is_some_and(|node| node.id == place.node.id)
    }
}

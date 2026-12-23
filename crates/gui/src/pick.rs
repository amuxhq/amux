//! Selecting words on a screen, and the links in them.
//!
//! Whatever is inside an element that [`selects`](crate::el::El::selects) is
//! selected as one text, in the order it is painted. A selection is held by
//! the elements it begins and ends in, and so many letters into them: words
//! that arrive below, or a screen described again around it, leave it where
//! it was.

use std::ops::Range;
use std::rc::Rc;

use crate::edit::{paragraph_around, word_around};
use crate::el::{Came, Id, Is, Item, Link, Node, Offer, Words};
use crate::geom::{Point, Rect, point, rect};
use crate::text::{Fonts, HOLE};
use crate::ui::{Geometry, Place, Ui};
use crate::window::{Ask, Clip, Press, Time};

/// How much of the words a drag takes at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Letter,
    Word,
    Paragraph,
}

impl By {
    pub(crate) fn clicks(clicks: u32) -> Self {
        match clicks {
            0 | 1 => Self::Letter,
            2 => Self::Word,
            _ => Self::Paragraph,
        }
    }
}

/// Words of an element that can be selected. Places are bytes in what
/// [`Reads::said`] gives, and points from the element's top left.
pub trait Reads {
    fn long(&self) -> usize;
    /// As they are copied, with nothing in them that is only drawn.
    fn said(&self, words: Range<usize>) -> String;
    fn nearest(&mut self, fonts: &mut Fonts, at: Point) -> usize;
    /// The first line that ends below a place down: where its words start, and
    /// how far down its letters stand.
    fn line_below(&mut self, fonts: &mut Fonts, y: f32) -> Option<(usize, f32)>;
    /// How far down the letters of the line a place in the words is on stand.
    fn letters_at(&mut self, fonts: &mut Fonts, at: usize) -> Option<f32>;
    fn around(&self, at: usize, by: By) -> Range<usize>;
    /// What a selection covers of what shows between two places down.
    fn washes(&mut self, fonts: &mut Fonts, words: Range<usize>, shows: Range<f32>) -> Vec<Rect>;
    /// Scrolls sideways within itself, and says whether that moved it.
    fn aside(&mut self, _by: f32) -> bool {
        false
    }
    /// How far it can to the left and to the right.
    fn room_aside(&self) -> [f32; 2] {
        [0.0; 2]
    }
}

impl Reads for Words {
    fn long(&self) -> usize {
        let spans = self.paragraph().spans.iter();
        spans.map(|span| span.words.len()).sum()
    }

    fn said(&self, words: Range<usize>) -> String {
        self.paragraph().said()[words].to_owned()
    }

    fn nearest(&mut self, _: &mut Fonts, at: Point) -> usize {
        self.set().map_or(0, |shaped| shaped.nearest(at).at)
    }

    fn line_below(&mut self, _: &mut Fonts, y: f32) -> Option<(usize, f32)> {
        let lines = self.broken()?;
        let line = lines.lines.iter().find(|line| line.bottom > y)?;
        Some((line.words.start, line.baseline))
    }

    fn letters_at(&mut self, _: &mut Fonts, at: usize) -> Option<f32> {
        let lines = self.broken()?;
        let line = lines.lines.iter().rev().find(|it| it.words.start <= at);
        line.or(lines.lines.first()).map(|line| line.baseline)
    }

    fn around(&self, at: usize, by: By) -> Range<usize> {
        let words = self.paragraph().said();
        match by {
            By::Letter => at..at,
            By::Word => word_around(&words, at),
            By::Paragraph => paragraph_around(&words, at),
        }
    }

    fn washes(&mut self, _: &mut Fonts, words: Range<usize>, _: Range<f32>) -> Vec<Rect> {
        self.set().map_or(Vec::new(), |shaped| shaped.washes(words))
    }
}

/// One end of a selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Mark {
    leaf: Id,
    at: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct Picked {
    /// What it is selected in.
    scope: Id,
    from: Mark,
    to: Mark,
    /// What was pressed on, which stays selected as a drag goes either way.
    first: (Mark, Mark),
    by: By,
    /// The button is still down, since this moment or the last that moved
    /// what is under it.
    held: Option<Time>,
}

/// Something pressed that opens when let go in the same place.
pub(crate) type Pressed = (Id, usize);

/// How far a second a drag past an edge scrolls, for each point past it.
const PULL: f32 = 12.0;

impl<A> Geometry<A> {
    /// The words within an element that can be selected, in order.
    fn leaves(&self, scope: Id) -> Vec<usize> {
        // Of each place: whether it is in the scope, and may be selected.
        let mut within = Vec::with_capacity(self.places.len());
        let mut leaves = Vec::new();
        for (at, place) in self.places.iter().enumerate() {
            let node = &place.node;
            let parent = place.parent.is_some_and(|up| within[up]);
            let own = (parent || node.id == scope) && !node.says.aside && !node.is_control();
            within.push(own);
            let reads = match &node.is {
                Is::Words(_) => true,
                Is::Slot(kept) => kept.borrow_mut().reads().is_some(),
                _ => false,
            };
            if own && reads {
                leaves.push(at);
            }
        }
        leaves
    }

    fn up(&self, from: usize) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(Some(from), |at| self.places[*at].parent)
    }

    /// The nearest thing around a place whose words are selected together.
    fn scope(&self, from: usize) -> Option<Id> {
        let mut up = self.up(from).map(|at| &self.places[at].node);
        let found = up.find(|node| node.says.selects.is_some() || node.says.aside);
        found.filter(|node| !node.says.aside).map(|node| node.id)
    }

    /// What copying puts between two leaves: a tab across a row and a new
    /// line down anything else, unless the screen says otherwise.
    fn between(&self, above: usize, below: usize) -> &'static str {
        let over: Vec<usize> = self.up(above).collect();
        let mut last = below;
        for at in self.up(below) {
            if over.contains(&at) {
                let usual = match self.places[at].node.is {
                    Is::Row => "\t",
                    _ => "\n",
                };
                return self.places[last].node.says.joined.unwrap_or(usual);
            }
            last = at;
        }
        "\n"
    }
}

impl<A> Place<A> {
    fn read<R>(&self, read: impl FnOnce(&mut dyn Reads) -> R) -> Option<R> {
        match &self.node.is {
            Is::Words(words) => Some(read(&mut *words.borrow_mut())),
            Is::Slot(kept) => kept.borrow_mut().reads().map(read),
            _ => None,
        }
    }

    /// What a selection of its words covers of what shows, in the window.
    pub(crate) fn washes(&self, fonts: &mut Fonts, words: Range<usize>) -> Vec<Rect> {
        let from = self.inside().at();
        let shown = self.clip.rect;
        let shows = shown.y - from.y..shown.bottom() - from.y;
        let boxes = self.read(|reads| reads.washes(fonts, words, shows));
        let boxes = boxes.unwrap_or_default().into_iter();
        boxes.map(|it| it.moved(from)).collect()
    }

    /// Every link in an element's words, with where its words are.
    pub(crate) fn links(&self) -> Vec<(usize, Vec<Rect>)> {
        let Is::Words(words) = &self.node.is else {
            return Vec::new();
        };
        if self.node.says.links.is_empty() {
            return Vec::new();
        }
        let words = words.borrow();
        let mut at = 0;
        let mut found: Vec<(usize, Range<usize>)> = Vec::new();
        for span in &words.paragraph().spans {
            let here = at..at + span.words.len();
            at = here.end;
            match (span.link, found.last_mut()) {
                (Some(link), Some((last, range))) if *last == link && range.end == here.start => {
                    range.end = here.end;
                }
                (Some(link), _) => found.push((link, here)),
                (None, _) => {}
            }
        }
        let from = self.inside().at();
        let Some(shaped) = words.set() else {
            return Vec::new();
        };
        let boxes = |range| shaped.washes(range).into_iter().map(|it| it.moved(from));
        found
            .into_iter()
            .map(|(link, range)| (link, boxes(range).collect()))
            .collect()
    }

    /// Where what is in it goes.
    pub(crate) fn inside(&self) -> Rect {
        let [top, right, bottom, left] = self.node.style.pad;
        let Rect {
            x,
            y,
            width,
            height,
        } = self.at;
        rect(
            x + left,
            y + top,
            width - left - right,
            height - top - bottom,
        )
    }
}

impl<A> Node<A> {
    /// The words of one of its links.
    pub(crate) fn link_said(&self, link: usize) -> String {
        let Is::Words(words) = &self.is else {
            return String::new();
        };
        let words = words.borrow();
        let spans = words.paragraph().spans.iter();
        let said = spans.filter(|span| span.link == Some(link));
        said.map(|span| &*span.words).collect()
    }

    /// Its words as they are copied: what stands among them by its name.
    fn copied(&self, reads: &dyn Reads, words: Range<usize>) -> String {
        if self.kids.is_empty() {
            return reads.said(words);
        }
        let before = reads.said(0..words.start).matches(HOLE).count();
        let mut kids = self.kids.iter().skip(before);
        let mut said = String::new();
        for sign in reads.said(words).chars() {
            match sign {
                HOLE => said.extend(kids.next().map(|kid| format!("[{}]", kid.name()))),
                sign => said.push(sign),
            }
        }
        said
    }
}

impl<A: Clone + 'static> Ui<A> {
    /// The words nearest a place: those level with it before those above or
    /// below.
    fn mark_near(&mut self, scope: Id, at: Point) -> Option<Mark> {
        let geometry = self.geometry.clone();
        let leaves = geometry.leaves(scope).into_iter();
        let far = |place: &Place<A>| {
            let it = place.at;
            let past = |here: f32, from: f32, to: f32| (from - here).max(here - to).max(0.0);
            (past(at.y, it.y, it.bottom()), past(at.x, it.x, it.right()))
        };
        let near = leaves.min_by(|a, b| {
            let (a, b) = (far(&geometry.places[*a]), far(&geometry.places[*b]));
            a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
        })?;
        let place = &geometry.places[near];
        let fonts = &mut self.shop.fonts;
        let at = place.read(|reads| reads.nearest(fonts, at - place.inside().at()))?;
        Some(Mark {
            leaf: place.node.id,
            at,
        })
    }

    fn around_mark(&self, mark: Mark, by: By) -> (Mark, Mark) {
        let place = self.geometry.find(mark.leaf);
        let around = place.and_then(|place| place.read(|reads| reads.around(mark.at, by)));
        let around = around.unwrap_or(mark.at..mark.at);
        let to = |at| Mark { at, ..mark };
        (to(around.start), to(around.end))
    }

    /// The order of two marks on screen.
    fn is_before(&self, a: Mark, b: Mark) -> bool {
        let place = |mark: Mark| {
            let places = self.geometry.places.iter();
            let at = { places }.position(|place| place.node.id == mark.leaf);
            (at, mark.at)
        };
        place(a) < place(b)
    }

    /// A press where words can be selected. Says whether it was one.
    pub(crate) fn pick(&mut self, press: &Press, over: Option<usize>) -> bool {
        let at = self.in_points(press.at);
        let geometry = self.geometry.clone();
        let Some(scope) = over.and_then(|over| geometry.scope(over)) else {
            self.unpick();
            return false;
        };
        let Some(mark) = self.mark_near(scope, at) else {
            return false;
        };
        self.dirty = true;
        if press.modifiers.shift
            && let Some(picked) = self.picked.as_mut().filter(|it| it.scope == scope)
        {
            picked.held = Some(self.now);
            picked.to = mark;
            return true;
        }
        let by = By::clicks(press.clicks);
        let first = self.around_mark(mark, by);
        self.picked = Some(Picked {
            scope,
            from: first.0,
            to: first.1,
            first,
            by,
            held: Some(self.now),
        });
        true
    }

    pub(crate) fn unpick(&mut self) {
        self.dirty |= self.picked.take().is_some();
    }

    /// The pointer moved with the button held, or the words under it did.
    pub(crate) fn pick_on(&mut self) {
        let (Some(at), Some(picked)) = (self.pointer, self.picked.clone()) else {
            return;
        };
        if picked.held.is_none() {
            return;
        }
        // Past an edge it is what shows there that is selected, as far as it
        // has scrolled.
        let shows = self.scroller().map(|(_, at)| at);
        let at = shows.map_or(at, |it| {
            point(at.x, at.y.clamp(it.y, (it.bottom() - 1.0).max(it.y)))
        });
        let Some(mark) = self.mark_near(picked.scope, at) else {
            return;
        };
        let (from, to) = match picked.by {
            By::Letter => (picked.from, mark),
            by => {
                let here = self.around_mark(mark, by);
                match self.is_before(here.0, picked.first.0) {
                    true => (picked.first.1, here.0),
                    false if self.is_before(here.1, picked.first.1) => picked.first,
                    false => (picked.first.0, here.1),
                }
            }
        };
        if let Some(picked) = &mut self.picked
            && (picked.from, picked.to) != (from, to)
        {
            (picked.from, picked.to) = (from, to);
            self.dirty = true;
        }
    }

    /// The button was let go.
    pub(crate) fn pick_done(&mut self) {
        if let Some(picked) = &mut self.picked {
            picked.held = None;
        }
    }

    /// What scrolls the words being selected.
    fn scroller(&self) -> Option<(Id, Rect)> {
        let picked = self.picked.as_ref().filter(|it| it.held.is_some())?;
        let places = &self.geometry.places;
        let leaf = places
            .iter()
            .position(|it| it.node.id == picked.from.leaf)?;
        let mut up = self.geometry.up(leaf);
        let scroller = up.find(|at| matches!(places[*at].node.is, Is::Scroll | Is::List(_)))?;
        Some((places[scroller].node.id, places[scroller].at))
    }

    /// The same, and how far past its edge the pointer is.
    fn pulled(&self) -> Option<(Id, f32)> {
        let (id, at) = self.scroller()?;
        let pointer = self.pointer?;
        let past = (pointer.y - at.bottom()).max(0.0) - (at.y - pointer.y).max(0.0);
        (past != 0.0).then_some((id, past))
    }

    /// The element under the drag that scrolls sideways itself, and how far
    /// past its side the pointer is.
    fn pulled_aside(&self) -> Option<(usize, f32)> {
        let picked = self.picked.as_ref().filter(|it| it.held.is_some())?;
        let pointer = self.pointer?;
        let places = &self.geometry.places;
        let to = places.iter().position(|it| it.node.id == picked.to.leaf)?;
        let at = places[to].at;
        let past = (pointer.x - at.right()).max(0.0) - (at.x - pointer.x).max(0.0);
        let room = places[to].read(|reads| reads.room_aside())?;
        let can = (past < 0.0 && room[0] > 0.0) || (past > 0.0 && room[1] > 0.0);
        can.then_some((to, past))
    }

    /// Whether a drag held past an edge keeps scrolling by itself.
    pub(crate) fn is_pulling(&self) -> bool {
        self.pulled().is_some() || self.pulled_aside().is_some()
    }

    /// Scrolls on for a drag held past an edge.
    pub(crate) fn pull(&mut self) {
        let (down, aside) = (self.pulled(), self.pulled_aside());
        let now = self.now;
        let Some(since) = self.picked.as_mut().and_then(|it| it.held.as_mut()) else {
            return;
        };
        let since = std::mem::replace(since, now);
        let gone = now.saturating_sub(since).as_secs_f32().min(0.1) * PULL;
        if gone == 0.0 {
            return;
        }
        if let Some((id, past)) = down {
            if self.lists.contains_key(&id) {
                self.scroll_by(id, -past * gone);
            } else {
                *self.scrolls.entry(id).or_default() += past * gone;
            }
            (self.stale, self.dirty) = (true, true);
        }
        if let Some((place, past)) = aside {
            self.geometry.places[place].read(|reads| reads.aside(past * gone));
            (self.stale, self.dirty) = (true, true);
        }
    }

    /// The elements the selection begins and ends in. They have to stay in
    /// the layout for it to, on screen or not.
    pub(crate) fn picked_ends(&self) -> Option<[Id; 2]> {
        let picked = self.picked.as_ref()?;
        Some([picked.from.leaf, picked.to.leaf])
    }

    /// The selected words of each place that has some, by its number.
    pub(crate) fn picks(&self) -> Vec<(usize, Range<usize>)> {
        let Some(picked) = &self.picked else {
            return Vec::new();
        };
        let (from, to) = match self.is_before(picked.to, picked.from) {
            true => (picked.to, picked.from),
            false => (picked.from, picked.to),
        };
        let places = &self.geometry.places;
        let leaves = self.geometry.leaves(picked.scope);
        let place = |mark: Mark| {
            leaves
                .iter()
                .position(|it| places[*it].node.id == mark.leaf)
        };
        let (Some(first), Some(last)) = (place(from), place(to)) else {
            return Vec::new();
        };
        let picks = leaves[first..=last].iter().map(|at| {
            let place = &places[*at];
            let long = place.read(|reads| reads.long()).unwrap_or(0);
            let start = if place.node.id == from.leaf {
                from.at
            } else {
                0
            };
            let end = if place.node.id == to.leaf {
                to.at
            } else {
                long
            };
            (*at, start.min(long)..end.min(long))
        });
        picks.collect()
    }

    /// The selected words, as they are copied.
    pub fn picked_words(&mut self) -> Option<String> {
        // Those out of sight between its ends are part of it.
        if let Some((list, [a, b])) = self.picked_list() {
            self.with_rows_between(list, a, b);
        }
        let mut said = String::new();
        let mut last = None;
        for (at, words) in self.picks() {
            if let Some(last) = last {
                said.push_str(self.geometry.between(last, at));
            }
            let place = &self.geometry.places[at];
            let more = place.read(|reads| place.node.copied(reads, words));
            said.push_str(&more.unwrap_or_default());
            last = Some(at);
        }
        Some(said).filter(|said| !said.is_empty())
    }

    /// The list a selection is in, where that has rows, and its ends.
    fn picked_list(&self) -> Option<(Id, [Id; 2])> {
        let ends = self.picked_ends()?;
        let [(from, _), (to, _)] = [self.list_around(ends[0])?, self.list_around(ends[1])?];
        (from == to).then_some((from, ends))
    }

    pub(crate) fn copy_picked(&mut self) -> Option<Ask> {
        let text = Some(self.picked_words()?);
        Some(Ask::Copy(Clip {
            text,
            ..Clip::default()
        }))
    }

    /// Selects everything selected with what is selected now.
    pub(crate) fn pick_all(&mut self) {
        if let Some((list, _)) = self.picked_list()
            && let Some(picked) = &self.picked
            && self
                .list_around(picked.scope)
                .is_some_and(|it| it.0 == picked.scope)
        {
            // The whole of the list is what is selected in.
            self.with_all_rows(list);
        }
        let Some(picked) = &mut self.picked else {
            return;
        };
        let leaves = self.geometry.leaves(picked.scope);
        let (Some(first), Some(last)) = (leaves.first(), leaves.last()) else {
            return;
        };
        let places = &self.geometry.places;
        let long = places[*last].read(|reads| reads.long()).unwrap_or(0);
        let mark = |at: usize, letters| Mark {
            leaf: places[at].node.id,
            at: letters,
        };
        (picked.from, picked.to) = (mark(*first, 0), mark(*last, long));
        picked.first = (picked.from, picked.from);
        self.dirty = true;
    }

    /// The menu over selected words: what the screen offers for them, then
    /// Copy. Pressed beside a selection it takes the word there.
    pub(crate) fn pick_menu(&mut self, press: &Press, over: Option<usize>) -> Vec<Item<A>> {
        let geometry = self.geometry.clone();
        let Some(scope) = over.and_then(|over| geometry.scope(over)) else {
            return Vec::new();
        };
        let at = self.in_points(press.at);
        let Some(mark) = self.mark_near(scope, at) else {
            return Vec::new();
        };
        let picks = self.picks().into_iter();
        let mut here = picks.filter(|(at, _)| geometry.places[*at].node.id == mark.leaf);
        let on = here
            .any(|(_, words)| !words.is_empty() && (words.start..=words.end).contains(&mark.at));
        if !on {
            let word = Press {
                clicks: 2,
                ..*press
            };
            self.pick(&word, over);
            self.pick_done();
        }
        let Some(words) = self.picked_words() else {
            return Vec::new();
        };
        let scope = geometry.find(scope);
        let own = scope.and_then(|scope| scope.node.says.selects.as_ref()?.as_ref());
        let mut items = own.map_or(Vec::new(), |menu| menu(&words));
        items.push(Item::Edit {
            name: "Copy".to_owned(),
            edit: crate::window::Edit::Copy,
            on: true,
            shortcut: None,
        });
        items
    }

    // Links.

    /// The link at a place, as the element its words are in and its number,
    /// and where those words are.
    pub(crate) fn link_at(&mut self, at: Point) -> Option<(Pressed, Rect)> {
        let geometry = self.geometry.clone();
        let place = &geometry.places[*geometry.over(at).first()?];
        place.links().into_iter().find_map(|(link, boxes)| {
            let on = boxes.into_iter().find(|it| it.holds(at))?;
            Some(((place.node.id, link), on))
        })
    }

    pub(crate) fn link(&self, pressed: Pressed) -> Option<Rc<Link<A>>> {
        let place = self.geometry.find(pressed.0)?;
        place.node.says.links.get(pressed.1).cloned()
    }

    pub(crate) fn follow(&self, pressed: Pressed, came: &mut Came<A>) {
        if let Some(link) = self.link(pressed)
            && let Offer::Ready(action) = &link.press
        {
            came.actions.push(action.clone());
        }
    }
}

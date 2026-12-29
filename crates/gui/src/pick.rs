//! Selecting words on a screen, and the links in them.
//!
//! Whatever is inside an element that [`selects`](crate::el::El::selects) is
//! selected as one text, in the order it is painted. A selection is held by
//! the elements it begins and ends in, and so many letters into them: words
//! that arrive below, or a screen described again around it, leave it where
//! it was.

use std::ops::Range;
use std::rc::Rc;

use crate::caret::meeting;
use crate::edit::{paragraph_around, word_around};
use crate::el::{Came, Id, Is, Item, Kept, Link, Node, Picks, Words};
use crate::geom::{Point, Rect, point, rect};
use crate::text::{Fonts, HOLE};
use crate::touch::EDGE;
use crate::ui::{Geometry, Place, Ui};
use crate::window::{Ask, Clip, Edit, Press, Time};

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
    /// The word or paragraph here, or the start of the letter. That may be
    /// asked of a place told before the words were rewritten.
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
            By::Letter => {
                let at = words.floor_char_boundary(at);
                at..at
            }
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
    /// A finger selected it: it has handles, and a menu beside it.
    fingers: bool,
    /// Where in the words the finger on a handle was last, where the end it
    /// holds has whole words as it goes outward.
    outward: Option<Mark>,
}

/// Where what a finger selected begins and ends.
pub(crate) struct Ends {
    pub carets: [Rect; 2],
    pub shows: Rect,
    pub before: usize,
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

    /// The nearest thing around a place whose words are selected together.
    pub(crate) fn scope(&self, from: usize) -> Option<Id> {
        let mut up = self.within(from).map(|at| &self.places[at].node);
        let found = up.find(|node| node.says.selects.is_some() || node.says.aside);
        found.filter(|node| !node.says.aside).map(|node| node.id)
    }

    /// All the words of a place, as they are copied.
    pub(crate) fn words_in(&self, scope: Id) -> String {
        let leaves = self.leaves(scope).into_iter().map(|at| {
            let long = self.places[at].read(|reads| reads.long());
            (at, 0..long.unwrap_or(0))
        });
        self.copied(leaves)
    }

    fn copied(&self, picks: impl IntoIterator<Item = (usize, Range<usize>)>) -> String {
        let mut said = String::new();
        let mut last = None;
        for (at, words) in picks {
            if let Some(last) = last {
                said.push_str(self.between(last, at));
            }
            let place = &self.places[at];
            let more = place.read(|reads| place.node.copied(reads, words));
            said.push_str(&more.unwrap_or_default());
            last = Some(at);
        }
        said
    }

    /// What copying puts between two leaves: a tab across a row and a new
    /// line down anything else, unless the screen says otherwise.
    fn between(&self, above: usize, below: usize) -> &'static str {
        let over: Vec<usize> = self.within(above).collect();
        let mut last = below;
        for at in self.within(below) {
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
            fingers: false,
            outward: None,
        });
        true
    }

    pub(crate) fn unpick(&mut self) {
        self.dirty |= self.picked.take().is_some();
    }

    /// The same of what a finger selected in something kept, but for the one
    /// that hears of the finger itself.
    pub(crate) fn unpick_kept(&mut self, but: Option<Id>) {
        let Some((at, _)) = self.kept_ends().or_else(|| self.kept_offer()) else {
            return;
        };
        let node = &self.geometry.places[at].node;
        if let Is::Slot(kept) = &node.is
            && Some(node.id) != but
        {
            kept.borrow_mut().unpick();
            self.dirty = true;
        }
    }

    /// The pointer moved with the button held, or the words under it did.
    pub(crate) fn pick_on(&mut self) {
        let (Some(at), Some(picked)) = (self.picks_at(), self.picked.clone()) else {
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
            By::Letter => {
                let was = picked.outward;
                let to = was.map_or(mark, |was| self.outward(&picked, was, mark));
                (picked.from, to)
            }
            by => {
                let here = self.around_mark(mark, by);
                match self.is_before(here.0, picked.first.0) {
                    true => (picked.first.1, here.0),
                    false if self.is_before(here.1, picked.first.1) => picked.first,
                    false => (picked.first.0, here.1),
                }
            }
        };
        let Some(picked) = &mut self.picked else {
            return;
        };
        picked.outward = picked.outward.map(|_| mark);
        if (picked.from, picked.to) != (from, to) {
            (picked.from, picked.to) = (from, to);
            self.dirty = true;
        }
    }

    /// Where the end of a selection is that has whole words as it goes away
    /// from the other and letters as it comes back, or goes on in a word it
    /// came back into.
    fn outward(&self, picked: &Picked, was: Mark, now: Mark) -> Mark {
        if now == was {
            return picked.to;
        }
        let backwards = self.is_before(now, picked.from);
        let further = |a: Mark, b: Mark| match backwards {
            true => self.is_before(a, b),
            false => self.is_before(b, a),
        };
        let word = self.around_mark(now, By::Word);
        let (near, far) = match backwards {
            true => (word.1, word.0),
            false => word,
        };
        let is_in_it = further(picked.to, near) && further(far, picked.to);
        match !further(now, was) || now == near || is_in_it {
            true => now,
            false => far,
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
        let mut up = self.geometry.within(leaf);
        let scroller = up.find(|at| matches!(places[*at].node.is, Is::List(_)))?;
        Some((places[scroller].node.id, places[scroller].at))
    }

    /// Where the words being selected are selected to.
    fn picks_at(&self) -> Option<Point> {
        match &self.finger {
            Some(finger) => finger.picks_at(),
            None => self.pointer,
        }
    }

    /// The same, and how far past its edge the pointer is.
    fn pulled(&self) -> Option<(Id, f32)> {
        // One that only rests on a word near an end is to have that word.
        if self.finger_rests() {
            return None;
        }
        let (id, at) = self.scroller()?;
        let at = match (&self.finger, self.geometry.find(id)) {
            // Short of its ends, and of what lies over them.
            (Some(_), Some(list)) => {
                let clear = list.inside();
                let height = (clear.height - 2.0 * EDGE).max(0.0);
                rect(clear.x, clear.y + EDGE, clear.width, height)
            }
            _ => at,
        };
        let pointer = self.picks_at()?;
        let past = (pointer.y - at.bottom()).max(0.0) - (at.y - pointer.y).max(0.0);
        (past != 0.0).then_some((id, past))
    }

    /// What the drag has reached that scrolls sideways, and how far past its
    /// side the pointer is.
    fn pulled_aside(&self) -> Option<(usize, f32)> {
        let picked = self.picked.as_ref().filter(|it| it.held.is_some())?;
        let pointer = self.picks_at()?;
        let places = &self.geometry.places;
        let to = places.iter().position(|it| it.node.id == picked.to.leaf)?;
        self.geometry.within(to).find_map(|up| {
            let at = places[up].at;
            let past = (pointer.x - at.right()).max(0.0) - (at.x - pointer.x).max(0.0);
            let room = match &places[up].node.is {
                Is::Sideways(aside) => aside.borrow().room(),
                _ => places[up].read(|reads| reads.room_aside())?,
            };
            let can = (past < 0.0 && room[0] > 0.0) || (past > 0.0 && room[1] > 0.0);
            can.then_some((up, past))
        })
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
            self.scroll_by(id, -past * gone);
        }
        if let Some((place, past)) = aside {
            let place = &self.geometry.places[place];
            match &place.node.is {
                Is::Sideways(aside) => Some(aside.borrow_mut().go(past * gone)),
                _ => place.read(|reads| reads.aside(past * gone)),
            };
            (self.stale, self.dirty) = (true, true);
        }
    }

    // Under a finger.

    /// Takes the word nearest a place, and whether there was one.
    pub(crate) fn pick_word(&mut self, at: Point) -> bool {
        let geometry = self.geometry.clone();
        let over = geometry.over(at).first().copied();
        let scope = over
            .filter(|over| geometry.places[*over].read(|_| ()).is_some())
            .and_then(|over| geometry.scope(over));
        let mark = scope.and_then(|scope| Some((scope, self.mark_near(scope, at)?)));
        let Some((scope, mark)) = mark else {
            return false;
        };
        let mut first = self.around_mark(mark, By::Word);
        // On the last letter of a word the nearest place is after it, where
        // the space is.
        let place = geometry.find(mark.leaf);
        let is_blank = |(from, to): (Mark, Mark)| {
            let said = place.and_then(|it| it.read(|reads| reads.said(from.at..to.at)));
            said.is_none_or(|said| said.trim().is_empty())
        };
        if is_blank(first) && first.0.at > 0 {
            let at = first.0.at - 1;
            let letter = self.around_mark(Mark { at, ..mark }, By::Letter).0;
            first = self.around_mark(letter, By::Word);
        }
        self.picked = Some(Picked {
            scope,
            from: first.0,
            to: first.1,
            first,
            by: By::Word,
            held: Some(self.now),
            fingers: true,
            outward: None,
        });
        self.dirty = true;
        true
    }

    /// Whether a finger here would select words.
    pub(crate) fn has_words(&self, at: Point) -> bool {
        let over = self.geometry.over(at).first().copied();
        over.is_some_and(|over| {
            self.geometry.places[over].read(|_| ()).is_some() && self.geometry.scope(over).is_some()
        })
    }

    /// The carets a finger's selection is between, the first first, and what
    /// of the window they show in; and before which place they are painted, to
    /// be over all of the list they are in and under what is over that.
    pub(crate) fn pick_ends(&mut self) -> Option<Ends> {
        let Some(picked) = self.picked.as_ref().filter(|it| it.fingers) else {
            let (at, carets) = self.kept_ends()?;
            let place = &self.geometry.places[at];
            return Some(Ends {
                carets,
                shows: place.clip.rect.both(place.at),
                before: self.after(at),
            });
        };
        let scope = picked.scope;
        let around = self
            .list_around(scope)
            .or(self.list_around(picked.from.leaf));
        let within = self.geometry.at(around.map_or(scope, |(list, _)| list))?;
        let picks = self.picks();
        let geometry = self.geometry.clone();
        let mut washes = picks.into_iter().map(|(at, words)| {
            let place = &geometry.places[at];
            place.washes(&mut self.shop.fonts, words)
        });
        let first = washes.next()?;
        let last = washes.last().unwrap_or_else(|| first.clone());
        let (first, last) = (first.first()?, last.last()?);
        let caret = |x: f32, it: &Rect| rect(x, it.y, 0.0, it.height);
        let holder = &geometry.places[within];
        Some(Ends {
            carets: [caret(first.x, first), caret(last.right(), last)],
            shows: holder.clip.rect.both(holder.at),
            before: self.after(within),
        })
    }

    /// The first place that is no part of this one.
    fn after(&self, whole: usize) -> usize {
        let geometry = &self.geometry;
        let mut after = whole + 1..geometry.places.len();
        after
            .find(|&at| !geometry.within(at).any(|up| up == whole))
            .unwrap_or(geometry.places.len())
    }

    /// The ends of what a finger selected in something kept, and its place.
    pub(crate) fn kept_ends(&self) -> Option<(usize, [Rect; 2])> {
        self.kept_with(|kept| kept.ends())
    }

    /// Where a finger asked something kept for a menu, as both its ends.
    pub(crate) fn kept_offer(&self) -> Option<(usize, [Rect; 2])> {
        self.kept_with(|kept| kept.offers_at().map(|at| [at, at]))
    }

    fn kept_with<T>(&self, has: impl Fn(&dyn Kept<A>) -> Option<T>) -> Option<(usize, T)> {
        let geometry = &self.geometry;
        let places = geometry.places.iter().enumerate();
        places
            .filter(|(at, _)| geometry.lives(*at))
            .find_map(|(at, place)| match &place.node.is {
                Is::Slot(kept) => Some((at, has(&*kept.borrow())?)),
                _ => None,
            })
    }

    /// A finger takes one end of its selection, the first or the last.
    pub(crate) fn pick_up(&mut self, last: bool) {
        let Some(picked) = self.picked.clone() else {
            return;
        };
        let forwards = !self.is_before(picked.to, picked.from);
        let (from, to) = match forwards == last {
            true => (picked.from, picked.to),
            false => (picked.to, picked.from),
        };
        self.picked = Some(Picked {
            from,
            to,
            first: (from, from),
            by: By::Letter,
            outward: self.ways().by_words.then_some(to),
            held: Some(self.now),
            ..picked
        });
    }

    /// Where the words a finger selected are, for the menu beside them: all of
    /// them that shows. None while they are still being selected.
    pub(crate) fn picked_shows(&mut self) -> Option<Rect> {
        let picked = self.picked.as_ref();
        picked.filter(|it| it.fingers && it.held.is_none())?;
        let shows = self.pick_ends()?.shows;
        let geometry = self.geometry.clone();
        let boxes = self.picks().into_iter().flat_map(|(at, words)| {
            let place = &geometry.places[at];
            let shows = shows.both(place.clip.rect);
            let boxes = place.washes(&mut self.shop.fonts, words).into_iter();
            boxes.map(move |it| it.both(shows))
        });
        let boxes = boxes.filter(|it| !it.is_empty());
        boxes.reduce(|a, b| a.around(b))
    }

    /// What says what a menu over the selected words has of its own.
    pub(crate) fn picked_says(&self) -> Option<Picks<A>> {
        let scope = self.geometry.find(self.picked.as_ref()?.scope)?;
        scope.node.says.selects.clone()?
    }

    /// What the menu beside a finger's selection has, made once for each.
    pub(crate) fn picked_items(&mut self) -> Option<Vec<Item<A>>> {
        let words = self.picked_words()?;
        let own = self.picked_says().map_or(Vec::new(), |menu| menu(&words));
        let edits = |name: &str, edit| Item::Edit {
            name: name.to_owned(),
            edit,
            on: true,
            shortcut: None,
        };
        // Copying is what words are mostly selected for, and a phone shows
        // only the first few of these beside them. A line in it would put
        // what follows that behind an arrow.
        let mut own = own.split(|item| matches!(item, Item::Line));
        let first = own.next().unwrap_or_default().iter().cloned();
        let rest = own.flatten().cloned();
        let copy = [edits("Copy", Edit::Copy)].into_iter();
        let all = [edits("Select All", Edit::SelectAll)];
        Some(copy.chain(first).chain(all).chain(rest).collect())
    }

    /// Tells one selection from another.
    pub(crate) fn picked_marks(&self) -> Option<[(Id, usize); 2]> {
        let picked = self.picked.as_ref()?;
        Some([picked.from, picked.to].map(|mark| (mark.leaf, mark.at)))
    }

    /// Where words are being selected from, while the button is still down.
    pub(crate) fn picks_from(&self) -> Option<Id> {
        let picked = self.picked.as_ref()?;
        (picked.held.is_some() && picked.from != picked.to).then_some(picked.from.leaf)
    }

    /// Where words a finger has selected begin, for as long as they show: they
    /// have their handles and their menu, which a list that went on would take
    /// away from under the finger.
    pub(crate) fn picked_in_sight(&mut self) -> Option<Id> {
        self.picked_shows()?;
        Some(self.picked.as_ref()?.from.leaf)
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
            let words = place.read(|reads| {
                let letter = |mark: Mark| {
                    let here = mark.leaf == place.node.id;
                    here.then(|| reads.around(mark.at, By::Letter).start)
                };
                letter(from).unwrap_or(0)..letter(to).unwrap_or_else(|| reads.long())
            });
            (*at, words.unwrap_or(0..0))
        });
        picks.collect()
    }

    /// What is painted behind the selected words of each place, by its number.
    pub(crate) fn pick_washes(&mut self) -> Vec<(usize, Vec<Rect>)> {
        let geometry = self.geometry.clone();
        let picks = self.picks().into_iter();
        let mut washes: Vec<_> = picks
            .filter(|(_, words)| !words.is_empty())
            .map(|(at, words)| {
                let boxes = geometry.places[at].washes(&mut self.shop.fonts, words);
                (at, meeting(boxes))
            })
            .collect();
        // Lines of a file are a place each, with nothing between them: the
        // room they keep within themselves is between two lines as well.
        for next in 1..washes.len() {
            let (above, below) = washes.split_at_mut(next);
            let ((over, above), (under, below)) = (&mut above[next - 1], &mut below[0]);
            let (over, under) = (geometry.places[*over].at, geometry.places[*under].at);
            let edge = under.y;
            if over.x != under.x || (over.bottom() - edge).abs() > 0.01 {
                continue;
            }
            if let (Some(last), Some(first)) = (above.last_mut(), below.first_mut()) {
                last.height = edge - last.y;
                first.height = first.bottom() - edge;
                first.y = edge;
            }
        }
        washes
    }

    /// The selected words, as they are copied.
    pub fn picked_words(&mut self) -> Option<String> {
        // Those out of sight between its ends are part of it.
        if let Some((list, [a, b])) = self.picked_list() {
            self.with_rows_between(list, a, b);
        }
        let said = self.geometry.copied(self.picks());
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
            edit: Edit::Copy,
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
}

pub(crate) fn follow<A: Clone>(link: &Link<A>, came: &mut Came<A>) {
    came.actions.extend(link.press.ready().cloned());
}

//! A long list: a chat, a review, the lines of a file.
//!
//! Its rows are ordinary elements. Only those near the reader are described,
//! laid out and put among the places of everything else, so ten thousand rows
//! cost what a screenful does.
//!
//! What it keeps is not how far it is scrolled but where the reader is: a
//! line of a row, and how far down the view that line stands. Each layout
//! starts from that line and works outwards, so whatever happens above it (a
//! page of older rows, a picture that came late, another width) has nothing
//! to put right afterwards. How far down the whole list that is matters only
//! to the scroll bar, which is told from how tall the rows were last known to
//! be.
//!
//! Everything here is counted in whole pixels of the window, so that a line
//! held for hours has not crept.

use std::any::Any;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::hash::Hash;
use std::ops::{Deref, Range};
use std::panic::Location;
use std::rc::Rc;
use std::time::Duration;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::coast::{Bends, Coast, Pull, Room};
use crate::color::Shade;
use crate::el::{Align, AnyPart, El, Id, Is, Kind, Node, Part};
use crate::geom::{Point, Rect, Round, Size, rect, size};
use crate::heights::Heights;
use crate::layout::Shop;
use crate::pick::Reads;
use crate::text::Fonts;
use crate::ui::{Place, Ui};
use crate::window::{Fingers, Key, KeyPress, Modifiers, ScrollBars, Scrolling, Time};

/// What tells one row from the others for as long as it is in the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RowId(u64);

impl RowId {
    pub fn of(key: impl Hash) -> Self {
        Self(Id::ROOT.within(key).0)
    }
}

/// Where a list goes when it is told to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum To {
    /// Its last row, and to follow it from then on where it follows.
    End,
    /// A row, once it is there. A glide shows the way where it is short.
    Row { row: RowId, at: Spot, glides: bool },
    /// Nowhere: this row stays where it is on screen, whatever is about to
    /// happen around it.
    Stay(RowId),
}

/// Where in the view a row that was gone to stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spot {
    /// Its top this far below the line the list is read at: the top of the
    /// view, or the bottom of the head that stands there.
    Line(f32),
    /// A third of the way down, with what leads up to it above.
    Third,
    Middle,
    /// No further than brings all of it into sight.
    Near,
}

/// Somewhere to go, once for as long as the cause is the same.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Go {
    cause: Id,
    pub to: To,
}

impl Go {
    pub fn once(cause: impl Hash, to: To) -> Self {
        let cause = Id::ROOT.within(cause);
        Self { cause, to }
    }
}

/// Where the reader is.
pub struct Reading<'a, T> {
    /// They are at the end and are kept there as rows arrive.
    pub at_end: bool,
    /// The row at the line the list is read at, and how far below that line
    /// it starts.
    pub row: Option<&'a T>,
    pub below: f32,
    /// The rows in sight.
    pub seen: &'a [T],
    /// The first rows are near enough that any before them should be read in.
    pub wants_before: bool,
    /// The cause of the last [`Go`] it has carried out.
    went: Option<Id>,
    /// It moves no more, for now.
    pub rests: bool,
    /// They have moved it themselves since it opened or was last told to go
    /// somewhere.
    pub by_reader: bool,
}

impl<T> Reading<'_, T> {
    /// Whether the last [`Go`] it has carried out is this cause's.
    pub fn went_for(&self, cause: impl Hash) -> bool {
        self.went == Some(Id::ROOT.within(cause))
    }
}

/// Rows picked by the pointer.
pub struct Pick<'a, T> {
    /// Where the press went down.
    pub from: &'a T,
    /// The row it was let go on, or that a drag has come to. A drag comes to
    /// every row on its way, in order.
    pub to: &'a T,
    pub dragged: bool,
    pub modifiers: Modifiers,
}

/// How far above the end a reader who is moving the list still counts as
/// being there.
const SLACK: f32 = 24.0;
/// How far beyond the view rows are measured, so that they are ready before
/// they are scrolled to.
const AHEAD: f32 = 600.0;
/// How much around something is brought into sight with it.
const ROUND: f32 = 10.0;
/// The first rows are near when one of so many comes into sight, or the view
/// is within two of itself of the start.
const NEAR_START: usize = 20;
/// Further than this a glide would be a blur.
const FURTHEST_GLIDE: f32 = 1300.0;
const GLIDE: Duration = Duration::from_millis(320);
const PAGE_GLIDE: Duration = Duration::from_millis(180);
/// How long after a wheel's notch, or a coast's last push, the reader still
/// counts as moving the list.
const RESTS: Duration = Duration::from_millis(200);
/// The same for fingers on the pad, whose lifting may never be heard of.
const LOST: Duration = Duration::from_secs(1);
/// How long a bar that floats stays after the last move, and takes to go.
const BAR_STAYS: Duration = Duration::from_millis(900);
const BAR_FADES: Duration = Duration::from_millis(250);
/// What a page leaves in sight of the one before it.
const OVERLAP: f32 = 40.0;
const STEP: f32 = 40.0;
/// How near an edge a drag that picks makes the list run, and how fast, in
/// points a second.
const EDGE: f32 = 36.0;
const FINGERS_EDGE: f32 = 56.0;
const RUNS: Range<f32> = 120.0..1200.0;
/// No row is put further from the view than this: pixels past it are no longer
/// whole ones once they are counted in points.
const FAR: i64 = 1 << 20;
/// So many rows with something kept in them are as they were left when a
/// reader is back at them. What code keeps to be drawn is most of a long
/// chat's size, and all that is kept is gone through at every input.
const RESTS_MOST: usize = 64;
/// Over how much an end of a scroll with more past it fades.
const FADE: f32 = 28.0;
/// The room at the right that is the scroll bar's.
pub const BAR: f32 = 12.0;

/// How a list behaves, apart from what is in it.
#[derive(Clone, Debug)]
pub(crate) struct How {
    follows: bool,
    from_start: bool,
    covered: bool,
    lifts: bool,
    pages: bool,
    steps: bool,
    about: f32,
    go: Option<Go>,
    in_sight: Option<RowId>,
    fades: Option<(f32, Shade)>,
}

const PLAIN: How = How {
    follows: false,
    from_start: false,
    covered: false,
    lifts: false,
    pages: false,
    steps: false,
    about: 60.0,
    go: None,
    in_sight: None,
    fades: None,
};

/// Describes the row that far into the list.
type Describes<A, T> = dyn Fn(&[T], usize) -> Box<dyn AnyPart<A>>;

type Keys<A> = dyn Fn(&KeyPress) -> Option<A>;
type Tells<A, T> = dyn Fn(Reading<'_, T>) -> Vec<A>;
type Starts<T> = dyn Fn(&[T]) -> To;
type Picks<A, T> = dyn Fn(Pick<'_, T>) -> Option<A>;

/// A list being described. [`List::el`] makes it an element.
pub struct List<A, T> {
    key: Id,
    rows: Box<dyn Rows<T>>,
    id: fn(&T) -> RowId,
    part: Box<Describes<A, T>>,
    head: Option<fn(&T) -> bool>,
    notice: Option<fn(&T) -> bool>,
    under: Option<fn(&T) -> usize>,
    keys: Option<Box<Keys<A>>>,
    tells: Option<Box<Tells<A, T>>>,
    picks: Option<Box<Picks<A, T>>>,
    starts: Option<Box<Starts<T>>>,
    how: How,
    from: &'static Location<'static>,
}

/// Rows somebody else may hold too.
trait Rows<T> {
    fn rows(&self) -> &[T];
}

impl<T, R> Rows<T> for R
where
    R: Deref,
    R::Target: AsRef<[T]>,
{
    fn rows(&self) -> &[T] {
        (**self).as_ref()
    }
}

/// A list of rows that each depend on their own value alone. A row whose
/// value is the same is not described or laid out again.
///
/// The rows are shared, not copied, and two that point at the same value are
/// the same without looking further.
#[track_caller]
pub fn list<A, T, R>(
    key: impl Hash,
    rows: R,
    id: fn(&T) -> RowId,
    view: fn(&T) -> El<A>,
) -> List<A, T>
where
    A: 'static,
    T: Clone + PartialEq + 'static,
    R: Deref + 'static,
    R::Target: AsRef<[T]>,
{
    list_of(key, rows, id, |rows, at| rows[at].clone(), view)
}

/// The same, for rows that show more than their own value: whether one is
/// open, say, or how it joins the next. `value` gathers what a row shows, for
/// the rows near the reader only.
#[track_caller]
pub fn list_of<A, T, V, R>(
    key: impl Hash,
    rows: R,
    id: fn(&T) -> RowId,
    value: impl Fn(&[T], usize) -> V + 'static,
    view: fn(&V) -> El<A>,
) -> List<A, T>
where
    A: 'static,
    T: PartialEq + 'static,
    V: PartialEq + 'static,
    R: Deref + 'static,
    R::Target: AsRef<[T]>,
{
    List {
        key: Id::ROOT.within(key),
        rows: Box::new(rows),
        id,
        part: Box::new(move |rows, at| {
            Box::new(Part {
                value: value(rows, at),
                view,
            })
        }),
        head: None,
        notice: None,
        under: None,
        keys: None,
        tells: None,
        picks: None,
        starts: None,
        how: PLAIN,
        from: Location::caller(),
    }
}

impl<A: 'static, T: PartialEq + 'static> List<A, T> {
    /// It opens at its end, and a reader who is there stays there as rows
    /// arrive.
    pub fn follows(mut self) -> Self {
        self.how.follows = true;
        self
    }

    /// A reader at its very start sees what comes before the first row, or in a
    /// [notice](Self::notices) there, which moves the others down. One who
    /// went down keeps their line.
    pub fn from_start(mut self) -> Self {
        self.how.from_start = true;
        self
    }

    /// What comes in above the list covers its first lines, for a reader at
    /// its very start too, and does not move them.
    pub fn covered(mut self) -> Self {
        self.how.covered = true;
        self
    }

    /// What comes in under the list, as a keyboard does, lifts what is read
    /// with it rather than covering it, but for a finger that holds the rows.
    pub fn lifts(mut self) -> Self {
        self.how.lifts = true;
        self
    }

    /// The keys that page come here while nothing nearer the keyboard takes
    /// them.
    pub fn pages(mut self) -> Self {
        self.how.pages = true;
        self
    }

    /// Up and Down go between the rows that can be pressed, from the one that
    /// has the keyboard: one pressed has it. Escape lets it go.
    pub fn steps(mut self) -> Self {
        self.how.steps = true;
        self
    }

    /// How deep under others a row is: Left goes to the one it is under.
    pub fn under(mut self, under: fn(&T) -> usize) -> Self {
        self.under = Some(under);
        self
    }

    /// How tall a row is, about, until it is measured.
    pub fn about(mut self, height: f32) -> Self {
        self.how.about = height;
        self
    }

    /// Where it opens, if that is not its start, or its end where it follows.
    /// Asked once, as it opens.
    pub fn starts(mut self, to: impl Fn(&[T]) -> To + 'static) -> Self {
        self.starts = Some(Box::new(to));
        self
    }

    /// Goes somewhere each time the number is another.
    pub fn go(mut self, go: Option<Go>) -> Self {
        self.how.go = go;
        self
    }

    /// This row comes into sight as it is named, and again whenever the list
    /// is another height after that: a keyboard that comes up does not cover
    /// what one writes about.
    pub fn in_sight(mut self, row: Option<RowId>) -> Self {
        self.how.in_sight = row;
        self
    }

    /// It has no scroll bar: an end with more past it fades over this much
    /// into what is behind the list.
    pub fn fades(mut self, over: f32, into: Shade) -> Self {
        self.how.fades = Some((over, into));
        self
    }

    /// Rows that stand at the top, below any [padding](El::pads) there, for as
    /// long as what is under them does, up to the next.
    pub fn heads(mut self, head: fn(&T) -> bool) -> Self {
        self.head = Some(head);
        self
    }

    /// Rows that are not a place in what is read, such as one that says older
    /// rows are coming: the reader is never held by one, since what comes
    /// lands beside it.
    pub fn notices(mut self, notice: fn(&T) -> bool) -> Self {
        self.notice = Some(notice);
        self
    }

    /// A press on a row that nothing in it takes gives the list the keyboard,
    /// as Tab does, and it has the first word on what a key then does.
    pub fn keys(mut self, keys: impl Fn(&KeyPress) -> Option<A> + 'static) -> Self {
        self.keys = Some(Box::new(keys));
        self
    }

    /// Says where the reader is whenever that is somewhere else: which row at
    /// once, how far down it once the list rests, and that it rests.
    pub fn tells(mut self, tells: impl Fn(Reading<'_, T>) -> Vec<A> + 'static) -> Self {
        self.tells = Some(Box::new(tells));
        self
    }

    /// Rows are picked by pressing one, or by dragging over several; held
    /// near an edge, the list runs under the pointer. A drag says the
    /// row it was pressed on first, by itself. Where the list's words are
    /// selected, only what is [`aside`](El::aside) from them picks.
    pub fn picks(mut self, picks: impl Fn(Pick<'_, T>) -> Option<A> + 'static) -> Self {
        self.picks = Some(Box::new(picks));
        self
    }

    /// Takes the room there is. Its padding goes above the first row, below
    /// the last and beside them all, and scrolls with them.
    pub fn el(self) -> El<A> {
        let (key, from) = (self.key, self.from);
        El::from(Kind::List(Rc::new(self)), from)
            .id(key)
            .grow()
            .grow_down()
            .clip()
    }
}

/// A description of a list whatever its rows are.
pub(crate) trait Listed<A> {
    fn len(&self) -> usize;
    fn id(&self, at: usize) -> RowId;
    /// It is the very same rows as another's.
    fn is(&self, other: &dyn Listed<A>) -> bool;
    /// A row is the same as one of another's.
    fn same(&self, at: usize, other: &dyn Listed<A>, there: usize) -> bool;
    /// How a row is described; none for one that is an element already.
    fn part(&self, at: usize) -> Option<Box<dyn AnyPart<A>>>;
    fn has_heads(&self) -> bool;
    fn is_head(&self, at: usize) -> bool;
    fn is_notice(&self, at: usize) -> bool;
    /// How deep under others a row is, where rows are.
    fn under(&self, at: usize) -> Option<usize>;
    fn how(&self) -> &How;
    fn starts(&self) -> Option<To>;
    fn takes_keys(&self) -> bool;
    fn key(&self, press: &KeyPress) -> Option<A>;
    fn tells(&self) -> bool;
    fn tell(&self, told: &Told) -> Vec<A>;
    fn picks(&self) -> bool;
    fn pick(&self, from: usize, to: usize, dragged: bool, modifiers: Modifiers) -> Option<A>;
    fn any(&self) -> &dyn Any;
}

impl<A: 'static, T: PartialEq + 'static> List<A, T> {
    fn of<'a>(&self, other: &'a dyn Listed<A>) -> Option<&'a Self> {
        other.any().downcast_ref()
    }
}

impl<A: 'static, T: PartialEq + 'static> Listed<A> for List<A, T> {
    fn len(&self) -> usize {
        self.rows.rows().len()
    }

    fn id(&self, at: usize) -> RowId {
        (self.id)(&self.rows.rows()[at])
    }

    fn is(&self, other: &dyn Listed<A>) -> bool {
        self.of(other)
            .is_some_and(|other| std::ptr::eq(self.rows.rows(), other.rows.rows()))
    }

    fn same(&self, at: usize, other: &dyn Listed<A>, there: usize) -> bool {
        self.of(other)
            .is_some_and(|other| self.rows.rows()[at] == other.rows.rows()[there])
    }

    fn part(&self, at: usize) -> Option<Box<dyn AnyPart<A>>> {
        Some((self.part)(self.rows.rows(), at))
    }

    fn has_heads(&self) -> bool {
        self.head.is_some()
    }

    fn is_head(&self, at: usize) -> bool {
        self.head.is_some_and(|head| head(&self.rows.rows()[at]))
    }

    fn is_notice(&self, at: usize) -> bool {
        self.notice
            .is_some_and(|notice| notice(&self.rows.rows()[at]))
    }

    fn under(&self, at: usize) -> Option<usize> {
        self.under.map(|under| under(&self.rows.rows()[at]))
    }

    fn how(&self) -> &How {
        &self.how
    }

    fn starts(&self) -> Option<To> {
        let starts = self.starts.as_ref()?;
        Some(starts(self.rows.rows()))
    }

    fn takes_keys(&self) -> bool {
        self.keys.is_some()
    }

    fn key(&self, press: &KeyPress) -> Option<A> {
        self.keys.as_ref().and_then(|keys| keys(press))
    }

    fn tells(&self) -> bool {
        self.tells.is_some()
    }

    fn tell(&self, told: &Told) -> Vec<A> {
        let rows = self.rows.rows();
        self.tells.as_ref().map_or(Vec::new(), |tells| {
            tells(Reading {
                at_end: told.at_end,
                row: told.row.map(|(at, _)| &rows[at]),
                below: told.below,
                seen: &rows[told.seen.0.clone()],
                wants_before: told.before.is_some(),
                went: told.went,
                rests: told.rests,
                by_reader: told.by_reader,
            })
        })
    }

    fn picks(&self) -> bool {
        self.picks.is_some()
    }

    fn pick(&self, from: usize, to: usize, dragged: bool, modifiers: Modifiers) -> Option<A> {
        let rows = self.rows.rows();
        self.picks.as_ref().and_then(|picks| {
            picks(Pick {
                from: &rows[from],
                to: &rows[to],
                dragged,
                modifiers,
            })
        })
    }

    fn any(&self) -> &dyn Any {
        self
    }
}

/// What a [`scroll`](crate::el::scroll) is a list of: one row, that is an
/// element already.
pub(crate) struct One;

impl<A> Listed<A> for One {
    fn len(&self) -> usize {
        1
    }
    fn id(&self, _: usize) -> RowId {
        RowId(0)
    }
    fn is(&self, other: &dyn Listed<A>) -> bool {
        other.any().is::<Self>()
    }
    fn same(&self, _: usize, _: &dyn Listed<A>, _: usize) -> bool {
        false
    }
    fn part(&self, _: usize) -> Option<Box<dyn AnyPart<A>>> {
        None
    }
    fn has_heads(&self) -> bool {
        false
    }
    fn is_head(&self, _: usize) -> bool {
        false
    }
    fn is_notice(&self, _: usize) -> bool {
        false
    }
    fn under(&self, _: usize) -> Option<usize> {
        None
    }
    fn how(&self) -> &How {
        &PLAIN
    }
    fn starts(&self) -> Option<To> {
        None
    }
    fn takes_keys(&self) -> bool {
        false
    }
    fn key(&self, _: &KeyPress) -> Option<A> {
        None
    }
    fn tells(&self) -> bool {
        false
    }
    fn tell(&self, _: &Told) -> Vec<A> {
        Vec::new()
    }
    fn picks(&self) -> bool {
        false
    }
    fn pick(&self, _: usize, _: usize, _: bool, _: Modifiers) -> Option<A> {
        None
    }
    fn any(&self) -> &dyn Any {
        self
    }
}

/// Where the reader is, as it was last told.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Told {
    at_end: bool,
    row: Option<(usize, RowId)>,
    below: f32,
    seen: (Range<usize>, Option<[RowId; 2]>),
    /// The first row, where those before it are wanted. Another first row
    /// asks again.
    before: Option<RowId>,
    went: Option<Id>,
    rests: bool,
    by_reader: bool,
}

impl Told {
    /// It is the same but for how far down the row the reader is, and for
    /// which row that is while the list goes along with what comes at its end:
    /// they have gone nowhere.
    fn nearly(&self, other: &Self) -> bool {
        let follows = self.at_end && other.at_end;
        let of = |it: &Self| {
            let row = it.row.filter(|_| !follows).map(|it| it.1);
            (it.at_end, row, it.before, it.went, it.by_reader)
        };
        of(self) == of(other)
    }

    fn is(&self, other: &Self) -> bool {
        self.nearly(other)
            && (self.below, self.rests) == (other.below, other.rests)
            && self.seen.1 == other.seen.1
    }
}

/// The view as it was last laid out, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct View {
    /// Where it starts, from the top of the window.
    pub base: i32,
    pub height: i32,
    /// Above the first row and below the last.
    pub pad: [i32; 2],
    /// Over how much of either end what goes on past it fades.
    pub fades: i32,
    /// The width of a row, in points.
    pub width: f32,
    pub scale: f32,
    /// How far it goes on past its beginning, to what is over that, and how
    /// far down a title has gone under what covers its top.
    pub start: [i32; 2],
    /// How far it follows a finger past its beginning before that gives way.
    pub free: f32,
    /// How its ends give way. Until fingers have been on it, as the window's
    /// do.
    pub bends: Bends,
}

impl Default for View {
    fn default() -> Self {
        Self {
            base: 0,
            height: 0,
            pad: [0; 2],
            fades: 0,
            width: 0.0,
            scale: 0.0,
            start: [0; 2],
            free: 0.0,
            bends: Bends::Mac,
        }
    }
}

impl View {
    fn room(&self) -> Room {
        Room {
            long: self.height as f32,
            free: self.free,
        }
    }

    fn px(&self, points: f32) -> i32 {
        whole(points * self.scale)
    }
}

/// The nearest whole pixel, always the same way for one halfway between two:
/// places divided by the scale and multiplied by it again come back a hair to
/// either side.
pub(crate) fn whole(px: f32) -> i32 {
    (px + 0.5 + HAIR).floor() as i32
}

const HAIR: f32 = 0.01;

/// The whole pixels something so tall takes.
pub(crate) fn tall(px: f32) -> i32 {
    (px - HAIR).ceil() as i32
}

/// How far from its place, in points, what was pulled past an end no longer
/// takes a touch for one that stops it.
const NEARLY_BACK: f32 = 16.0;

/// A line of a row and where it stands.
#[derive(Clone, Debug)]
struct Held {
    row: RowId,
    at: usize,
    /// Where the row started when it was held, from the top of the view.
    y: i32,
    /// The elements it is in, from the row inwards, and how far below the
    /// row's start each stood. Any of them can go; the innermost left holds.
    path: Vec<(Id, i32)>,
    /// Where its line starts in the innermost one's words, and how far down
    /// that line's letters stand.
    word: Option<(usize, i32)>,
}

impl Held {
    fn row(row: RowId, at: usize, y: i32) -> Self {
        Self {
            row,
            at,
            y,
            path: Vec::new(),
            word: None,
        }
    }

    /// Whether the innermost element it is in is still there.
    fn is_in<A>(&self, mut node: &Node<A>) -> bool {
        self.path.iter().skip(1).all(|(id, _)| {
            let kid = node.kids.iter().find(|kid| kid.id == *id);
            kid.inspect(|kid| node = kid).is_some()
        })
    }

    /// Where the row starts now that the line in it stands where it did.
    fn top<A>(&self, node: &Node<A>, shop: &mut Shop, mut room: Size, scale: f32) -> i32 {
        let (mut node, mut down) = (node, 0.0);
        let mut moved = 0;
        for (depth, (id, was)) in self.path.iter().enumerate() {
            if depth > 0 {
                let kids = node.places(shop, room);
                let Some(kid) = node.kids.iter().position(|kid| kid.id == *id) else {
                    return self.y - moved;
                };
                down += kids[kid].y;
                (node, room) = (&*node.kids[kid], kids[kid].size());
            }
            moved = whole(down * scale) - was;
        }
        if let Some((word, was)) = self.word {
            let stands = read(node, shop, room.width, |reads, fonts| {
                reads.letters_at(fonts, word)
            });
            if let Some(stands) = stands {
                moved = whole((down + node.style.pad[0] + stands) * scale) - was;
            }
        }
        self.y - moved
    }
}

/// The first thing in an element that takes the keyboard, or the last.
fn stop_in<A>(node: &Node<A>, back: bool) -> Option<Id> {
    let mut kids = node.kids.iter();
    let own = || node.takes_keys().then_some(node.id);
    match back {
        false => own().or_else(|| kids.find_map(|kid| stop_in(kid, back))),
        true => kids.rev().find_map(|kid| stop_in(kid, back)).or_else(own),
    }
}

/// Asks the words of an element something, set at the width it has. Places
/// down are from where they start, inside its padding.
fn read<A, R>(
    node: &Node<A>,
    shop: &mut Shop,
    width: f32,
    ask: impl FnOnce(&mut dyn Reads, &mut Fonts) -> Option<R>,
) -> Option<R> {
    let [_, right, _, left] = node.style.pad;
    let width = width - left - right;
    match &node.is {
        Is::Words(words) => {
            let mut words = words.borrow_mut();
            words.lines(&mut shop.fonts, width);
            ask(&mut *words, &mut shop.fonts)
        }
        Is::Slot(kept) => {
            let mut kept = kept.borrow_mut();
            kept.height(shop, width);
            ask(kept.reads()?, &mut shop.fonts)
        }
        _ => None,
    }
}

/// Finds the first line that ends below a place in a row. It is told by the
/// elements it is in; a line of words is taken before a box beside it.
fn line_at<A>(
    node: &Node<A>,
    shop: &mut Shop,
    room: Size,
    (down, y): (f32, f32),
    scale: f32,
    path: &mut Vec<(Id, i32)>,
) -> Option<(usize, i32)> {
    path.push((node.id, whole(down * scale)));
    let from = down + node.style.pad[0];
    let line = read(node, shop, room.width, |reads, fonts| {
        reads.line_below(fonts, y - from)
    });
    if let Some((word, stands)) = line {
        return Some((word, whole((from + stands) * scale)));
    }
    let depth = path.len();
    let kids = node.places(shop, room);
    let mut first = None;
    for (kid, at) in node.kids.iter().zip(kids.iter()) {
        if at.height <= 0.0 || down + at.bottom() <= y {
            continue;
        }
        let word = line_at(kid, shop, at.size(), (down + at.y, y), scale, path);
        if word.is_some() {
            return word;
        }
        first.get_or_insert_with(|| path[depth..].to_vec());
        path.truncate(depth);
    }
    path.extend(first.unwrap_or_default());
    None
}

/// Where a layout starts from, where that is not the line held.
#[derive(Clone, Copy, Debug)]
enum Aim {
    Start,
    End,
    /// This row's start this far below the top of the view.
    Row(usize, i32),
    /// So far below the start of the list, as tall as its rows are known to
    /// be.
    Down(i64),
}

#[derive(Clone, Copy, Debug)]
struct Glide {
    at: usize,
    /// Where the row is to start.
    to: i32,
    began: Option<Time>,
    done: f32,
    over: Time,
    /// The reader's own doing, by a key.
    reader: bool,
}

/// The scroll bar while it is held.
#[derive(Clone, Copy, Debug)]
struct Drag {
    /// Where on it the pointer took it.
    grip: f32,
    /// Where it starts: under the pointer, whatever the rows on the way turn
    /// out to measure.
    at: f32,
}

/// Whether what the reader holds is what they pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Latched {
    No,
    /// It changed, and stays put until other rows do.
    Now,
    /// It was to stay put until the reader moves.
    Long,
}

/// A press that picks rows.
#[derive(Clone, Copy, Debug)]
struct Picking {
    /// The row it was pressed on, and the one it has reached.
    rows: [usize; 2],
    /// The pointer, below the top of the view.
    y: f32,
    dragged: bool,
    by_finger: bool,
    modifiers: Modifiers,
    ran: Time,
}

struct Near<A> {
    at: usize,
    node: Option<Rc<Node<A>>>,
    /// Which layout it was measured in, and whether that was of this
    /// description.
    round: u32,
    level: bool,
}

/// A row where it is put.
pub(crate) struct Put<A> {
    pub node: Rc<Node<A>>,
    pub y: i32,
    pub tall: i32,
    pub kind: PutAs,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PutAs {
    /// It stands at the top while its rows pass under it.
    Head,
    Row,
    /// All of it, in sight or not: the keyboard, a press or an end of what is
    /// selected is somewhere in it.
    Whole,
}

/// How many of the first `most` are so, where none is after one that is not.
fn halves(most: usize, so: impl Fn(usize) -> bool) -> usize {
    let (mut from, mut to) = (0, most);
    while from < to {
        let middle = (from + to) / 2;
        match so(middle) {
            true => from = middle + 1,
            false => to = middle,
        }
    }
    from
}

/// What is kept of a list.
pub(crate) struct Roll<A> {
    id: Id,
    list: Rc<dyn Listed<A>>,
    /// How tall each row was when it was last measured, or is about.
    tall: Heights,
    near: FxHashMap<RowId, Near<A>>,
    /// What is kept by id in rows that are no longer near, so that a row come
    /// back to is as it was left.
    resting: VecDeque<(RowId, Vec<Id>)>,
    /// The one row of what only scrolls.
    only: Option<Rc<Node<A>>>,
    view: View,
    round: u32,

    /// The rows laid out, and where the first starts and the last ends.
    rows: Range<usize>,
    top: i32,
    bottom: i32,
    /// The head standing at the top: which row, where, and how tall.
    stuck: Option<(usize, i32, i32)>,

    held: Option<Held>,
    aim: Option<Aim>,
    opened: bool,
    went: Option<Id>,
    /// The row last brought into sight, and how tall the view was then.
    brought: Option<(RowId, i32)>,
    following: bool,
    /// The row pressed, and in which screen the answer to that is due.
    pressed: Option<(u64, Held)>,
    /// What is held stays put for a press, even from the end.
    latched: Latched,
    /// Room left empty under the last row, for a row closed under the pointer
    /// to stay there.
    blank: i32,

    /// When the reader last moved it, and whether their fingers are on it.
    moved: Option<Time>,
    fingers: bool,
    /// The row it was at as it was last laid out, and since when: at the end
    /// rows that come take it along.
    since: Option<(RowId, Time)>,
    /// What moved it since it was last laid out, if the reader did.
    pushed: Option<Scrolling>,
    /// What is left of moves that were not whole pixels.
    part: f32,
    /// How fast it last coasted, in pixels a second.
    speed: f32,
    pull: Pull,
    /// Whose finger last moved it, if one did, and whether it still holds it.
    finger: Option<(Fingers, bool)>,
    /// It goes on by itself after a finger let it go. What the system coasts
    /// it tells as [`Scrolling::Momentum`].
    coast: Option<Coast>,
    glide: Option<Glide>,
    drag: Option<Drag>,
    picking: Option<Picking>,

    settled: Time,
    told: Option<Told>,
    now_at: Option<Told>,
    said: Vec<A>,
    /// Rows to be put in place for one layout, however far they are.
    asked_for: Option<Range<usize>>,
    /// Rows that are in place though they may be out of sight.
    extra: Vec<usize>,
}

impl<A> Roll<A> {
    pub fn takes_keys(&self) -> bool {
        self.list.takes_keys()
    }

    /// How much there is above the view, and below it. Less than none is above
    /// it where what is over its beginning has been pulled in.
    pub(crate) fn beyond(&self) -> [i64; 2] {
        let above = self.tall.above(self.rows.start) + i64::from(self.view.pad[0] - self.top);
        let below = self.tall.above(self.tall.len()) - self.tall.above(self.rows.end);
        let below = below + i64::from(self.bottom + self.view.pad[1] - self.view.height);
        [above, below]
    }

    /// There is more of it than shows.
    pub fn has_more(&self) -> bool {
        self.beyond().iter().any(|it| *it > 0)
    }
}

impl<A: 'static> Roll<A> {
    pub fn new(id: Id, list: Rc<dyn Listed<A>>) -> Self {
        let how = list.how();
        Self {
            id,
            tall: Heights::default(),
            near: FxHashMap::default(),
            resting: VecDeque::new(),
            only: None,
            view: View::default(),
            round: 0,
            rows: 0..0,
            top: 0,
            bottom: 0,
            stuck: None,
            held: None,
            aim: None,
            opened: false,
            brought: None,
            went: how.go.map(|go| go.cause),
            following: how.follows,
            pressed: None,
            latched: Latched::No,
            blank: 0,
            moved: None,
            fingers: false,
            pushed: None,
            part: 0.0,
            speed: 0.0,
            pull: Pull::default(),
            finger: None,
            coast: None,
            glide: None,
            drag: None,
            picking: None,
            settled: Time::ZERO,
            since: None,
            told: None,
            now_at: None,
            said: Vec::new(),
            asked_for: None,
            extra: Vec::new(),
            list,
        }
    }

    pub fn only(&mut self, only: Option<&Rc<Node<A>>>) {
        self.only = only.cloned();
    }

    pub fn picks(&self) -> bool {
        self.list.picks()
    }

    pub fn takes_presses(&self) -> bool {
        self.list.picks() || self.list.takes_keys()
    }

    pub fn pages(&self) -> bool {
        self.list.how().pages
    }

    // Another description.

    /// Takes a new description, and carries over what is known of the rows
    /// that are in both. `show` counts the screens shown, and `is` says
    /// whether a row would read as it was last drawn.
    pub fn update(
        &mut self,
        list: Rc<dyn Listed<A>>,
        show: u64,
        is: impl Fn(Id, &dyn AnyPart<A>) -> bool,
    ) {
        let mut at_start = list.how().from_start
            && !self.rows.is_empty()
            && self.beyond()[0] <= 0
            && self.glide.is_none();
        if let Some(go) = list.how().go
            && let To::Stay(row) = go.to
            && Some(go.cause) != self.went
        {
            self.went = Some(go.cause);
            let stays = self.placed().find(|(at, ..)| self.list.id(*at) == row);
            if let Some((at, y, _)) = stays {
                at_start = false;
                self.held = Some(Held::row(row, at, y));
            }
        }
        let stood = self
            .held
            .as_ref()
            .map(|held| (held.row, self.start_of(held.at)));
        // What there was to say was of the rows as they were.
        self.now_at = None;
        let old = std::mem::replace(&mut self.list, list);
        self.near.values_mut().for_each(|near| near.level = false);
        let pressed = self.pressed.take().filter(|(due, _)| *due == show);
        if self.list.is(&*old) {
            self.answer(pressed, false, false, is);
            return;
        }
        let list = self.list.clone();
        let (was, now) = (old.len(), list.len());
        let [head, tail] = self.kept(&*old);
        let same = |at: usize| {
            let there = match at {
                _ if at < head => at,
                _ if at >= was - tail => at + now - was,
                _ => return false,
            };
            list.same(there, &*old, at)
        };
        // Of those that are nowhere near nobody sees that they changed.
        let differs = head + tail < was.max(now);
        let changed = differs || self.near.values().any(|near| !same(near.at));
        let mut gone: FxHashMap<RowId, usize> = FxHashMap::default();
        for at in head..was - tail {
            gone.insert(old.id(at), at);
        }
        let mut came: FxHashMap<usize, usize> = FxHashMap::default();
        let about = self.about();
        let tall: Vec<i32> = (head..now - tail)
            .map(|at| match gone.remove(&list.id(at)) {
                Some(from) => {
                    came.insert(from, at);
                    self.tall.get(from).unwrap_or(about)
                }
                None => about,
            })
            .collect();
        for row in gone.keys() {
            self.resting.retain(|(it, _)| it != row);
        }
        let goes = |at: usize| match at {
            _ if at < head => Some(at),
            _ if at >= was - tail => Some(at + now - was),
            _ => came.get(&at).copied(),
        };
        // What a pressed row was opened for can come later than the press is
        // answered: rows between it and the one that was under it.
        let answers = self.held.as_ref().is_some_and(|held| {
            let next = goes(held.at).zip(goes(held.at + 1).filter(|_| held.at + 1 < was));
            next.is_some_and(|(row, next)| next > row + 1)
        });
        self.hold_on(&*old, goes);
        // A notice does not hold them, and would grow out of sight.
        let first = |at| goes(at) == Some(at) && !(list.is_notice(at) && !same(at));
        if at_start && was > 0 && !first(0) {
            self.aim = self.aim.or(Some(Aim::Start));
        }
        self.near.retain(|_, near| {
            let at = goes(near.at);
            near.at = at.unwrap_or(near.at);
            at.is_some()
        });
        let pressed = pressed.and_then(|(due, held)| {
            let at = goes(held.at)?;
            let came = differs && held.at + 1 >= head && held.at <= was - tail;
            let mut by = held.at.saturating_sub(1)..(held.at + 2).min(was);
            let beside = came || by.any(|by| by != held.at && !same(by));
            Some(((due, Held { at, ..held }), beside))
        });
        if let Some(glide) = &mut self.glide {
            match goes(glide.at) {
                Some(at) => glide.at = at,
                None => self.glide = None,
            }
        }
        if let Some(picking) = &mut self.picking {
            let [from, to] = picking.rows;
            match (goes(from), goes(to)) {
                (Some(from), Some(to)) => picking.rows = [from, to],
                _ => self.picking = None,
            }
        }
        // Before it was ever laid out there are no heights to change.
        if self.tall.len() == was {
            self.tall.splice(head..was - tail, tall);
        }
        let beside = pressed.as_ref().is_some_and(|(_, beside)| *beside);
        self.answer(
            pressed.map(|(held, _)| held),
            beside,
            changed && !answers,
            is,
        );
        // Until they are laid out again, all is told from the row held.
        if let Some(held) = &self.held {
            let stood = stood.filter(|(row, _)| *row == held.row);
            self.top = stood.map_or(held.y, |(_, y)| y.clamp(-FAR, FAR) as i32);
            (self.rows, self.bottom) = (held.at..held.at, self.top);
        } else {
            (self.rows, self.top, self.bottom) = (0..0, 0, 0);
        }
        self.stuck = None;
    }

    /// How many rows at the start and at the end of this description are the
    /// ones the last had there. Changes come together, a few rows at the end or
    /// a page at the start, and so where they begin and end is found by
    /// halves. Where the rows near the reader say otherwise, all are gone
    /// through; others that moved about far from there are met as they come
    /// near, and until then are only taken to be as tall as each other.
    fn kept(&self, old: &dyn Listed<A>) -> [usize; 2] {
        let (was, now) = (old.len(), self.list.len());
        let most = was.min(now);
        let first = |at: usize| self.list.id(at) == old.id(at);
        let last = |back: usize| self.list.id(now - 1 - back) == old.id(was - 1 - back);
        let head = halves(most, first);
        let tail = halves(most - head, last);
        let picking = self.picking.iter().flat_map(|it| it.rows);
        let known = self.near.values().map(|near| near.at);
        let known = known.chain(self.held.iter().map(|held| held.at));
        let mut known = known
            .chain(self.glide.iter().map(|glide| glide.at))
            .chain(picking);
        let is = known.all(|at| match at {
            _ if at < head => first(at),
            _ if at >= was - tail => last(was - 1 - at),
            _ => true,
        });
        if is {
            return [head, tail];
        }
        let head = (0..most).take_while(|at| first(*at)).count();
        let tail = (0..most - head).take_while(|back| last(*back)).count();
        [head, tail]
    }

    /// The row pressed holds the reader if what was pressed for came of it:
    /// it reads another way, or what is beside it does. `changed` is whether
    /// other rows did.
    fn answer(
        &mut self,
        pressed: Option<(u64, Held)>,
        beside: bool,
        changed: bool,
        is: impl Fn(Id, &dyn AnyPart<A>) -> bool,
    ) {
        if let Some((_, held)) = pressed {
            let part = self.list.part(held.at);
            if beside || part.is_none_or(|part| !is(self.row_id(held.row), &*part)) {
                (self.held, self.latched) = (Some(held), Latched::Now);
                return;
            }
        }
        if changed && self.latched == Latched::Now {
            self.latched = Latched::No;
        }
    }

    /// Keeps the reader's line through rows that came and went. Where its row
    /// went, the nearest that is left in sight under it takes over, but not
    /// one past the next head: the head that stands over them comes before
    /// those.
    fn hold_on(&mut self, old: &dyn Listed<A>, goes: impl Fn(usize) -> Option<usize>) {
        let Some(held) = &mut self.held else { return };
        if let Some(at) = goes(held.at) {
            held.at = at;
            if self.list.how().follows && self.latched == Latched::No {
                self.held = self.most_of(old, goes).or(self.held.take());
            }
            return;
        }
        let from = held.at;
        let placed: Vec<_> = self.placed().collect();
        let under = placed.iter().filter(|(at, y, _)| {
            *at > from && *y < self.view.height && Some(*at) != self.stuck.map(|it| it.0)
        });
        let within = under.clone().take_while(|(at, ..)| !old.is_head(*at));
        let within = within.map(|(at, y, _)| (*at, *y));
        let stuck = self.stuck.map(|(at, ..)| (at, self.clear()));
        let under = under.map(|(at, y, _)| (*at, *y));
        let over = placed.iter().rev().filter(|(at, ..)| *at < from);
        let over = over.map(|(at, y, _)| (*at, *y));
        let far = (from..old.len()).chain((0..from).rev());
        let line = self.readable();
        let all = within.chain(stuck).chain(under).chain(over);
        let mut all = all.chain(far.map(|at| (at, line)));
        self.held = all.find_map(|(at, y)| goes(at).map(|now| Held::row(old.id(at), now, y)));
    }

    /// Where rows came or went between those in sight, one side of them has to
    /// move: the first of the larger side, if the reader's line is not in it.
    fn most_of(&self, old: &dyn Listed<A>, goes: impl Fn(usize) -> Option<usize>) -> Option<Held> {
        let (line, end) = (self.readable(), self.view.height);
        let held = self.held.as_ref()?.at;
        // What stayed together: its first row, its last, and how much shows.
        let mut parts: Vec<(Held, usize, i32)> = Vec::new();
        let mut was = 0;
        for (at, y, tall) in self.placed() {
            let seen = (y + tall).min(end) - y.max(line);
            let Some(now) = goes(at).filter(|_| seen > 0) else {
                continue;
            };
            match parts.last_mut() {
                Some((_, last, most)) if (was + 1, *last + 1) == (at, now) => {
                    (*last, *most) = (now, *most + seen);
                }
                _ => parts.push((Held::row(old.id(at), now, y), now, seen)),
            }
            was = at;
        }
        let (first, last, _) = parts.into_iter().rev().max_by_key(|part| part.2)?;
        (!(first.at..=last).contains(&held)).then_some(first)
    }

    // Laying it out.

    fn row_id(&self, row: RowId) -> Id {
        match &self.only {
            Some(only) => only.id,
            None => self.id.within(("row", row.0)),
        }
    }

    fn about(&self) -> i32 {
        self.view.px(self.list.how().about)
    }

    /// The rows laid out: which, where from the top of the view, how tall.
    fn placed(&self) -> impl DoubleEndedIterator<Item = (usize, i32, i32)> + use<A> {
        let mut y = self.top;
        let placed: Vec<_> = self
            .rows
            .clone()
            .map(|at| {
                let from = y;
                y += self.tall.at(at);
                (at, from, self.tall.at(at))
            })
            .collect();
        placed.into_iter()
    }

    /// Where what is read starts: under the head that stands at the top.
    fn readable(&self) -> i32 {
        let clear = self.clear();
        self.stuck
            .map_or(clear, |(_, y, tall)| (y + tall).max(clear))
    }

    /// Where a head stays: below what covers the top.
    fn clear(&self) -> i32 {
        match self.list.has_heads() {
            true => self.view.pad[0],
            false => 0,
        }
    }

    #[cfg(test)]
    pub fn heights_read(&self) -> usize {
        self.tall.read.get()
    }

    /// The room under the last row is not something to go down to.
    pub fn has_more_below(&self) -> bool {
        self.beyond()[1] > i64::from(self.view.pad[1])
    }

    /// Where a row starts, by what is known of those on the way.
    fn start_of(&self, at: usize) -> i64 {
        i64::from(self.top) + self.tall.above(at) - self.tall.above(self.rows.start)
    }

    /// How tall a row is now. It is described, if it was not or reads another
    /// way, and laid out.
    fn measure(&mut self, ui: &mut Ui<A>, at: usize) -> i32
    where
        A: Clone,
    {
        let row = self.list.id(at);
        let node = match self.near.get(&row) {
            Some(near) if near.level => near.node.clone(),
            _ => {
                self.resting.retain(|(it, _)| *it != row);
                match self.list.part(at) {
                    Some(part) => ui.part(part, self.row_id(row)),
                    None => self.only.clone(),
                }
            }
        };
        let tall = node.as_ref().map_or(0, |node| {
            let (_, width) = self.across(node, &mut ui.shop);
            let height = node.height(&mut ui.shop, width) * self.view.scale;
            let tall = tall(height);
            // What scrolls is at least as tall as the view, to be centred in.
            let [above, below] = self.view.pad;
            match self.only {
                Some(_) => tall.max(self.view.height - above - below),
                None => tall,
            }
        });
        debug_assert!(
            self.near
                .get(&row)
                .is_none_or(|it| it.at == at || it.round != self.round),
            "two rows have one id, and would share what is kept"
        );
        let near = Near {
            at,
            node,
            round: self.round,
            level: true,
        };
        self.near.insert(row, near);
        self.tall.set(at, tall);
        tall
    }

    /// Where a row stands from left to right, and how wide it is.
    fn across(&self, node: &Node<A>, shop: &mut Shop) -> (f32, f32) {
        let align = node.style.side.unwrap_or(Align::Stretch);
        let width = node.width_in(shop, self.view.width, align);
        let left = self.view.width - width;
        let x = match align {
            Align::Start | Align::Stretch => 0.0,
            Align::Middle => left / 2.0,
            Align::End => left,
        };
        (x, width)
    }

    fn row_size(&self, node: &Node<A>, shop: &mut Shop, tall: i32) -> Size {
        size(self.across(node, shop).1, tall as f32 / self.view.scale)
    }

    fn node(&self, at: usize) -> Option<Rc<Node<A>>> {
        self.near.get(&self.list.id(at))?.node.clone()
    }

    /// Lays out this row starting here, and the rows around it.
    fn lay(&mut self, ui: &mut Ui<A>, at: usize, y: i32)
    where
        A: Clone,
    {
        let tall = self.measure(ui, at);
        (self.rows, self.top, self.bottom) = (at..at + 1, y, y + tall);
        self.fill(ui);
    }

    /// Lays out rows either way until the view and what is ahead of it are
    /// full, and lets go of those that are further off.
    fn fill(&mut self, ui: &mut Ui<A>)
    where
        A: Clone,
    {
        let ahead = self.view.px(AHEAD);
        let (above, below) = (-ahead, self.view.height + ahead);
        while self.rows.start > 0 && self.top > above {
            self.rows.start -= 1;
            self.top -= self.measure(ui, self.rows.start);
        }
        while self.rows.end < self.tall.len() && self.bottom < below {
            self.bottom += self.measure(ui, self.rows.end);
            self.rows.end += 1;
        }
        while self.rows.len() > 1 && self.top + self.tall.at(self.rows.start) <= above {
            self.top += self.tall.at(self.rows.start);
            self.rows.start += 1;
        }
        while self.rows.len() > 1 && self.bottom - self.tall.at(self.rows.end - 1) >= below {
            self.rows.end -= 1;
            self.bottom -= self.tall.at(self.rows.end);
        }
    }

    fn lay_end(&mut self, ui: &mut Ui<A>)
    where
        A: Clone,
    {
        let last = self.tall.len() - 1;
        let y = self.view.height - self.view.pad[1] - self.measure(ui, last);
        self.lay(ui, last, y);
        self.blank = 0;
        self.keep_within(ui, 0);
    }

    fn lay_held(&mut self, ui: &mut Ui<A>, held: &Held)
    where
        A: Clone,
    {
        let tall = self.measure(ui, held.at);
        let y = self.node(held.at).map_or(held.y, |node| {
            let room = self.row_size(&node, &mut ui.shop, tall);
            held.top(&node, &mut ui.shop, room, self.view.scale)
        });
        self.lay(ui, held.at, y);
    }

    /// The row at the top of a view that is so far down the rows, and where
    /// it starts, by what is known of those on the way.
    fn at_top(&self, down: i64) -> (usize, i32) {
        let at = self.tall.row_at(down);
        (at, (self.tall.above(at) - down).clamp(-FAR, FAR) as i32)
    }

    /// What to lay the rows out from. A reader who went further than rows
    /// were measured is held by the one they came to, so that those passed
    /// on the way, which nobody saw, are not described and laid out.
    fn come_to(&self, held: Held) -> Held {
        let known = self.view.px(AHEAD);
        if (-known..self.view.height + known).contains(&held.y) {
            return held;
        }
        let (at, y) = self.at_top(self.tall.above(held.at) - i64::from(held.y));
        match at == held.at {
            true => held,
            false => Held::row(self.list.id(at), at, y),
        }
    }

    fn shift(&mut self, by: i32) {
        self.top += by;
        self.bottom += by;
        if let Some(held) = &mut self.held {
            held.y += by;
        }
    }

    /// Leaves no more room under the last row than there may be, nor any
    /// above the first but for what may be there. Where all of them fit they stand from the top,
    /// whatever was pressed. `grown` is how much more room there is under what
    /// is held than there was, which no row left. Says how far that moved
    /// everything.
    fn keep_within(&mut self, ui: &mut Ui<A>, grown: i32) -> i32
    where
        A: Clone,
    {
        let mut moved = 0;
        let above = match self.rows.start {
            0 => (self.top - self.view.pad[0]).clamp(0, self.view.start[0]),
            _ => 0,
        };
        if self.rows.end == self.tall.len() {
            let room = self.view.height - self.view.pad[1] - self.bottom;
            let all = self.view.height - self.view.pad[0] - self.view.pad[1];
            let fits = self.only.is_some() && self.tall.above(self.tall.len()) <= i64::from(all);
            let left = match self.latched {
                // Room left here would put its start out of sight.
                _ if fits => 0,
                Latched::No => room.min(self.blank).max(0),
                Latched::Now | Latched::Long => (room - grown).max(0),
            };
            let over = i64::from(all) - self.tall.above(self.tall.len());
            let left = if over >= 0 {
                left.min(over as i32)
            } else {
                left
            };
            self.blank = left;
            if room > left {
                self.shift(room - left);
                moved += room - left;
                self.fill(ui);
            }
        } else {
            self.blank = 0;
        }
        let start = self.view.pad[0] + above;
        if self.rows.start == 0 && self.top > start {
            let by = start - self.top;
            self.shift(by);
            moved += by;
            self.fill(ui);
        }
        moved
    }

    /// Lays the rows out around the reader, for this view at this moment.
    /// `picks` says that words in it are being selected, which stay under the
    /// pointer.
    pub fn settle(&mut self, ui: &mut Ui<A>, view: View, pins: &[Id], picks: bool)
    where
        A: Clone,
    {
        let now = ui.now;
        let was = std::mem::replace(&mut self.view, view);
        if let Some((fingers, _)) = self.finger {
            self.view.bends = fingers.into();
        }
        self.round += 1;
        if self.tall.len() != self.list.len() {
            let about = vec![self.about(); self.list.len()];
            self.tall.splice(0..self.tall.len(), about);
        }
        self.settled = now;
        if self.tall.is_empty() {
            (self.rows, self.top, self.bottom) = (0..0, 0, 0);
            (self.held, self.stuck) = (None, None);
            self.near.clear();
            self.extra.clear();
            self.look(now);
            return;
        }
        let grown = self.come_from(was);
        self.ask(ui);
        self.run_glide(now);
        self.run_coast(now);
        self.run_edge(now);
        if self.held.is_none() && self.aim.is_none() {
            self.aim = Some(match self.following {
                true => Aim::End,
                false => Aim::Start,
            });
        }
        let pushed = self.pushed.take();
        let still = self.latched != Latched::No || picks;
        let keeps = self.following && !still && !self.is_moving(now) && self.glide.is_none();
        let mut anew = pushed.is_some() || self.glide.is_some();
        let held = self.held.clone().map(|held| match pushed {
            Some(_) => self.come_to(held),
            None => held,
        });
        match (self.aim.take(), held) {
            (Some(aim), _) => {
                anew = true;
                self.latched = Latched::No;
                self.lay_aim(ui, aim);
            }
            (None, Some(held)) if !keeps || self.blank > 0 => {
                self.lay_held(ui, &held);
                if self.only.is_some() && self.node(held.at).is_some_and(|it| !held.is_in(&it)) {
                    // Nothing is left to stay under the finger.
                    (self.latched, self.blank) = (Latched::No, 0);
                }
                let moved = self.keep_within(ui, grown);
                self.pull_past(pushed, -moved, now);
                anew |= moved != 0;
                if keeps && self.beyond()[1] > 0 {
                    anew = true;
                    self.lay_end(ui);
                }
            }
            (None, _) => {
                anew = true;
                self.lay_end(ui);
            }
        }
        anew |= self.bring(ui);
        self.stick(ui);
        self.follow(pushed.is_some(), picks);
        if anew {
            self.hold_top(ui);
        }
        let near = self.near.keys();
        let pinned: Vec<RowId> = near
            .copied()
            .filter(|row| pins.contains(&self.row_id(*row)))
            .collect();
        self.extra = self.asked_for.take().into_iter().flatten().collect();
        for row in pinned {
            let at = self.near[&row].at;
            let there = at < self.tall.len() && self.list.id(at) == row;
            let at = if there { Some(at) } else { self.find(row) };
            self.extra.extend(at);
        }
        for at in self.extra.clone() {
            if !self.rows.contains(&at) {
                self.measure(ui, at);
            }
        }
        self.let_go(ui);
        if self.picking.is_some_and(|it| it.dragged) {
            self.reach();
        }
        self.look(now);
    }

    /// What was counted in other pixels, or from another top, is brought to
    /// these. Says how much more room there is now under what is held.
    fn come_from(&mut self, was: View) -> i32 {
        let foot = |view: &View| view.height - view.pad[1];
        let stood = self.held.as_ref().map(|held| held.y);
        if was.scale != self.view.scale && was.scale > 0.0 {
            let by = |px: &mut i32| *px = whole(*px as f32 / was.scale * self.view.scale);
            self.tall.change_all(by);
            if let Some(held) = &mut self.held {
                by(&mut held.y);
                held.path.iter_mut().for_each(|(_, px)| by(px));
                if let Some((_, px)) = &mut held.word {
                    by(px);
                }
            }
        } else if was.base != self.view.base {
            // Something came in above the list. The line read stays where it
            // is in the window, but for a reader at the very start, who would
            // have the first lines covered, unless the list is to be.
            let first = self.rows.start == 0 && self.top == was.pad[0];
            if let Some(held) = &mut self.held
                && (!first || self.list.how().covered)
            {
                held.y -= self.view.base - was.base;
            }
        } else if was.pad[0] != self.view.pad[0] && self.rows.start == 0 && self.top >= was.pad[0] {
            // What covers the top grew or shrank over a reader at the start,
            // unless only more or less of it folds away.
            let all = |view: &View| view.pad[0] + view.start[0];
            if let Some(held) = &mut self.held
                && all(&was) != all(&self.view)
            {
                held.y += self.view.pad[0] - was.pad[0];
            }
        } else if self.list.how().lifts && !self.is_held() {
            let by = self.view.height - was.height;
            if let Some(held) = &mut self.held {
                held.y += by;
            }
        }
        let moved = self.held.as_ref().zip(stood);
        let moved = moved.map_or(0, |(held, stood)| held.y - stood);
        match was.scale == self.view.scale {
            true => (foot(&self.view) - foot(&was) - moved).max(0),
            false => 0,
        }
    }

    fn lay_aim(&mut self, ui: &mut Ui<A>, aim: Aim)
    where
        A: Clone,
    {
        match aim {
            Aim::Start => self.lay(ui, 0, self.view.pad[0]),
            Aim::End => return self.lay_end(ui),
            Aim::Row(at, y) => self.lay(ui, at.min(self.tall.len() - 1), y),
            Aim::Down(far) => {
                let (at, y) = self.at_top(far - i64::from(self.view.pad[0]));
                self.lay(ui, at, y);
            }
        }
        self.blank = 0;
        self.keep_within(ui, 0);
    }

    /// Finds the head whose rows are at the top of the view, and where it
    /// stands: at the top, or pushed off it by the next.
    fn stick(&mut self, ui: &mut Ui<A>)
    where
        A: Clone,
    {
        self.stuck = None;
        if !self.list.has_heads() {
            return;
        }
        let clear = self.clear();
        let placed: Vec<_> = self.placed().collect();
        let Some((first, ..)) = placed.iter().find(|(_, y, tall)| y + tall > clear) else {
            return;
        };
        let Some(head) = (0..=*first).rev().find(|at| self.list.is_head(*at)) else {
            return;
        };
        if self.start_of(head) >= i64::from(clear) {
            return;
        }
        let tall = self.measure(ui, head);
        let next = placed
            .iter()
            .find(|(at, ..)| *at > head && self.list.is_head(*at));
        let y = next.map_or(clear, |(_, y, _)| (y - tall).min(clear));
        self.stuck = Some((head, y, tall));
    }

    /// Whether the reader follows the end now.
    fn follow(&mut self, reader: bool, picks: bool) {
        if !self.list.how().follows {
            return;
        }
        let under = self.beyond()[1];
        let slack = i64::from(self.view.px(SLACK));
        if reader {
            self.following = under <= slack;
        } else if under <= 0 {
            self.following = self.glide.is_none();
        } else if (picks || self.latched != Latched::No) && under > slack {
            self.following = false;
        }
    }

    /// Holds the first line there is to read.
    fn hold_top(&mut self, ui: &mut Ui<A>) {
        let line = self.readable();
        let stuck = self.stuck.map(|it| it.0);
        let shown = self.placed().filter(|(at, y, tall)| {
            *tall > 0 && y + tall > line && *y < self.view.height && Some(*at) != stuck
        });
        let mut shown: Vec<_> = shown.collect();
        if let Some(row) = shown.iter().position(|(at, ..)| !self.list.is_notice(*at)) {
            shown.drain(..row);
        }
        let Some((at, y, tall)) = shown.first().copied().or(self.placed().next()) else {
            return;
        };
        let mut held = Held::row(self.list.id(at), at, y);
        if y < line
            && let Some(node) = self.node(at)
        {
            let room = self.row_size(&node, &mut ui.shop, tall);
            let from = (line - y) as f32 / self.view.scale;
            let scale = self.view.scale;
            held.word = line_at(
                &node,
                &mut ui.shop,
                room,
                (0.0, from),
                scale,
                &mut held.path,
            );
        }
        self.held = Some(held);
    }

    /// Rows that are not near any more are described again when they are.
    fn let_go(&mut self, ui: &mut Ui<A>)
    where
        A: Clone,
    {
        let (round, rows, extra) = (self.round, &self.rows, &self.extra);
        let stuck = self.stuck.map(|it| it.0);
        let gone = self.near.extract_if(|_, near| {
            // Some were only measured on the way to where the view is now.
            let stays =
                rows.contains(&near.at) || extra.contains(&near.at) || Some(near.at) == stuck;
            near.round != round || !stays
        });
        for (row, near) in gone.collect::<Vec<_>>() {
            let kept = near.node.map(|node| ui.kept_in(&node)).unwrap_or_default();
            if !kept.is_empty() {
                self.resting.push_back((row, kept));
            }
        }
        while self.resting.len() > RESTS_MOST {
            self.resting.pop_front();
        }
    }

    /// What there is to put in place: the rows in sight, one past either edge
    /// for whoever reads with something else than their eyes, and any the
    /// keyboard is in.
    pub fn put(&self) -> Vec<Put<A>> {
        let height = self.view.height;
        let shows = |y: i32, tall: i32| y + tall > 0 && y < height;
        let placed: Vec<_> = self.placed().collect();
        let first = placed.iter().position(|(_, y, tall)| shows(*y, *tall));
        let last = placed.iter().rposition(|(_, y, tall)| shows(*y, *tall));
        let around = match (first, last) {
            (Some(first), Some(last)) => first.saturating_sub(1)..(last + 2).min(placed.len()),
            _ => 0..placed.len().min(1),
        };
        let stuck = self.stuck.map(|it| it.0);
        let shown = placed[around].iter();
        let mut put: Vec<(usize, i32, PutAs)> = shown
            .map(|(at, y, _)| {
                let whole = self.only.is_some() || self.extra.contains(at);
                (*at, *y, if whole { PutAs::Whole } else { PutAs::Row })
            })
            .filter(|(at, ..)| Some(*at) != stuck)
            .collect();
        for at in &self.extra {
            if Some(*at) != stuck && put.iter().all(|it| it.0 != *at) {
                let y = self.start_of(*at).clamp(-FAR, FAR);
                put.push((*at, y as i32, PutAs::Whole));
            }
        }
        put.extend(self.stuck.map(|(at, y, _)| (at, y, PutAs::Head)));
        // In the order they are read, and so the head before its rows.
        put.sort_by_key(|it| it.0);
        put.into_iter()
            .filter_map(|(at, y, kind)| {
                Some(Put {
                    node: self.node(at)?,
                    y,
                    tall: self.tall.at(at),
                    kind,
                })
            })
            .collect()
    }

    pub fn placing(&self, node: &Node<A>, shop: &mut Shop, put: &Put<A>, view: Rect) -> Rect {
        let (x, width) = self.across(node, shop);
        // Dividing by one and a quarter leaves a hair, that would send what is
        // half a pixel down in the row now up and now down as it scrolls.
        let exact = self.view.scale.log2().fract() == 0.0;
        let y = (self.view.base + put.y) as f32 + if exact { 0.0 } else { HAIR };
        rect(
            view.x + x,
            y / self.view.scale,
            width,
            put.tall as f32 / self.view.scale,
        )
    }

    pub fn steps(&self) -> bool {
        self.list.how().steps
    }

    /// The next row after this one, or before it, with something in it that
    /// takes the keyboard: that row is put in place for the next layout. What
    /// it finds there is the first of it, or the last.
    pub fn seek(&mut self, ui: &mut Ui<A>, row: Id, back: bool, last: bool) -> Option<Id>
    where
        A: Clone,
    {
        /// So many rows with nothing to press are passed, and no more: a long
        /// file is not a stop on the way to what is after it.
        const PASSES: usize = 300;
        let from = self.near.iter().find(|(id, _)| self.row_id(**id) == row)?;
        let from = from.1.at;
        let rows: Vec<usize> = match back {
            false => (from + 1..self.tall.len()).take(PASSES).collect(),
            true => (0..from).rev().take(PASSES).collect(),
        };
        for at in rows {
            self.measure(ui, at);
            let stop = self.node(at).and_then(|node| stop_in(&node, last));
            if stop.is_some() {
                self.asked_for = Some(at..at + 1);
                return stop;
            }
        }
        None
    }

    /// What there is to press in the row this one is under.
    pub fn out(&mut self, ui: &mut Ui<A>, row: Id) -> Option<Id>
    where
        A: Clone,
    {
        let from = self.near.iter().find(|(id, _)| self.row_id(**id) == row)?;
        let from = from.1.at;
        let deep = self.list.under(from)?;
        let at = (0..from)
            .rev()
            .find(|at| self.list.under(*at) < Some(deep))?;
        self.measure(ui, at);
        let stop = stop_in(&*self.node(at)?, false)?;
        self.asked_for = Some(at..at + 1);
        Some(stop)
    }

    pub fn head_ends(&self) -> Option<i32> {
        self.stuck.map(|(_, y, tall)| y + tall)
    }

    /// Everything in the rows that are near, and what is kept for the rest.
    pub fn ids(&self, here: &mut FxHashSet<Id>) {
        fn all<A>(node: &Node<A>, here: &mut FxHashSet<Id>) {
            here.insert(node.id);
            for kid in node.kids.iter().chain(node.float.iter().map(|it| &it.what)) {
                all(kid, here);
            }
        }
        for node in self.near.values().filter_map(|near| near.node.as_ref()) {
            all(node, here);
        }
        here.extend(self.resting.iter().flat_map(|(_, kept)| kept));
    }

    pub fn nodes(&self) -> impl Iterator<Item = Rc<Node<A>>> + use<A> {
        let nodes: Vec<_> = self
            .near
            .values()
            .filter_map(|it| it.node.clone())
            .collect();
        nodes.into_iter()
    }

    // Where the reader is.

    fn is_moving(&self, now: Time) -> bool {
        let rests = if self.fingers { LOST } else { RESTS };
        self.is_held() || self.drag.is_some() || self.moved.is_some_and(|moved| now < moved + rests)
    }

    /// Until when it counts as taken along by the rows that come.
    fn carried(&self) -> Option<Time> {
        let since = self.since.filter(|_| self.following && self.told.is_some());
        since.map(|(_, since)| since + RESTS)
    }

    /// Works out what there would be to say of where the reader is.
    fn look(&mut self, now: Time) {
        if !self.list.tells() {
            return;
        }
        let mut told = self.reads(now);
        let row = told.row.map(|it| it.1);
        if self.since.map(|it| it.0) != row {
            self.since = row.map(|row| (row, now));
        }
        told.rests &= self.carried().is_none_or(|until| now >= until);
        let news = match &self.told {
            None => true,
            Some(was) if told.rests => !was.is(&told),
            Some(was) => !was.nearly(&told),
        };
        self.now_at = news.then_some(told);
    }

    /// Its last word as it goes from the screen: where the reader had come
    /// to, which one still moving has not said.
    pub(crate) fn leave(&mut self) -> Vec<A> {
        if self.list.tells() {
            let told = self.reads(self.settled);
            let moved = |was: &Told| !was.nearly(&told) || was.below != told.below;
            self.now_at = self.told.as_ref().is_some_and(moved).then_some(told);
        }
        self.drain()
    }

    fn reads(&self, now: Time) -> Told {
        let line = self.readable();
        let height = self.view.height;
        let placed: Vec<_> = self.placed().filter(|(.., tall)| *tall > 0).collect();
        let row = placed
            .iter()
            .find(|(at, y, tall)| y + tall > line && *y < height && !self.list.is_notice(*at));
        let mut seen = placed
            .iter()
            .filter(|(_, y, tall)| y + tall > 0 && *y < height);
        let first = seen.next().map(|it| it.0);
        let last = seen.next_back().map(|it| it.0).or(first);
        let seen = first.zip(last);
        let [above, below] = self.beyond();
        let fits = above + below <= 0;
        let near = first.is_none_or(|first| first < NEAR_START) || above < 2 * i64::from(height);
        let wants = near && (!self.following || fits);
        let at_end = if self.list.how().follows {
            self.following
        } else {
            below <= 0
        };
        let rests = self.glide.is_none() && !self.is_moving(now);
        Told {
            at_end,
            row: row.map(|(at, ..)| (*at, self.list.id(*at))),
            below: row.map_or(0.0, |(_, y, _)| (y - line) as f32 / self.view.scale),
            seen: match seen {
                Some((first, last)) => (
                    first..last + 1,
                    Some([self.list.id(first), self.list.id(last)]),
                ),
                None => (0..0, None),
            },
            before: (wants && !self.tall.is_empty()).then(|| self.list.id(0)),
            went: self.went,
            rests,
            by_reader: self.moved.is_some(),
        }
    }

    /// What it has to say since it was last asked.
    pub fn drain(&mut self) -> Vec<A> {
        let mut said = std::mem::take(&mut self.said);
        if let Some(told) = self.now_at.take() {
            said.extend(self.list.tell(&told));
            self.told = Some(told);
        }
        said
    }

    pub fn has_news(&self) -> bool {
        self.now_at.is_some() || !self.said.is_empty()
    }

    // Going somewhere.

    /// Sees whether it has been told to go somewhere, or has just opened.
    fn ask(&mut self, ui: &mut Ui<A>)
    where
        A: Clone,
    {
        let how = self.list.how().clone();
        if !self.opened {
            self.opened = true;
            match self.list.starts() {
                Some(To::Row { row, at, .. }) => {
                    if let Some(at_row) = self.find(row) {
                        self.following = false;
                        let y = self.spot(ui, at_row, at).unwrap_or(0);
                        self.aim = Some(Aim::Row(at_row, y));
                    }
                }
                Some(To::End) => self.aim = Some(Aim::End),
                Some(To::Stay(_)) | None => {}
            }
        }
        let Some(go) = how.go.filter(|go| Some(go.cause) != self.went) else {
            return;
        };
        match go.to {
            To::End => {
                (self.following, self.glide) = (how.follows, None);
                self.coast = None;
                (self.moved, self.drag) = (None, None);
                self.aim = Some(Aim::End);
            }
            To::Row { row, at, glides } => {
                let Some(at_row) = self.find(row) else { return };
                let Some(y) = self.spot(ui, at_row, at) else {
                    self.went = Some(go.cause);
                    return;
                };
                self.following = false;
                (self.moved, self.drag) = (None, None);
                self.go_to(at_row, y, glides && !ui.still(), false);
            }
            To::Stay(_) => {}
        }
        self.went = Some(go.cause);
    }

    /// Brings the row into sight that is to stay there, where the view has
    /// changed about it. Says whether that moved the rows.
    fn bring(&mut self, ui: &mut Ui<A>) -> bool
    where
        A: Clone,
    {
        let named = self.list.how().in_sight;
        let brings = named.map(|row| (row, self.view.height));
        if self.brought == brings {
            return false;
        }
        self.brought = brings;
        let at = named.and_then(|row| self.find(row));
        let to = at.and_then(|at| Some((at, self.spot(ui, at, Spot::Near)?)));
        if let Some((at, y)) = to {
            self.lay_aim(ui, Aim::Row(at, y));
        }
        to.is_some()
    }

    fn find(&self, row: RowId) -> Option<usize> {
        (0..self.tall.len()).find(|at| self.list.id(*at) == row)
    }

    /// Where a row is to start; none where it need not move.
    fn spot(&mut self, ui: &mut Ui<A>, at: usize, spot: Spot) -> Option<i32>
    where
        A: Clone,
    {
        let head = match self.list.has_heads() && !self.list.is_head(at) {
            true => (0..at).rev().find(|it| self.list.is_head(*it)),
            false => None,
        };
        let line = self.clear() + head.map_or(0, |head| self.measure(ui, head));
        match spot {
            Spot::Line(below) => Some(line + self.view.px(below)),
            Spot::Third => Some(line.max(self.view.height / 3)),
            Spot::Middle => {
                let tall = self.measure(ui, at);
                Some(line.max((self.view.height - tall) / 2))
            }
            Spot::Near => {
                let tall = self.measure(ui, at);
                let y = self.start_of(at);
                let last = (self.view.height - self.view.pad[1] - tall).max(line);
                if y >= i64::from(line) && y <= i64::from(last) {
                    return None;
                }
                Some(if y < i64::from(line) { line } else { last })
            }
        }
    }

    /// Moves a row's start to a place in the view, gliding there if it may
    /// and it is not far.
    fn go_to(&mut self, at: usize, to: i32, glides: bool, reader: bool) {
        (self.pull, self.coast) = (Pull::default(), None);
        (self.latched, self.pressed) = (Latched::No, None);
        let known = !self.rows.is_empty() && self.held.is_some();
        let far = (self.start_of(at) - i64::from(to)).abs();
        if glides && known && far <= i64::from(self.view.px(FURTHEST_GLIDE)) {
            self.glide = Some(Glide {
                at,
                to,
                began: None,
                done: 0.0,
                over: if reader { PAGE_GLIDE } else { GLIDE },
                reader,
            });
        } else {
            self.glide = None;
            self.aim = Some(Aim::Row(at, to));
            if reader {
                self.pushed = Some(Scrolling::Wheel);
            }
        }
    }

    /// Each frame goes its share of the way still left, from where the row
    /// stands now: rows are measured as they are passed, and move it.
    fn run_glide(&mut self, now: Time) {
        let Some(glide) = &mut self.glide else { return };
        let began = *glide.began.get_or_insert(now);
        let gone = now.saturating_sub(began).as_secs_f32() / glide.over.as_secs_f32();
        let Glide {
            at,
            to,
            reader,
            done,
            ..
        } = *glide;
        if gone >= 1.0 {
            self.glide = None;
            self.aim = Some(Aim::Row(at, to));
        } else {
            let now_done = 1.0 - (1.0 - gone).powi(3);
            glide.done = now_done;
            let left = (self.start_of(at) - i64::from(to)) as f32;
            let step = left * (now_done - done) / (1.0 - done);
            if let Some(held) = &mut self.held {
                held.y -= whole(step);
            }
        }
        if reader {
            self.pushed = Some(Scrolling::Wheel);
            self.moved = Some(now);
        }
    }

    // The reader's own moves.

    pub fn is_held(&self) -> bool {
        self.finger.is_some_and(|(_, holds)| holds)
    }

    /// It goes on by itself, or is on its way back from past an end.
    pub fn is_coasting(&self, now: Time) -> bool {
        self.coast.is_some() || !self.pull.is_back(now, self.view.bends)
    }

    /// A touch now stops it, and so presses nothing. The last of the way back
    /// from past an end is too slow and short for anybody to mean to stop it.
    pub fn is_caught(&self, now: Time) -> bool {
        let bends = self.view.bends;
        let long = self.view.room();
        self.coast.is_some()
            || !self.pull.is_back(now, bends)
                && (bends == Bends::Android
                    || self.pull.shows(now, bends, long).abs() > NEARLY_BACK * self.view.scale)
    }

    /// A finger holds it, and stops it. Says how fast it went, in points a
    /// second.
    pub fn take(&mut self, fingers: Fingers, now: Time) -> f32 {
        let fast = self.coast.map_or(0.0, |coast| coast.speed(now));
        self.finger = Some((fingers, true));
        self.view.bends = fingers.into();
        self.scroll(0.0, Scrolling::Fingers, now);
        fast / self.view.scale
    }

    /// The finger lets it go this fast, in points a second.
    pub fn let_go_at(&mut self, fast: f32, when: Time, now: Time) {
        let Some((fingers, holds)) = &mut self.finger else {
            return;
        };
        *holds = false;
        self.fingers = false;
        self.moved = Some(now);
        let (scale, bends) = (self.view.scale, self.view.bends);
        let fast = fast * scale;
        if self.pull.fingers == 0.0 {
            self.coast = Coast::new(when, fast, *fingers, scale);
            self.stop_well();
        } else {
            let long = self.view.room();
            self.pull = self.pull.let_go(when, fast, bends, long);
        }
    }

    /// Where it may come to rest near its beginning, if it is on its way to
    /// some place where it may not: half of what is above it in sight, or half
    /// of the title gone.
    fn stop_near(&self, gone: f32) -> Option<f32> {
        let [above, title] = self.view.start.map(|px| px as f32);
        let all = self.beyond().iter().sum::<i64>() as f32;
        let stop = if gone < 0.0 {
            -above
        } else if title <= all {
            title
        } else {
            0.0
        };
        let between = (gone > -above && gone < 0.0) || (gone > 0.0 && gone < title);
        between.then(|| {
            if gone.abs() * 2.0 < stop.abs() {
                0.0
            } else {
                stop
            }
        })
    }

    /// Has it come to rest where it may, once nothing holds it.
    fn stop_well(&mut self) {
        /// How long it takes to go there by itself, in seconds.
        const TAKES: [f32; 2] = [0.2, 0.35];
        if self.view.start == [0; 2] || self.rows.is_empty() {
            return;
        }
        let Some(held) = &self.held else { return };
        // It may have been moved since it was last laid out.
        let moved = i64::from(held.y) - self.start_of(held.at);
        let gone = (self.beyond()[0] - moved) as f32;
        let (coasts, fast) = self.coast.map_or((0.0, 0.0), |it| (it.all(), it.fast));
        let Some(stop) = self.stop_near(gone - coasts) else {
            return;
        };
        let left = gone - stop;
        let long = left.abs() > 60.0 * self.view.scale;
        let coast = self.coast.filter(|_| long);
        let coast = coast.and_then(|coast| coast.stops_after(left));
        let (at, to) = (held.at, held.y + left as i32);
        self.coast = coast;
        if coast.is_some() || left == 0.0 {
            return;
        }
        // It sets out as fast as it was let go.
        let takes = match left * fast > 0.0 {
            true => (3.0 * left / fast).clamp(TAKES[0], TAKES[1]),
            false => TAKES[1],
        };
        self.glide = Some(Glide {
            at,
            to,
            began: None,
            done: 0.0,
            over: Duration::from_secs_f32(takes),
            reader: true,
        });
    }

    fn run_coast(&mut self, now: Time) {
        if let Some((when, fast)) = self.pull.comes_through(now, self.view.bends)
            && let Some((fingers, _)) = self.finger
        {
            self.pull = Pull::default();
            self.coast = Coast::new(when, fast, fingers, self.view.scale);
        }
        let Some(mut coast) = self.coast else { return };
        self.part += coast.goes_on(now);
        let px = self.part.round();
        self.part -= px;
        self.speed = coast.speed(now);
        self.coast = (!coast.is_over(now)).then_some(coast);
        let over = self.coast.is_none();
        self.moved = Some(now);
        if px != 0.0
            && let Some(held) = &mut self.held
        {
            held.y += px as i32;
            self.pushed = Some(Scrolling::Momentum);
        }
        if over {
            self.stop_well();
        }
    }

    fn taken_over(&mut self, now: Time) {
        self.moved = Some(now);
        (self.glide, self.coast) = (None, None);
        self.aim = None;
        (self.latched, self.pressed) = (Latched::No, None);
        // They have gone somewhere else than where it was told to go.
        if let Some(go) = self.list.how().go {
            self.went = Some(go.cause);
        }
    }

    /// The wheel, the pad, or a drag past the edge; `by` in pixels, below
    /// zero towards the end.
    pub fn scroll(&mut self, by: f32, how: Scrolling, now: Time) {
        let since = self.moved.map_or(LOST, |moved| now.saturating_sub(moved));
        self.taken_over(now);
        self.fingers = how == Scrolling::Fingers;
        let (bends, long) = (self.view.bends, self.view.room());
        let mut by = by;
        match how {
            Scrolling::Wheel => self.pull = Pull::default(),
            Scrolling::Lifted => {
                if self.pull.fingers != 0.0 {
                    self.pull = self.pull.let_go(now, 0.0, bends, long);
                }
                return;
            }
            // The bounce it began is on its own.
            Scrolling::Momentum if self.pull.back.is_some() => return,
            Scrolling::Momentum => {}
            Scrolling::Fingers => {
                self.pull.caught(now, bends, long);
                if self.pull.fingers != 0.0 {
                    // First back to the edge, then on from it.
                    let left = self.pull.fingers + by;
                    if left * self.pull.fingers > 0.0 {
                        self.pull.fingers = left;
                        return;
                    }
                    (self.pull.fingers, by) = (0.0, left);
                }
            }
        }
        self.part += by;
        let px = self.part.round();
        self.part -= px;
        if px != 0.0
            && let Some(held) = &mut self.held
        {
            held.y += px as i32;
            self.pushed = Some(how);
            if how == Scrolling::Momentum {
                // How fast, for a bounce.
                self.speed = px / since.as_secs_f32().clamp(0.004, 0.034);
            }
        }
    }

    /// What of a move went past an end pulls the list after it.
    fn pull_past(&mut self, pushed: Option<Scrolling>, past: i32, now: Time) {
        // What only scrolls, and all shows, is not pulled about.
        let fits = self.beyond().iter().sum::<i64>() <= 0;
        if past == 0 || (self.only.is_some() && fits) {
            return;
        }
        match pushed {
            Some(Scrolling::Fingers) => self.pull.fingers += past as f32,
            // An end came in from under a finger, as when it drags the keyboard
            // away: its own move is still to come, and starts from there.
            None if self.is_held() => self.pull.fingers += past as f32,
            Some(Scrolling::Momentum) => {
                // The system's own coast is told frame by frame.
                let past = if self.finger.is_some() { past } else { 0 };
                self.pull = Pull::flung(now, past as f32, self.speed);
                self.coast = None;
            }
            _ => {}
        }
    }

    /// A key that scrolls, while the list has the keyboard or takes its
    /// paging. Says whether it was one.
    pub fn scroll_key(&mut self, press: &KeyPress, still: bool, now: Time) -> bool {
        let Modifiers {
            shift,
            control,
            alt,
            command,
        } = press.modifiers;
        let page = self.view.height - self.readable() - self.view.px(OVERLAP);
        let page = page.max(self.view.px(STEP));
        let step = self.view.px(STEP);
        let ends = !alt && !shift;
        let plain = !(control || alt || command);
        let by = match press.key {
            Key::PageUp if plain => page,
            Key::PageDown if plain => -page,
            Key::Space if plain => {
                if shift {
                    page
                } else {
                    -page
                }
            }
            Key::Up if plain && !shift => step,
            Key::Down if plain && !shift => -step,
            Key::Home if ends => return self.go_end(false, still, now),
            Key::End if ends => return self.go_end(true, still, now),
            Key::Up if command && ends => return self.go_end(false, still, now),
            Key::Down if command && ends => return self.go_end(true, still, now),
            _ => return false,
        };
        self.go_by(by, still, now);
        true
    }

    fn go_end(&mut self, end: bool, still: bool, now: Time) -> bool {
        self.taken_over(now);
        let Some(last) = self.tall.len().checked_sub(1) else {
            return true;
        };
        let (at, to) = match end {
            true => (
                last,
                self.view.height - self.view.pad[1] - self.tall.at(last),
            ),
            false => (0, self.view.pad[0]),
        };
        self.go_to(at, to, !still, true);
        if end && self.glide.is_none() {
            self.aim = Some(Aim::End);
        }
        true
    }

    /// The reader's move of so many pixels, up to an end, with a short glide.
    pub fn go_by(&mut self, by: i32, still: bool, now: Time) {
        let on = self.glide.filter(|glide| glide.reader);
        self.taken_over(now);
        let [above, below] = self.beyond().map(|it| it.clamp(0, 1 << 24) as i32);
        let (row, from) = match (&on, &self.held) {
            // On from where the last is going.
            (Some(glide), _) => (glide.at, glide.to),
            (None, Some(held)) if self.tall.len() > held.at => {
                (held.at, self.start_of(held.at) as i32)
            }
            _ => return,
        };
        let gone = from - self.start_of(row) as i32;
        let to = (gone + by).clamp(-below, above) - gone;
        self.go_to(row, from + to, !still, true);
    }

    /// Scrolls no further than brings a stretch of a row into sight.
    pub fn reveal(&mut self, row: Id, within: Range<i32>, now: Time) {
        let Some((at, y, _)) = self
            .put_places()
            .into_iter()
            .find(|(at, ..)| self.row_id(self.list.id(*at)) == row)
        else {
            return;
        };
        if self.stuck.is_some_and(|(stuck, ..)| stuck == at) {
            return;
        }
        let (from, to) = (y + within.start, y + within.end);
        // Clear of the faded ends too, as far as there is room for that.
        let (line, end) = (self.readable(), self.view.height);
        let spare = (end - line - (to - from)).max(0);
        let fades = self.view.fades.min(spare / 2);
        let (line, end) = (line + fades, end - fades);
        let by = match () {
            () if from < line => line - from,
            () if to > end => (end - to).max(line - from),
            () => return,
        };
        self.taken_over(now);
        self.aim = Some(Aim::Row(at, y + by));
        self.pushed = Some(Scrolling::Wheel);
    }

    /// Where every row near enough to have been put somewhere is.
    fn put_places(&self) -> Vec<(usize, i32, i32)> {
        let far = self.near.values().map(|it| it.at);
        let far = far.filter(|at| *at < self.tall.len() && !self.rows.contains(at));
        let far = far.map(|at| (at, self.start_of(at) as i32, self.tall.at(at)));
        self.placed().chain(far).collect()
    }

    /// Something in a row was pressed, or chosen from a menu it opened: what
    /// comes of it leaves that where it is. `path` is the elements it is in
    /// from the row inwards, with how far below the row's start each stands.
    pub fn press(&mut self, path: Vec<(Id, i32)>, due: u64) {
        let row = path.first().map(|it| it.0);
        let placed = self.put_places().into_iter();
        let mut placed = placed.map(|(at, y, _)| (self.list.id(at), at, y));
        let Some((row, at, y)) = placed.find(|(id, ..)| Some(self.row_id(*id)) == row) else {
            return;
        };
        // One that stands at the top is not where its row is.
        if self.stuck.is_some_and(|(stuck, ..)| stuck == at) {
            return;
        }
        let held = Held {
            row,
            at,
            y,
            path,
            word: None,
        };
        self.pressed = Some((due, held));
    }

    /// Something was pressed that says which row is to stay where it is.
    pub fn hold(&mut self, row: RowId) {
        // All between it and what shows is laid out for as long as it is held.
        let near = i64::from(self.view.height) * 2;
        let at = self.find(row).map(|at| (at, self.start_of(at)));
        let Some((at, y)) = at.filter(|(_, y)| y.abs() <= near) else {
            return;
        };
        self.held = Some(Held::row(row, at, y as i32));
        (self.latched, self.pressed) = (Latched::Long, None);
    }

    // Its bar.

    /// Whether it has more than shows.
    pub fn moves(&self) -> bool {
        !self.tall.is_empty() && self.beyond().iter().any(|it| *it > 0)
    }

    /// The bar's start and length, from the top of the view, in pixels; none
    /// where everything shows.
    fn thumb(&self) -> Option<[f32; 2]> {
        let height = self.view.height as f32;
        let [above, below] = self.beyond().map(|it| it.max(0) as f32);
        if self.tall.is_empty() || above + below < 1.0 {
            return None;
        }
        let long = height * height / (above + below + height);
        let long = long.max(24.0 * self.view.scale).min(height);
        let at = match self.drag {
            Some(drag) => drag.at.min(height - long),
            None => (height - long) * above / (above + below),
        };
        Some([at, long])
    }

    /// The bar as it is drawn, from the top of the view in points, and how
    /// strongly. One that floats shows while the list is moved, and to a
    /// pointer that comes for it.
    pub fn bar(&self, now: Time, always: bool, over: bool) -> Option<([f32; 2], f32)> {
        let thumb = self.thumb()?.map(|px| px / self.view.scale);
        if always || over || self.drag.is_some() {
            return Some((thumb, 1.0));
        }
        let since = now.saturating_sub(self.moved?);
        let fades = since.saturating_sub(BAR_STAYS).as_secs_f32() / BAR_FADES.as_secs_f32();
        Some((thumb, 1.0 - fades)).filter(|(_, by)| *by > 0.0)
    }

    /// Where the bar is drawn on a list that fingers move: thin, and between
    /// what lies over the list's ends, which its padding keeps clear of.
    pub fn finger_bar(&self, y: f32, long: f32) -> Option<[f32; 2]> {
        self.finger?;
        let of = |px: i32| px as f32 / self.view.scale;
        let [above, below] = self.view.pad.map(|px| of(px) + 3.0);
        let height = of(self.view.height);
        let part = ((height - above - below) / height).max(0.0);
        Some([above + y * part, long * part])
    }

    /// The pointer went down on its bar, `y` below the top of the view.
    pub fn take_bar(&mut self, y: f32, still: bool, now: Time) {
        let y = y * self.view.scale;
        let Some([at, long]) = self.thumb() else {
            return;
        };
        if y >= at && y < at + long {
            self.taken_over(now);
            self.drag = Some(Drag { grip: y - at, at });
        } else {
            let page = self.view.height - self.view.px(OVERLAP);
            self.go_by(if y < at { page } else { -page }, still, now);
        }
    }

    /// The pointer moves with the bar. What is left of the list on that side
    /// goes by as what is left of the bar's way does, so its ends are the
    /// list's whatever the rows between turn out to measure.
    pub fn drag_bar(&mut self, y: f32, now: Time) -> bool {
        let Some(([_, long], mut drag)) = self.thumb().zip(self.drag) else {
            return false;
        };
        let way = self.view.height as f32 - long;
        let at = (y * self.view.scale - drag.grip).clamp(0.0, way.max(0.0));
        let [above, below] = self.beyond().map(|it| it.max(0) as f64);
        let by = f64::from(at - drag.at);
        let by = match by > 0.0 {
            true => below * by / f64::from(way - drag.at).max(1e-3),
            false => above * by / f64::from(drag.at).max(1e-3),
        };
        drag.at = at;
        self.moved = Some(now);
        self.drag = Some(drag);
        if by != 0.0 {
            self.aim = Some(Aim::Down((above + by).round() as i64));
            self.pushed = Some(Scrolling::Wheel);
        }
        true
    }

    // Picking rows.

    /// The row at a place below the top of the view, or nearest it.
    fn row_at(&self, y: f32) -> Option<usize> {
        let y = whole(y * self.view.scale).clamp(self.readable(), self.view.height - 1);
        let mut placed = self.placed().filter(|(.., tall)| *tall > 0);
        let first = placed.next()?;
        let under = placed.take_while(|(_, top, _)| *top <= y).last();
        Some(under.unwrap_or(first).0)
    }

    pub fn take_rows(&mut self, y: f32, modifiers: Modifiers, now: Time) {
        if !self.list.picks() {
            return;
        }
        let inside = whole(y * self.view.scale) < self.bottom;
        if let Some(at) = self.row_at(y).filter(|_| inside) {
            self.picking = Some(Picking {
                rows: [at, at],
                y,
                dragged: false,
                by_finger: false,
                modifiers,
                ran: now,
            });
        }
    }

    /// Says whether it came to another row.
    pub fn drag_rows(&mut self, y: f32, now: Time) -> bool {
        let Some(picking) = &mut self.picking else {
            return false;
        };
        (picking.y, picking.ran) = (y, now);
        let was = picking.rows;
        self.reach();
        self.picking.is_some_and(|it| it.rows != was)
    }

    /// A finger that has stayed picks the row under it, and from then on
    /// drags. Says whether there was one to pick.
    pub fn hold_row(&mut self, y: f32, now: Time) -> bool {
        self.take_rows(y, Modifiers::default(), now);
        let first = self.picking.as_mut().and_then(|picking| {
            (picking.dragged, picking.by_finger) = (true, true);
            let [at, _] = picking.rows;
            self.list.pick(at, at, true, picking.modifiers)
        });
        if first.is_none() {
            self.picking = None;
        }
        self.said.extend(first);
        self.picking.is_some()
    }

    /// Picks up every row between where the drag was and where it is.
    fn reach(&mut self) {
        let Some(mut picking) = self.picking else {
            return;
        };
        let Some(at) = self.row_at(picking.y) else {
            return;
        };
        let [from, mut to] = picking.rows;
        while to != at {
            if !picking.dragged {
                picking.dragged = true;
                let first = self.list.pick(from, from, true, picking.modifiers);
                self.said.extend(first);
            }
            to = if at > to { to + 1 } else { to - 1 };
            self.said
                .extend(self.list.pick(from, to, true, picking.modifiers));
        }
        picking.rows = [from, to];
        self.picking = Some(picking);
    }

    /// The pointer was let go.
    pub fn release(&mut self, now: Time) {
        if self.drag.take().is_some() {
            self.moved = Some(now);
        }
        if let Some(picking) = self.picking.take()
            && !picking.dragged
        {
            let [at, _] = picking.rows;
            self.said
                .extend(self.list.pick(at, at, false, picking.modifiers));
        }
    }

    /// How fast the list runs under a drag held near an edge, in pixels a
    /// second.
    fn runs(&self) -> f32 {
        let Some(picking) = self.picking.filter(|it| it.dragged) else {
            return 0.0;
        };
        let height = self.view.height as f32 / self.view.scale;
        // A finger cannot go past the edge of a screen, and what lies over
        // the ends of the rows hides them.
        let pad = self.view.pad.map(|px| px as f32 / self.view.scale);
        let (edge, [top, end]) = match picking.by_finger {
            true => (FINGERS_EDGE, pad),
            false => (EDGE, [0.0; 2]),
        };
        let into = |far: f32| match far {
            far if far < edge => {
                RUNS.start + (RUNS.end - RUNS.start) * ((edge - far) / edge).min(1.0)
            }
            _ => 0.0,
        };
        (into(picking.y - top) - into(height - end - picking.y)) * self.view.scale
    }

    fn run_edge(&mut self, now: Time) {
        let fast = self.runs();
        let Some(picking) = &mut self.picking else {
            return;
        };
        let took = now.saturating_sub(picking.ran);
        picking.ran = now;
        if fast != 0.0 && !took.is_zero() {
            self.moved = Some(now);
            self.part += fast * took.as_secs_f32().min(0.05);
            let px = self.part.round();
            self.part -= px;
            if let Some(held) = &mut self.held {
                held.y += px as i32;
                self.pushed = Some(Scrolling::Wheel);
            }
        }
    }

    // Time.

    /// When it will next be another way by itself.
    pub fn wakes(&self, always: bool) -> Option<Time> {
        let [above, below] = self.beyond();
        let fast = self.runs();
        let runs = self.glide.is_some()
            || self.coast.is_some()
            || !self.pull.is_back(self.settled, self.view.bends)
            || (fast > 0.0 && above > 0)
            || (fast < 0.0 && below > 0);
        if runs {
            return Some(Time::ZERO);
        }
        let carried = self.carried().filter(|at| *at > self.settled);
        let Some(moved) = self.moved else {
            return carried;
        };
        let rests = moved + if self.fingers { LOST } else { RESTS };
        let fades = moved + BAR_STAYS;
        let fading = !always && self.settled >= fades && self.settled < fades + BAR_FADES;
        let times = [rests, fades, fades + BAR_FADES];
        let times = times.into_iter().filter(|at| *at > self.settled);
        let times = times.chain(carried);
        times.chain(fading.then_some(Time::ZERO)).min()
    }

    /// Whether time alone has changed something since it was last laid out.
    pub fn is_due(&self, now: Time, always: bool) -> bool {
        now > self.settled && self.wakes(always).is_some_and(|at| at <= now)
    }

    /// How far everything is drawn from its place, past an end.
    pub fn pulled(&self, now: Time) -> i32 {
        let long = self.view.room();
        whole(self.pull.shows(now, self.view.bends, long))
    }

    /// Whether all of it moves as the room under it shrinks, or grows by up to
    /// this much: what comes down then has to be there.
    pub fn moves_with_its_room(&self, now: Time, by: f32) -> bool {
        let [above, below] = self.beyond();
        let lifts = self.list.how().lifts && !self.is_held() && below > 0;
        (below == 0 || lifts) && above as f32 >= by && self.pulled(now) == 0
    }

    /// How far its beginning is drawn above where it would be at rest there, or
    /// below that while it is pulled past it.
    pub fn gone(&self) -> i64 {
        self.beyond()[0] - i64::from(self.pulled(self.settled))
    }

    /// How much longer it is drawn past an end, where that is what ends do.
    pub fn stretched(&self, now: Time) -> f32 {
        let long = self.view.height as f32;
        self.pull.stretch(now, self.view.bends, long)
    }

    pub fn key(&self, press: &KeyPress) -> Option<A> {
        self.list.key(press)
    }

    /// Puts every row between two that are in place for the next layout, or
    /// all there are.
    pub fn ask_for(&mut self, between: Option<[Id; 2]>) {
        let all = 0..self.tall.len();
        self.asked_for = match between {
            None => Some(all),
            Some(ends) => {
                let at = |row: Id| {
                    let mut near = self.near.values().map(|it| it.at);
                    near.find(|at| self.row_id(self.list.id(*at)) == row)
                };
                let [a, b] = ends.map(at);
                a.zip(b).map(|(a, b)| a.min(b)..a.max(b) + 1)
            }
        };
    }
}

pub(crate) type Rolled<A> = Rc<RefCell<Roll<A>>>;

/// What the elements around it ask of a list.
impl<A: Clone + 'static> Ui<A> {
    pub(crate) fn still(&self) -> bool {
        self.around.reduced_motion
    }

    fn always(&self) -> bool {
        self.around.scroll_bars == ScrollBars::Always
    }

    /// What is kept of the list with this id, level with its description.
    pub(crate) fn rolled(&mut self, list: Rc<dyn Listed<A>>, id: Id) -> Rolled<A> {
        let shows = self.shows;
        if let Some(roll) = self.lists.get(&id) {
            let parts = &self.parts;
            let is = |id: Id, part: &dyn AnyPart<A>| {
                parts.get(&id).is_some_and(|kept| part.is(&*kept.value))
            };
            roll.borrow_mut().update(list, shows, is);
            return roll.clone();
        }
        let roll = Rc::new(RefCell::new(Roll::new(id, list)));
        self.lists.insert(id, roll.clone());
        roll
    }

    /// Puts a list's rows among the places.
    pub(crate) fn rows(
        &mut self,
        roll: &Rolled<A>,
        (at, clip): (Rect, Round),
        me: usize,
        places: &mut Vec<Place<A>>,
    ) {
        let node = places[me].node.clone();
        let scale = self.around.scale;
        let [top, right, bottom, left] = node.style.pad;
        let instead = roll.borrow().list.how().fades;
        let fades = instead.or(node.style.fades.map(|into| (FADE, into)));
        let room = if instead.is_some() {
            0.0
        } else {
            self.shop.bar
        };
        let base = whole(at.y * scale);
        let view = View {
            base,
            height: whole(at.bottom() * scale) - base,
            pad: [whole(top * scale), whole(bottom * scale)],
            fades: whole(fades.map_or(0.0, |(over, _)| over) * scale),
            width: at.width - left - right - room,
            scale,
            start: match base {
                0 => [self.around.phone.above, self.around.phone.title].map(whole),
                _ => [0; 2],
            },
            free: self.around.phone.free,
            bends: self.around.bounce.into(),
        };
        if view.height <= 0 || view.width <= 0.0 {
            return;
        }
        let ends = self.picked_ends().into_iter().flatten();
        let pins = [self.focus, self.held].into_iter().flatten().chain(ends);
        let pins: Vec<Id> = pins.filter_map(|pin| self.row_of(pin, node.id)).collect();
        let picks = self.picks_from().or_else(|| self.picked_in_sight());
        let picks = picks.is_some_and(|from| self.row_of(from, node.id).is_some());
        roll.borrow_mut().settle(self, view, &pins, picks);
        let (puts, pulled, head) = {
            let roll = roll.borrow_mut();
            (roll.put(), roll.pulled(self.now), roll.head_ends())
        };
        let inner = rect(at.x + left, at.y, view.width, at.height);
        let sight = self.sight;
        let mut under = clip;
        for mut put in puts {
            put.y += pulled;
            let place = roll
                .borrow()
                .placing(&put.node, &mut self.shop, &put, inner);
            // All of a row the keyboard is in stays in place, since that may
            // be anywhere in it.
            self.sight =
                (put.kind == PutAs::Row).then(|| [at.y - at.height, at.bottom() + at.height]);
            self.walk(&put.node, place, under, Some(me), places);
            if let (PutAs::Head, Some(ends)) = (put.kind, head) {
                let ends = (base + ends + pulled) as f32 / scale;
                let below = rect(at.x, ends, at.width, (at.bottom() - ends).max(0.0));
                under = clip.both(below.into());
            }
        }
        self.sight = sight;
        if let Some((over, into)) = fades {
            let clear = into.alpha(0, 0);
            let [above, below] = roll.borrow().beyond().map(|it| it > 0);
            let first = rect(at.x, at.y, at.width, over);
            let last = rect(at.x, at.bottom() - over, at.width, over);
            let ends = [(above, first, [into, clear]), (below, last, [clear, into])];
            for (number, (more, at, fill)) in ends.into_iter().enumerate() {
                if more {
                    let id = node.id.within(("fade", number));
                    let mut fade = Node::plain(id, Is::Layers, node.says.from);
                    fade.style.fill = Some(fill);
                    fade.style.unfelt = true;
                    places.push(Place {
                        node: Rc::new(fade),
                        at,
                        clip,
                        parent: Some(me),
                    });
                }
            }
        }
        if instead.is_none() && roll.borrow().thumb().is_some() {
            let at = rect(at.right() - BAR, at.y, BAR, at.height);
            let bar = Node::plain(node.id.within("bar"), Is::Bar(roll.clone()), node.says.from);
            places.push(Place {
                node: Rc::new(bar),
                at,
                clip,
                parent: Some(me),
            });
        }
    }

    /// The row of a list that something is in, by the row's own element.
    fn row_of(&self, id: Id, list: Id) -> Option<Id> {
        let places = &self.geometry.places;
        let mut at = self.geometry.at(id)?;
        while let Some(up) = places[at].parent {
            if places[up].node.id == list {
                return Some(places[at].node.id);
            }
            at = up;
        }
        None
    }

    /// The nearest list of rows something is in a row of.
    pub(crate) fn rows_around(&self, id: Id) -> Option<Id> {
        let places = &self.geometry.places;
        let mut at = places[self.geometry.at(id)?].parent;
        while let Some(here) = at {
            let is = &places[here].node.is;
            if matches!(is, Is::List(roll) if roll.borrow().only.is_none()) {
                return Some(places[here].node.id);
            }
            at = places[here].parent;
        }
        None
    }

    /// The nearest list something is in, or is.
    pub(crate) fn list_around(&self, id: Id) -> Option<(Id, Rolled<A>)> {
        let places = &self.geometry.places;
        let mut at = self.geometry.at(id);
        while let Some(here) = at {
            if let Is::List(roll) = &places[here].node.is {
                return Some((places[here].node.id, roll.clone()));
            }
            at = places[here].parent;
        }
        None
    }

    /// What Tab goes to in a list past the rows that are in place, where the
    /// keyboard is on the last of those.
    pub(crate) fn tab_on(&mut self, next: Option<Id>, back: bool) -> Option<Id> {
        let focus = self.focus?;
        let (list, roll) = self.list_around(focus).filter(|(list, _)| *list != focus)?;
        if next.is_some_and(|next| self.list_around(next).is_some_and(|it| it.0 == list)) {
            return None;
        }
        let row = self.row_of(focus, list)?;
        let found = roll.borrow_mut().seek(self, row, back, back)?;
        self.stale = true;
        self.level(self.now);
        Some(found)
    }

    /// The list whose rows the arrows go between, where the keyboard is on
    /// one of them.
    pub(crate) fn stepped(&self) -> Option<(Id, Rolled<A>)> {
        let focus = self.focus?;
        let found = self.list_around(focus)?;
        (found.0 != focus && found.1.borrow().steps()).then_some(found)
    }

    /// An arrow in such a list: what there is to press in the next row, or in
    /// the one that has this one under it.
    pub(crate) fn step_to(&mut self, key: Key) -> Option<Id> {
        let (list, roll) = self.stepped()?;
        let row = self.row_of(self.focus?, list)?;
        let found = match key {
            Key::Left => roll.borrow_mut().out(self, row),
            key => roll.borrow_mut().seek(self, row, key == Key::Up, false),
        }?;
        self.stale = true;
        self.level(self.now);
        Some(found)
    }

    /// The ids in a row that something is kept for.
    fn kept_in(&self, node: &Node<A>) -> Vec<Id> {
        let mut kept = Vec::new();
        let mut look = vec![node];
        while let Some(node) = look.pop() {
            let id = node.id;
            if self.slots.contains_key(&id)
                || self.lists.contains_key(&id)
                || self.sideways.contains_key(&id)
            {
                kept.push(id);
            }
            look.extend(node.kids.iter().map(|kid| &**kid));
            look.extend(node.float.iter().map(|it| &*it.what));
        }
        kept
    }

    /// What is pressed in a row stays where it is on screen when the row
    /// opens or closes for it.
    pub(crate) fn hold_still(&self, id: Id) {
        let places = &self.geometry.places;
        let Some(mut at) = self.geometry.at(id) else {
            return;
        };
        let holds = places[at].node.says.holds;
        let scale = self.around.scale;
        let mut path = Vec::new();
        while let Some(up) = places[at].parent {
            path.push((places[at].node.id, places[at].at.y));
            if let Is::List(roll) = &places[up].node.is {
                let row = places[at].at.y;
                let path = path.iter().rev();
                let path = path.map(|(id, y)| (*id, whole((y - row) * scale)));
                let due = self.shows + 1;
                let mut roll = roll.borrow_mut();
                roll.press(path.collect(), due);
                if let Some(row) = holds {
                    roll.hold(row);
                }
                return;
            }
            at = up;
        }
    }

    /// Moves a list as the reader's own scrolling does, by so many points;
    /// below zero towards the end.
    pub(crate) fn scroll_by(&mut self, id: Id, by: f32) {
        self.scroll_list(id, by * self.around.scale, Scrolling::Wheel);
    }

    pub(crate) fn asides_run(&self) -> bool {
        let asides = self.sideways.values();
        let runs = asides.filter(|aside| aside.borrow_mut().runs(self.now));
        // Every one of them has to go on.
        runs.count() > 0
    }

    pub(crate) fn go_to_top(&mut self) {
        if let Some(roll) = self.main_list() {
            roll.borrow_mut().go_end(false, self.still(), self.now);
            (self.stale, self.dirty) = (true, true);
        }
    }

    pub(crate) fn is_scrolled(&self) -> bool {
        let list = self.main_list();
        list.is_some_and(|roll| roll.borrow().beyond()[0] > 0)
    }

    /// The largest on the screen.
    fn main_list(&self) -> Option<Rolled<A>> {
        let lists = self
            .geometry
            .live_places()
            .filter_map(|place| match &place.node.is {
                Is::List(roll) => Some((place.at.width * place.at.height, roll)),
                _ => None,
            });
        let largest = lists.max_by(|a, b| a.0.total_cmp(&b.0));
        largest.map(|(_, roll)| roll.clone())
    }

    pub(crate) fn is_scrolling(&self) -> bool {
        self.lists
            .values()
            .any(|roll| roll.borrow().is_coasting(self.now))
    }

    pub(crate) fn scroll_list(&mut self, id: Id, by: f32, how: Scrolling) {
        if let Some(roll) = self.lists.get(&id) {
            roll.borrow_mut().scroll(by, how, self.now);
            (self.stale, self.dirty) = (true, true);
        }
    }

    /// The pointer goes down, moves while held, or lets go, on a list or its
    /// bar. The place is in points.
    /// Says whether a drag that picks rows came to another.
    pub(crate) fn drag_list(&mut self, id: Id, at: Point, step: Dragged) -> bool {
        let geometry = self.geometry.clone();
        let Some(place) = geometry.find(id) else {
            return false;
        };
        let (roll, bar) = match &place.node.is {
            Is::Bar(roll) => (roll, true),
            Is::List(roll) => (roll, false),
            _ => return false,
        };
        let (y, now, still) = (at.y - place.at.y, self.now, self.still());
        let mut roll = roll.borrow_mut();
        let mut came = false;
        match (step, bar) {
            (Dragged::Down(_), true) => roll.take_bar(y, still, now),
            (Dragged::Down(held), false) => roll.take_rows(y, held, now),
            (Dragged::Moved, true) => {
                roll.drag_bar(y, now);
            }
            (Dragged::Moved, false) => came = roll.drag_rows(y, now),
            (Dragged::Up, _) => roll.release(now),
        }
        (self.stale, self.dirty) = (true, true);
        came
    }

    /// A finger rests on a list whose rows can be picked. Says whether it
    /// took one.
    pub(crate) fn hold_row(&mut self, id: Id, at: Point) -> bool {
        let geometry = self.geometry.clone();
        let Some(place) = geometry.find(id) else {
            return false;
        };
        let Is::List(roll) = &place.node.is else {
            return false;
        };
        (self.stale, self.dirty) = (true, true);
        roll.borrow_mut().hold_row(at.y - place.at.y, self.now)
    }

    /// A key nothing nearer the keyboard took: for the list it is in, or the
    /// one that takes paging wherever the keyboard is, or the only one there
    /// is, as in a sheet.
    pub(crate) fn key_to_list(&mut self, press: &KeyPress) -> Option<Option<A>> {
        let around = self.focus.and_then(|focus| self.list_around(focus));
        let typing = self.typing().is_some();
        let roll = match around {
            Some((id, roll)) => {
                // A key a button in it has no use for is the list's, and the
                // keyboard goes with it: Return after an arrow is about the
                // row the arrow came to, not that button.
                let whole = Some(id) == self.focus;
                let own = (whole || !typing).then(|| roll.borrow().key(press));
                if let Some(action) = own.flatten() {
                    if !whole {
                        self.hand_to(id);
                    }
                    return Some(Some(action));
                }
                roll
            }
            None => {
                let lists = self.geometry.live_places();
                let lists = lists.filter_map(|it| match &it.node.is {
                    Is::List(roll) => Some(roll.clone()),
                    _ => None,
                });
                let mut lists: Vec<Rolled<A>> = lists.collect();
                let pages = lists.iter().position(|roll| roll.borrow().pages());
                let alone = (lists.len() == 1).then_some(0);
                lists.swap_remove(pages.or(alone)?)
            }
        };
        // A field leaves these where they do nothing in it. The letters and
        // arrows it leaves are not for scrolling.
        let command = press.modifiers.command;
        let pages = match press.key {
            Key::PageUp | Key::PageDown | Key::Home | Key::End => true,
            Key::Up | Key::Down => command,
            _ => false,
        };
        if typing && !pages {
            return None;
        }
        let took = roll.borrow_mut().scroll_key(press, self.still(), self.now);
        took.then(|| {
            (self.stale, self.dirty) = (true, true);
            None
        })
    }

    /// Scrolls the rows a place is in until it shows.
    pub(crate) fn reveal_in(&mut self, roll: &Rolled<A>, row: Rect, row_id: Id, what: Rect) {
        let px = |y: f32| whole((y - row.y) * self.around.scale);
        // With what stands close around it: a field's frame, the ring round a
        // button.
        let top = (what.y - ROUND).max(row.y);
        let bottom = (what.bottom() + ROUND).min(row.bottom());
        roll.borrow_mut()
            .reveal(row_id, px(top)..px(bottom), self.now);
        (self.stale, self.dirty) = (true, true);
    }

    pub(crate) fn lists_say(&mut self) -> Vec<A> {
        let lists = self.lists.values();
        lists.flat_map(|roll| roll.borrow_mut().drain()).collect()
    }

    pub(crate) fn lists_have_news(&self) -> bool {
        self.lists.values().any(|roll| roll.borrow().has_news())
    }

    pub(crate) fn lists_are_due(&self) -> bool {
        let (now, always) = (self.now, self.always());
        self.lists
            .values()
            .any(|roll| roll.borrow().is_due(now, always))
    }

    /// Puts the rows two things are in, and all between, in the geometry
    /// until the next layout.
    pub(crate) fn with_rows_between(&mut self, list: Id, a: Id, b: Id) {
        let ends = self.row_of(a, list).zip(self.row_of(b, list));
        if let Some((a, b)) = ends {
            self.with_rows(list, Some([a, b]));
        }
    }

    pub(crate) fn with_all_rows(&mut self, list: Id) {
        self.with_rows(list, None);
    }

    fn with_rows(&mut self, list: Id, between: Option<[Id; 2]>) {
        if let Some(roll) = self.lists.get(&list) {
            roll.borrow_mut().ask_for(between);
            self.stale = true;
            self.level(self.now);
            self.stale = true;
        }
    }
}

/// What a held pointer does to a list or its bar.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Dragged {
    Down(Modifiers),
    Moved,
    Up,
}

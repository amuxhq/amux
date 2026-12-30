//! A field to write in, of one line or many.
//!
//! The app holds the words. The field holds what is about typing them (the
//! caret, the selection, undo, what an input method has not finished) and
//! says each change as an [`Edit`]; see [`crate::edit`] for how the two keep
//! level.
//!
//! An input method calls it at any time through [`Typing`], in the middle of
//! a turn too. What it changes waits in the field until the next turn takes
//! it out. What it asks about words is answered from the field as it stands,
//! and what it asks about places from the last finished layout.

use std::cell::{Cell, RefCell};
use std::hash::Hash;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use accesskit::Role;

use crate::brush::Brush;
use crate::caret::{Caret, meeting};
use crate::color::Shade;
use crate::edit::{Edit, Given, Text, Writing, cleaned, paragraph_around, word_around};
use crate::el::{Came, El, Filling, Id, Item, Kept, Stands, Told, slot_with};
use crate::geom::{Point, Rect, Size, point, rect, size};
use crate::keys::{Does, Way, does};
use crate::layout::Shop;
use crate::paragraphs::Paragraphs;
use crate::pick::By;
use crate::text::{HOLE, Span, Type, span};
use crate::told::{Asked, Lines};
use crate::window::{
    self, Ask, Button, Clip, Input, Key, KeyPress, Modifiers, Press, Selection, Time, Typing,
};

/// How a field's words look.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub set: Type,
    /// Room added between its lines.
    pub leading: f32,
    pub ink: Shade,
    pub placeholder: Shade,
    pub caret: Shade,
}

/// Some of a field's words, in bytes, set another way.
pub type Styled = (Range<usize>, Type, Shade);

/// A field as a screen describes it. See [`field`].
pub struct Field<A> {
    key: Id,
    given: Given,
    typed: Rc<dyn Fn(Edit) -> A>,
    look: Look,
    placeholder: String,
    placeholder_set: Type,
    lines: (usize, usize),
    keys: Vec<(Key, Modifiers, Option<A>)>,
    takes: Option<Takes<A>>,
    styled: Option<fn(&str) -> Vec<Styled>>,
    chips: Vec<(u64, String)>,
    caret: Option<CaretAway<A>>,
    secret: bool,
    hides: Option<Hides>,
    hugs: bool,
}

/// Where in some words there is what is not to be seen, in order, each within
/// one line.
type Hides = fn(&str) -> Vec<Range<usize>>;

/// How often the words and the caret had moved, and whether the person looks.
type Stood = (u64, u64, bool);

/// What the app knows of the caret, and what tells it otherwise.
type CaretAway<A> = (bool, Rc<dyn Fn(bool) -> A>);
type Takes<A> = Rc<dyn Fn(&Clip, Range<usize>) -> Option<A>>;

/// A chip among a field's words: its number, what copying it says, and how
/// it is drawn.
pub struct Chip<A> {
    pub id: u64,
    pub name: String,
    pub el: El<A>,
}

/// A field for these words. `typed` makes the action that tells the app of
/// an edit.
///
/// The caret, the selection and undo belong to `key`, which says whose words
/// they are, such as a chat's draft. They stay wherever on the screen the
/// field is, and are never another's. No two fields of one window have one
/// key, whether or not they are ever on screen together: the second would
/// take up where the first left off.
pub fn field<A>(
    key: impl Hash,
    given: Given,
    look: Look,
    typed: impl Fn(Edit) -> A + 'static,
) -> Field<A> {
    Field {
        key: Id::ROOT.within(("field", key)),
        given,
        typed: Rc::new(typed),
        look,
        placeholder: String::new(),
        placeholder_set: look.set,
        lines: (1, 1),
        keys: Vec::new(),
        takes: None,
        styled: None,
        chips: Vec::new(),
        caret: None,
        secret: false,
        hides: None,
        hugs: false,
    }
}

impl<A: Clone + 'static> Field<A> {
    pub fn placeholder(mut self, words: impl Into<String>) -> Self {
        self.placeholder = words.into();
        self
    }

    /// Its placeholder is set another way than what is written: a sentence
    /// where a code goes.
    pub fn placeholder_set(mut self, set: Type) -> Self {
        self.placeholder_set = set;
        self
    }

    /// Stands this many lines tall when empty, and grows to that many before
    /// it scrolls. Without this a field has one line, which scrolls sideways,
    /// and Enter is not its own.
    pub fn lines(mut self, least: usize, most: usize) -> Self {
        self.lines = (least, most);
        self
    }

    /// A key that does something else here, or nothing, rather than what it
    /// does in words. Enter held down does it once.
    pub fn on(self, key: Key, action: Option<A>) -> Self {
        self.on_held(key, Modifiers::default(), action)
    }

    pub fn on_held(mut self, key: Key, held: Modifiers, action: Option<A>) -> Self {
        self.keys.push((key, held, action));
        self
    }

    /// What the app would rather have of what is pasted or dropped, with the
    /// words it goes over; the field takes the rest as words. Those it goes
    /// over stay until the app puts something in their place, since it may
    /// refuse what it is given.
    pub fn takes(mut self, takes: impl Fn(&Clip, Range<usize>) -> Option<A> + 'static) -> Self {
        self.takes = Some(Rc::new(takes));
        self
    }

    /// For an app that does otherwise while the words are being changed
    /// rather than gone on with: `says` tells it that the caret left the end
    /// of them, or something in them was selected, and that it is back.
    /// `told` is what the app knows.
    pub fn caret_away(mut self, told: bool, says: impl Fn(bool) -> A + 'static) -> Self {
        self.caret = Some((told, Rc::new(says)));
        self
    }

    /// How some of the words are set, worked out from them alone.
    pub fn styled(mut self, styled: fn(&str) -> Vec<Styled>) -> Self {
        self.styled = Some(styled);
        self
    }

    /// Shows a dot for each letter, and copies none.
    pub fn secret(mut self) -> Self {
        self.secret = true;
        self
    }

    /// Shows a dot for each letter of what `hides` finds, but on the lines
    /// where the person is: those they write on or selected something of.
    pub fn hides(mut self, hides: Hides) -> Self {
        self.hides = Some(hides);
        self
    }

    /// Is only as wide as what is in it, so that words can stand at the end of
    /// a row, rather than taking what room there is.
    pub fn hugs(mut self) -> Self {
        self.hugs = true;
        self
    }

    /// The field on screen. Each chip among the words given needs one here.
    #[track_caller]
    pub fn el(mut self, chips: impl IntoIterator<Item = Chip<A>>) -> El<A> {
        let mut drawn = Vec::new();
        for chip in chips {
            self.chips.push((chip.id, chip.name));
            drawn.push(chip.el.id(("chip", chip.id)));
        }
        // Whatever they are called, a secret is not in the field that showed
        // what was written before it.
        let key = self.key.within(self.secret);
        slot_with((), self, drawn).clip().id_anywhere(key)
    }
}

/// What the field and whoever types into it both reach.
struct Shared {
    writing: RefCell<Writing>,
    paragraphs: RefCell<Paragraphs>,
    placed: Cell<Placed>,
    one_line: bool,
    secret: bool,
    hides: Option<Hides>,
    /// The person went somewhere in it since the keys came to it: where the
    /// caret stands before that shows nothing.
    looks: Cell<bool>,
    /// What is hidden, and the words, caret and look that was found for.
    hidden: RefCell<Option<(Stood, Dotted)>>,
    /// Moves with the caret and with where it is on screen.
    place: Cell<u64>,
}

/// Where the words were last put.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Placed {
    at: Rect,
    scale: f32,
    /// How far its words are scrolled.
    gone: Point,
    caret: Rect,
}

const DOT: &str = "•";

/// The parts of some words that are shown as dots, in order.
#[derive(Clone, Debug, Default, PartialEq)]
struct Dotted(Vec<Range<usize>>);

impl Dotted {
    fn dots(words: &str, part: Range<usize>) -> usize {
        words[part].chars().count() * DOT.len()
    }

    fn words(&self, words: &str) -> String {
        let mut shown = String::with_capacity(words.len());
        let mut at = 0;
        for part in &self.0 {
            shown.push_str(&words[at..part.start]);
            shown.push_str(&DOT.repeat(words[part.clone()].chars().count()));
            at = part.end;
        }
        shown.push_str(&words[at..]);
        shown
    }

    /// A place in the words as it is in what is shown for them.
    fn shown(&self, words: &str, at: usize) -> usize {
        let before = self.0.iter().take_while(|part| part.start < at);
        before.fold(at, |shown, part| {
            let end = part.end.min(at);
            shown + Self::dots(words, part.start..end) - (end - part.start)
        })
    }

    fn meant(&self, words: &str, shown: usize) -> usize {
        let (mut at, mut left) = (0, shown);
        for part in &self.0 {
            let plain = part.start - at;
            if left < plain {
                break;
            }
            left -= plain;
            let dots = Self::dots(words, part.clone());
            if left < dots {
                let mut signs = words[part.clone()].char_indices();
                let (sign, _) = signs.nth(left / DOT.len()).unwrap_or_default();
                return part.start + sign;
            }
            left -= dots;
            at = part.end;
        }
        // The words may be others than those laid out.
        let at = (at + left).min(words.len());
        let mut starts = (0..=at).rev();
        starts.find(|at| words.is_char_boundary(*at)).unwrap_or(0)
    }
}

impl Shared {
    fn dotted(&self) -> Dotted {
        let writing = self.writing.borrow();
        let words = writing.words();
        if self.secret {
            return Dotted(std::iter::once(0..words.len()).collect());
        }
        let Some(hides) = self.hides else {
            return Dotted::default();
        };
        let looks = self.looks.get();
        let now = (writing.words_moved, writing.caret_moved, looks);
        if let Some((then, dotted)) = &*self.hidden.borrow()
            && *then == now
        {
            return dotted.clone();
        }
        let mut parts = hides(words);
        if looks {
            let selected = writing.selected();
            let from = paragraph_around(words, selected.start).start;
            let to = paragraph_around(words, selected.end).end;
            parts.retain(|part| part.end < from || part.start > to);
        }
        let dotted = Dotted(parts);
        *self.hidden.borrow_mut() = Some((now, dotted.clone()));
        dotted
    }

    fn shown(&self, at: usize) -> usize {
        let dotted = self.dotted();
        dotted.shown(self.writing.borrow().words(), at)
    }

    fn meant(&self, caret: Caret) -> Caret {
        let dotted = self.dotted();
        let at = dotted.meant(self.writing.borrow().words(), caret.at);
        Caret { at, ..caret }
    }

    fn caret_at(&self, caret: Caret) -> Rect {
        let at = self.shown(caret.at);
        self.paragraphs.borrow().caret(Caret { at, ..caret })
    }

    fn nearest_in(&self, at: Point) -> Caret {
        let near = self.paragraphs.borrow().nearest(at);
        self.meant(near)
    }

    /// From points in the window to places in its words' layout.
    fn inside(&self, at: Point) -> Point {
        let placed = self.placed.get();
        at - placed.at.at() + placed.gone
    }
}

impl Typing for Shared {
    fn len(&self) -> usize {
        let writing = self.writing.borrow();
        writing.units(writing.words().len())
    }

    fn words(&self, range: Range<usize>) -> String {
        let writing = self.writing.borrow();
        let start = writing.bytes(range.start);
        let end = writing.bytes(range.end).max(start);
        writing.words()[start..end].to_owned()
    }

    fn selection(&self) -> Selection {
        self.writing.borrow().selection()
    }

    fn composing(&self) -> Option<Range<usize>> {
        let writing = self.writing.borrow();
        let range = writing.composing()?;
        Some(writing.units(range.start)..writing.units(range.end))
    }

    fn place(&self, range: Range<usize>) -> Rect {
        let (start, end) = {
            let writing = self.writing.borrow();
            (writing.bytes(range.start), writing.bytes(range.end))
        };
        let shown = self.shown(start)..self.shown(end.max(start));
        let paragraphs = self.paragraphs.borrow();
        let long = paragraphs.len();
        let first = paragraphs.caret(Caret::new(shown.start.min(long)));
        let washes = paragraphs.washes(shown.start.min(long)..shown.end.min(long), 0.0);
        let on_line = |it: &&Rect| (it.y - first.y).abs() < 1.0;
        let at = washes.iter().filter(on_line).fold(first, |at, it| {
            let x = at.x.min(it.x);
            rect(x, at.y, at.right().max(it.right()) - x, at.height)
        });
        let placed = self.placed.get();
        at.moved(placed.at.at() - placed.gone) * placed.scale
    }

    fn nearest(&self, at: Point) -> usize {
        let at = at * (1.0 / self.placed.get().scale.max(0.1));
        let caret = self.nearest_in(self.inside(at));
        self.writing.borrow().units(caret.at)
    }

    fn replace(&self, range: Option<Range<usize>>, with: &str) {
        self.looks.set(true);
        let with = cleaned(with, self.one_line);
        self.writing.borrow_mut().typed(range, with);
    }

    fn compose(&self, range: Option<Range<usize>>, with: &str, selected: Range<usize>) {
        self.looks.set(true);
        self.writing.borrow_mut().compose(range, with, selected);
    }

    fn recompose(&self, range: Range<usize>) {
        self.writing.borrow_mut().recompose(range);
    }

    fn finish(&self) {
        self.writing.borrow_mut().finish();
    }

    fn select(&self, selection: Selection) {
        self.writing.borrow_mut().select_units(selection);
    }
}

/// What a held button is doing.
#[derive(Clone, Debug, PartialEq)]
enum Drag {
    /// Selecting, a letter at a time or as much as was pressed on.
    Select(By, Range<usize>),
    /// Moving what is selected, once the pointer has gone some way.
    Carry(Point, Option<Caret>),
}

const BLINK: Duration = Duration::from_millis(530);
/// So many times the caret goes out and comes back, and then stays: a window
/// left alone with the keyboard in a field is a window at rest, which draws
/// nothing and lets go of what it draws in.
const BLINKS: u32 = 10;
/// How often the words move while a selection is dragged past an edge.
const STEP: Duration = Duration::from_millis(16);

pub struct FieldKept<A> {
    shared: Rc<Shared>,
    said: Said<A>,
    /// Its words stand for these spans.
    spans_of: Option<(u64, Look, Dotted)>,
    placeholder: Paragraphs,
    /// The size of each chip, in the order they were described.
    chips: Vec<Size>,
    line: f32,
    /// How far across Up and Down keep to.
    goal: Option<f32>,
    drag: Option<Drag>,
    /// Which words that is over, as they are counted.
    drags_over: u64,
    /// Where files or carried words would land.
    lands: Option<Caret>,
    pointer: Point,
    stands: Stands,
    /// The caret is brought into sight at the next layout.
    reveals: bool,
    seen: (u64, u64),
    still_since: Time,
    /// What the frame was last painted from.
    lit: bool,
}

/// The description as it was last given.
struct Said<A> {
    /// Tells the field's own words on the clipboard from another's.
    field: u64,
    typed: Rc<dyn Fn(Edit) -> A>,
    look: Look,
    placeholder: String,
    placeholder_set: Type,
    lines: (usize, usize),
    keys: Vec<(Key, Modifiers, Option<A>)>,
    takes: Option<Takes<A>>,
    styled: Option<fn(&str) -> Vec<Styled>>,
    chips: Vec<(u64, String)>,
    caret: Option<CaretAway<A>>,
    hugs: bool,
}

impl<A: Clone + 'static> Field<A> {
    fn said(&self) -> Said<A> {
        Said {
            field: self.key.0,
            typed: self.typed.clone(),
            look: self.look,
            placeholder: self.placeholder.clone(),
            placeholder_set: self.placeholder_set,
            lines: self.lines,
            keys: self.keys.clone(),
            takes: self.takes.clone(),
            styled: self.styled,
            chips: self.chips.clone(),
            caret: self.caret.clone(),
            hugs: self.hugs,
        }
    }
}

impl<A: Clone + 'static> Filling<A> for Field<A> {
    type Kept = FieldKept<A>;

    fn make(&self) -> FieldKept<A> {
        FieldKept {
            shared: Rc::new(Shared {
                writing: RefCell::new(Writing::new(self.given.clone())),
                paragraphs: RefCell::default(),
                placed: Cell::default(),
                one_line: self.lines.1 == 1,
                secret: self.secret,
                hides: self.hides,
                looks: Cell::new(false),
                hidden: RefCell::default(),
                place: Cell::new(0),
            }),
            said: self.said(),
            spans_of: None,
            placeholder: Paragraphs::default(),
            chips: Vec::new(),
            line: 0.0,
            goal: None,
            drag: None,
            drags_over: 0,
            lands: None,
            pointer: Point::default(),
            stands: Stands::default(),
            reveals: true,
            seen: (0, 0),
            still_since: Time::ZERO,
            lit: false,
        }
    }

    fn update(&self, kept: &mut FieldKept<A>) {
        kept.said = self.said();
        kept.spans_of = None;
        kept.shared.writing.borrow_mut().give(self.given.clone());
    }
}

impl<A: Clone + 'static> FieldKept<A> {
    /// Its words, with the dots that stand for some of them.
    fn words_shown(&self) -> String {
        let dotted = self.shared.dotted();
        dotted.words(self.shared.writing.borrow().words())
    }

    fn lines_for_ears(&self, id: Id, paragraphs: &Paragraphs, words: &str) -> Lines {
        let writing = self.shared.writing.borrow();
        let name = |at: usize| {
            let chip = writing.text().chip_at(at);
            let found = self.said.chips.iter().find(|it| Some(it.0) == chip);
            found.map_or(String::new(), |it| it.1.clone())
        };
        Lines::new(id, paragraphs, words, name)
    }

    /// A screen reader moves the caret, or writes.
    fn asked(&mut self, request: &accesskit::ActionRequest) {
        let words = self.words_shown();
        let asked = {
            let paragraphs = self.shared.paragraphs.borrow();
            let lines = self.lines_for_ears(Id(request.target_node.0), &paragraphs, &words);
            Asked::of(request, &lines)
        };
        let shared = &self.shared;
        match asked {
            Some(Asked::Select(from, to)) => {
                let [from, to] = [from, to].map(|at| shared.meant(Caret::new(at)).at);
                shared.writing.borrow_mut().select(from, to);
            }
            Some(Asked::Replace(with)) => shared.replace(None, &with),
            Some(Asked::ReplaceAll(with)) => shared.replace(Some(0..shared.len()), &with),
            None => {}
        }
    }

    fn spans(&self) -> Vec<Vec<Span>> {
        let look = self.said.look;
        let writing = self.shared.writing.borrow();
        if self.shared.secret || self.shared.hides.is_some() {
            let shown = self.words_shown();
            let lines = shown.split('\n');
            return lines
                .map(|line| vec![span(line.to_owned(), look.set, look.ink)])
                .collect();
        }
        let words = writing.words();
        let styled = self.said.styled.map_or(Vec::new(), |it| it(words));
        // Where one way of setting ends and the next starts, in order.
        let mut ways: Vec<Styled> = Vec::new();
        let mut at = 0;
        for (range, set, ink) in styled {
            let start = range.start.max(at);
            if start >= range.end {
                continue;
            }
            ways.push((at..start, look.set, look.ink));
            at = range.end;
            ways.push((start..range.end, set, ink));
        }
        ways.push((at..words.len(), look.set, look.ink));
        let mut paragraphs = vec![Vec::new()];
        let mut mark = 0;
        for (range, set, ink) in ways {
            let from = range.start;
            let words = &words[range];
            for (count, line) in words.split('\n').enumerate() {
                if count > 0 {
                    paragraphs.push(Vec::new());
                }
                let into = paragraphs.last_mut().expect("one was put in");
                for piece in line.split_inclusive(HOLE) {
                    let (said, chip) = match piece.strip_suffix(HOLE) {
                        Some(said) => (said, true),
                        None => (piece, false),
                    };
                    if !said.is_empty() {
                        into.push(span(said.to_owned(), set, ink));
                    }
                    if chip {
                        into.push(Span::hole(set, self.chip_size(mark)));
                        mark += 1;
                    }
                }
            }
            debug_assert!(from <= self.shared.writing.borrow().words().len());
        }
        for paragraph in &mut paragraphs {
            if paragraph.is_empty() {
                paragraph.push(span("", look.set, look.ink));
            }
        }
        paragraphs
    }

    /// How large the chip at the nth mark is.
    fn chip_size(&self, mark: usize) -> Size {
        let writing = self.shared.writing.borrow();
        let id = writing.text().chips.get(mark);
        let at = id.and_then(|id| self.said.chips.iter().position(|it| it.0 == *id));
        let known = at.and_then(|at| self.chips.get(at)).copied();
        // One brought back by undo has a drawing again once the app hears.
        known.unwrap_or(size(self.said.look.set.size, self.said.look.set.size))
    }

    fn level(&mut self, shop: &mut Shop, width: f32) {
        let look = self.said.look;
        self.line = shop.fonts.line_height(look.set);
        let words = self.shared.writing.borrow().words_moved;
        let mut paragraphs = self.shared.paragraphs.borrow_mut();
        let one_line = self.shared.one_line;
        let spans_of = Some((words, look, self.shared.dotted()));
        if self.spans_of != spans_of {
            drop(paragraphs);
            let spans = self.spans();
            paragraphs = self.shared.paragraphs.borrow_mut();
            paragraphs.level(&mut shop.fonts, spans, width, look.leading);
            self.spans_of = spans_of;
        }
        let fits = match one_line {
            // Room for the caret after the last letter.
            true => width.max(paragraphs.natural() + 2.0),
            false => width,
        };
        paragraphs.at_width(&mut shop.fonts, fits);
        let hint = span(
            self.said.placeholder.clone(),
            self.said.placeholder_set,
            look.placeholder,
        );
        let hint = vec![vec![hint]];
        self.placeholder.level(
            &mut shop.fonts,
            hint,
            if one_line { f32::MAX } else { width },
            look.leading,
        );
    }

    fn lines_tall(&self, lines: usize) -> f32 {
        lines as f32 * self.line + lines.saturating_sub(1) as f32 * self.said.look.leading
    }

    fn overflows(&self) -> bool {
        let paragraphs = self.shared.paragraphs.borrow().size();
        let at = self.shared.placed.get().at;
        paragraphs.height > at.height + 0.5
            || (self.shared.one_line && paragraphs.width > at.width + 0.5)
    }

    /// Keeps the words within what is scrolled over them.
    fn held_in(&self, gone: Point, at: Size) -> Point {
        let paragraphs = self.shared.paragraphs.borrow().size();
        let across = match self.shared.one_line {
            true => (paragraphs.width + 2.0 - at.width).max(0.0),
            false => 0.0,
        };
        let down = (paragraphs.height - at.height).max(0.0);
        point(gone.x.clamp(0.0, across), gone.y.clamp(0.0, down))
    }

    /// Where a way leads from the caret, and the column it keeps.
    fn lead(&self, way: Way, extends: bool) -> (Caret, Option<f32>) {
        let shared = &self.shared;
        let writing = shared.writing.borrow();
        let caret = writing.caret();
        let selected = writing.selected();
        let words = writing.words();
        let rtl = shared.paragraphs.borrow().is_rtl(shared.shown(caret.at));
        let on = |at: usize| (Caret::new(at), None);
        let shown = Caret {
            at: shared.shown(caret.at),
            ..caret
        };
        // Going to a side lets a selection go at that side of it.
        let side = |left: bool| {
            if !extends && !selected.is_empty() {
                let start = left != rtl;
                return if start { selected.start } else { selected.end };
            }
            usize::MAX
        };
        let vertical = |by: isize| {
            let paragraphs = shared.paragraphs.borrow();
            let from = match (extends || selected.is_empty(), by < 0) {
                (true, _) => shown,
                (false, true) => Caret::new(shared.shown(selected.start)),
                (false, false) => Caret::new(shared.shown(selected.end)),
            };
            let x = self.goal.unwrap_or_else(|| paragraphs.caret(from).x);
            let next = paragraphs.lines_on(from, by, x);
            drop(paragraphs);
            match next {
                Some(next) => (shared.meant(next), Some(x)),
                // Past the first line or the last is to its end.
                None if by < 0 => on(0),
                None => on(words.len()),
            }
        };
        let screen = || {
            let tall = shared.placed.get().at.height;
            ((tall / (self.line + self.said.look.leading)) as isize - 1).max(1)
        };
        match way {
            Way::Left | Way::Right => {
                let left = way == Way::Left;
                match side(left) {
                    usize::MAX => {
                        let paragraphs = shared.paragraphs.borrow();
                        let next = match left {
                            true => paragraphs.left(shown),
                            false => paragraphs.right(shown),
                        };
                        drop(paragraphs);
                        (shared.meant(next), None)
                    }
                    at => on(at),
                }
            }
            Way::Back => match side(!rtl) {
                usize::MAX => on(writing.before(caret.at)),
                at => on(at),
            },
            Way::On => match side(rtl) {
                usize::MAX => on(writing.after(caret.at)),
                at => on(at),
            },
            Way::WordLeft | Way::WordRight | Way::WordBack | Way::WordOn => {
                let on_way = match way {
                    Way::WordBack => false,
                    Way::WordOn => true,
                    _ => (way == Way::WordRight) != rtl,
                };
                on(match (on_way, self.stands.command) {
                    // A secret is one word: where its words end is said to
                    // nobody.
                    _ if shared.secret => {
                        if on_way {
                            words.len()
                        } else {
                            0
                        }
                    }
                    (true, true) => writing.word_end(caret.at),
                    (false, true) => writing.word_start(caret.at),
                    (true, false) => writing.next_start(caret.at),
                    (false, false) => writing.previous_start(caret.at),
                })
            }
            Way::Up => vertical(-1),
            Way::Down => vertical(1),
            Way::PageUp => vertical(-screen()),
            Way::PageDown => vertical(screen()),
            Way::LineStart | Way::LineEnd => {
                let ends = shared.paragraphs.borrow().line_ends(shown);
                let end = ends[usize::from(way == Way::LineEnd)];
                (shared.meant(end), None)
            }
            Way::ParagraphStart => on(writing.paragraph(caret.at).start),
            Way::ParagraphEnd => on(writing.paragraph(caret.at).end),
            Way::ParagraphUp => {
                let start = writing.paragraph(caret.at).start;
                let above = start.saturating_sub(1);
                on(match start == caret.at {
                    true => writing.paragraph(above).start,
                    false => start,
                })
            }
            Way::ParagraphDown => {
                let end = writing.paragraph(caret.at).end;
                let below = (end + 1).min(words.len());
                on(match end == caret.at {
                    true => writing.paragraph(below).end,
                    false => end,
                })
            }
            Way::Start => on(0),
            Way::End => on(words.len()),
        }
    }

    fn act(&mut self, does: Does, came: &mut Came<A>) {
        let shared = self.shared.clone();
        // An input method that let a key through has done with its word.
        shared.writing.borrow_mut().finish();
        let goal = match does {
            Does::Go(way) | Does::Extend(way) => {
                let extends = matches!(does, Does::Extend(_));
                let (to, goal) = self.lead(way, extends);
                shared.writing.borrow_mut().go(to, extends);
                goal
            }
            Does::Rub(way) => {
                let (to, _) = self.lead(way, true);
                let caret = shared.writing.borrow().caret().at;
                let range = caret.min(to.at)..caret.max(to.at);
                shared.writing.borrow_mut().rub_out(range);
                None
            }
            Does::Edit(edit) => {
                let more = self.edit(edit);
                came.actions.extend(more.actions);
                came.asks.extend(more.asks);
                None
            }
            Does::NewLine => {
                shared.writing.borrow_mut().typed(None, "\n".into());
                None
            }
            Does::OpenLine => {
                let mut writing = shared.writing.borrow_mut();
                let at = writing.selected().start;
                writing.typed(None, "\n".into());
                writing.go(Caret::new(at), false);
                None
            }
            Does::CutToEnd => {
                shared.writing.borrow_mut().cut_to_end();
                None
            }
            Does::PutLine => {
                shared.writing.borrow_mut().put_line();
                None
            }
            Does::Swap => {
                shared.writing.borrow_mut().swap();
                None
            }
        };
        self.goal = goal;
    }

    fn bound(&self, press: &KeyPress) -> Option<&Option<A>> {
        let keys = self.said.keys.iter();
        let found = keys
            .rev()
            .find(|it| (it.0, it.1) == (press.key, press.modifiers));
        found.map(|it| &it.2)
    }

    fn key(&mut self, press: &KeyPress, came: &mut Came<A>) {
        if let Some(action) = self.bound(press).cloned() {
            self.shared.writing.borrow_mut().finish();
            came.actions.extend(self.drain());
            let again = press.repeat && press.key == Key::Enter;
            came.actions.extend(action.filter(|_| !again));
            return;
        }
        let Some(does) = does(press, self.stands.command) else {
            return;
        };
        self.act(does, came);
    }

    fn around(&self, by: By, at: usize) -> Range<usize> {
        let writing = self.shared.writing.borrow();
        match by {
            By::Letter => at..at,
            By::Word if self.shared.secret => 0..writing.words().len(),
            By::Word => word_around(writing.words(), at),
            By::Paragraph => paragraph_around(writing.words(), at),
        }
    }

    /// Ends a drag whose words have changed under it, since what it holds is
    /// places in them.
    fn keep_drag(&mut self) {
        let moved = self.shared.writing.borrow().words_moved;
        if std::mem::replace(&mut self.drags_over, moved) != moved {
            (self.drag, self.lands) = (None, None);
        }
    }

    fn down(&mut self, press: &Press) {
        let shared = self.shared.clone();
        shared.writing.borrow_mut().finish();
        self.keep_drag();
        self.goal = None;
        let at = shared.inside(press.at);
        let near = shared.nearest_in(at);
        let selected = shared.writing.borrow().selected();
        let on_selected = !selected.is_empty()
            && shared
                .paragraphs
                .borrow()
                .washes(
                    shared.shown(selected.start)..shared.shown(selected.end),
                    0.0,
                )
                .iter()
                .any(|wash| wash.holds(at));
        if press.button == Button::Second {
            if !on_selected {
                let word = self.around(By::Word, near.at);
                let mut writing = shared.writing.borrow_mut();
                match self.stands.command {
                    true => writing.select(word.start, word.end),
                    false => writing.go(near, false),
                }
            }
            return;
        }
        if press.button != Button::Main {
            return;
        }
        let by = By::clicks(press.clicks);
        if by == By::Letter && on_selected && !press.modifiers.shift && !shared.secret {
            self.drag = Some(Drag::Carry(press.at, None));
            return;
        }
        let mut writing = shared.writing.borrow_mut();
        if by == By::Letter {
            writing.go(near, press.modifiers.shift);
            let from = writing.anchor();
            self.drag = Some(Drag::Select(by, from..from));
            return;
        }
        drop(writing);
        let around = self.around(by, near.at);
        shared.writing.borrow_mut().select(around.start, around.end);
        self.drag = Some(Drag::Select(by, around));
    }

    fn dragged(&mut self) {
        let shared = self.shared.clone();
        // Past an edge it is what shows there, as far as it has scrolled.
        let at = shared.placed.get().at;
        let within = |here: f32, from: f32, to: f32| here.clamp(from, (to - 1.0).max(from));
        let within = point(
            within(self.pointer.x, at.x, at.right()),
            within(self.pointer.y, at.y, at.bottom()),
        );
        let near = shared.nearest_in(shared.inside(within));
        match &mut self.drag {
            Some(Drag::Select(By::Letter, _)) => shared.writing.borrow_mut().go(near, true),
            Some(Drag::Select(by, first)) => {
                let (by, first) = (*by, first.clone());
                let here = self.around(by, near.at);
                let mut writing = shared.writing.borrow_mut();
                match here.start < first.start {
                    true => writing.select(first.end, here.start),
                    false => writing.select(first.start, here.end.max(first.end)),
                }
            }
            Some(Drag::Carry(from, to)) => {
                let gone = self.pointer - *from;
                if to.is_some() || gone.x.hypot(gone.y) > 4.0 {
                    *to = Some(near);
                    self.lands = Some(near);
                }
            }
            None => {}
        }
    }

    fn lifted(&mut self, press: &Press) {
        let shared = self.shared.clone();
        self.lands = None;
        if let Some(Drag::Carry(_, to)) = self.drag.take() {
            let near = shared.nearest_in(shared.inside(press.at));
            let mut writing = shared.writing.borrow_mut();
            match to {
                Some(to) => writing.carry(to.at),
                None => writing.go(near, false),
            }
        }
    }

    /// How often the caret changed since the last key.
    fn phase(&self, now: Time) -> u32 {
        (now.saturating_sub(self.still_since).as_millis() / BLINK.as_millis()) as u32
    }

    /// How far past its edges a selection is being dragged.
    fn pulled(&self) -> Point {
        if !matches!(self.drag, Some(Drag::Select(..))) || !self.overflows() {
            return Point::default();
        }
        let at = self.shared.placed.get().at;
        let past = |here: f32, from: f32, to: f32| (here - to).max(0.0) - (from - here).max(0.0);
        match self.shared.one_line {
            true => point(past(self.pointer.x, at.x, at.right()), 0.0),
            false => point(0.0, past(self.pointer.y, at.y, at.bottom())),
        }
    }

    /// Something from the clipboard, or dropped here.
    fn take(&mut self, clip: &Clip, came: &mut Came<A>) {
        let shared = self.shared.clone();
        shared.writing.borrow_mut().finish();
        if let Some(own) = clip.own.as_ref().and_then(|own| self.own(own)) {
            shared.writing.borrow_mut().put(own);
            return;
        }
        let over = {
            let writing = shared.writing.borrow();
            let selected = writing.selected();
            writing.units(selected.start)..writing.units(selected.end)
        };
        let taken = self.said.takes.as_ref();
        if let Some(action) = taken.and_then(|takes| takes(clip, over)) {
            came.actions.extend(self.drain());
            came.actions.push(action);
            return;
        }
        if let Some(words) = &clip.text {
            let words = cleaned(words, shared.one_line);
            if !words.is_empty() {
                shared.writing.borrow_mut().put(Text::plain(words));
            }
        }
    }

    /// What is selected, as another app gets it.
    fn copied(&self) -> Option<Ask> {
        let text = self.shared.writing.borrow().selected_text();
        if text.is_empty() || self.shared.secret {
            return None;
        }
        let name = |chip: u64| {
            let chips = self.said.chips.iter();
            let named = chips.clone().find(|it| it.0 == chip);
            named.map_or(String::new(), |it| it.1.clone())
        };
        let own = (!text.chips.is_empty()).then(|| text.to_clip(self.said.field));
        Some(Ask::Copy(Clip {
            text: Some(text.said(name)),
            own,
            ..Clip::default()
        }))
    }

    /// What this field copied or cut, to put in again: a chip that is still
    /// in it is not put there twice.
    fn own(&self, clip: &[u8]) -> Option<Text> {
        let text = Text::of_clip(clip, self.said.field)?;
        let writing = self.shared.writing.borrow();
        let over = writing.selected_text().chips;
        let here = writing.text().chips.iter().copied();
        let here: Vec<u64> = here.filter(|chip| !over.contains(chip)).collect();
        Some(text.without(&here))
    }

    fn menu(&self) -> Vec<Item<A>> {
        let writing = self.shared.writing.borrow();
        let picked = !writing.selected().is_empty() && !self.shared.secret;
        let all = !writing.words().is_empty();
        let item = |name: &str, edit, on| Item::Edit {
            name: name.to_owned(),
            edit,
            on,
            shortcut: None,
        };
        vec![
            item("Cut", window::Edit::Cut, picked),
            item("Copy", window::Edit::Copy, picked),
            item("Paste", window::Edit::Paste, true),
            Item::Line,
            item("Select All", window::Edit::SelectAll, all),
        ]
    }
}

impl<A: Clone + 'static> Kept<A> for FieldKept<A> {
    fn widths(&mut self, shop: &mut Shop) -> (f32, f32) {
        if self.said.hugs {
            self.level(shop, 0.0);
            let words = self.shared.paragraphs.borrow().natural();
            let words = match self.shared.writing.borrow().words().is_empty() {
                true => words.max(self.placeholder.natural()),
                false => words,
            };
            // And the caret after the last letter.
            return (40.0, words + 2.0);
        }
        // As wide as it is given room for.
        (40.0, 240.0)
    }

    fn kids(&mut self, sizes: &[Size]) {
        if self.chips != sizes {
            self.chips = sizes.to_vec();
            self.spans_of = None;
        }
    }

    fn height(&mut self, shop: &mut Shop, width: f32) -> f32 {
        self.level(shop, width);
        let (least, most) = self.said.lines;
        let words = self.shared.paragraphs.borrow().size().height;
        let words = match self.shared.writing.borrow().words().is_empty() {
            true => words.max(self.placeholder.size().height),
            false => words,
        };
        words
            .clamp(self.lines_tall(least), self.lines_tall(most))
            .ceil()
    }

    fn places(&mut self, _: &mut Shop, _: Size) -> Vec<Rect> {
        let gone = self.shared.placed.get().gone;
        let writing = self.shared.writing.borrow();
        let paragraphs = self.shared.paragraphs.borrow();
        let holes: Vec<Rect> = paragraphs.holes().collect();
        let chips = self.said.chips.iter().map(|(id, _)| {
            let mark = writing.text().chips.iter().position(|it| it == id);
            let hole = mark.and_then(|mark| holes.get(mark)).copied();
            hole.map_or(Rect::default(), |it| it.moved(point(0.0, 0.0) - gone))
        });
        chips.collect()
    }

    fn settle(&mut self, shop: &mut Shop, at: Rect, stands: &Stands) -> bool {
        self.keep_drag();
        self.level(shop, at.width);
        let was = self.stands;
        self.stands = *stands;
        let mut gone = self.shared.placed.get().gone;
        let pulled = self.pulled();
        let elapsed = stands.now.saturating_sub(was.now).as_secs_f32().min(0.1);
        if pulled != Point::default() {
            gone = gone + pulled * (elapsed * 12.0);
        }
        let now = {
            let writing = self.shared.writing.borrow();
            (writing.words_moved, writing.caret_moved)
        };
        if self.seen != now || was.focused != stands.focused {
            self.reveals |= self.seen != now && self.drag.is_none();
            self.seen = now;
            self.still_since = stands.now;
        }
        gone = self.held_in(gone, at.size());
        let caret = self.shared.writing.borrow().caret();
        let caret = self.shared.caret_at(caret);
        if std::mem::take(&mut self.reveals) {
            let show = |gone: f32, from: f32, to: f32, room: f32| gone.max(to - room).min(from);
            gone.y = show(gone.y, caret.y, caret.bottom(), at.height);
            if self.shared.one_line {
                gone.x = show(gone.x, caret.x, caret.x + 2.0, at.width);
            }
            gone = self.held_in(gone, at.size());
        }
        let placed = Placed {
            at,
            scale: stands.scale,
            gone,
            caret,
        };
        let moved = self.shared.placed.replace(placed) != placed;
        if moved {
            self.shared.place.set(self.shared.place.get() + 1);
        }
        if pulled != Point::default() {
            self.dragged();
        }
        let phase = self.phase(stands.now);
        let lit = phase >= 2 * BLINKS || phase.is_multiple_of(2);
        let lit = stands.focused && stands.active && lit;
        let changed = std::mem::replace(&mut self.lit, lit) != lit;
        moved || changed || (was.focused, was.active) != (stands.focused, stands.active)
    }

    fn paint(&mut self, _: &mut Shop, at: Rect, brush: &mut Brush) {
        let look = self.said.look;
        let shared = &self.shared;
        let writing = shared.writing.borrow();
        let paragraphs = shared.paragraphs.borrow();
        let placed = shared.placed.get();
        let from = at.at() - placed.gone;
        let outer = brush.within(rect(at.x - 1.0, at.y, at.width + 2.0, at.height));
        let selected = writing.selected();
        let dotted = shared.dotted();
        let shown = |range: Range<usize>| {
            let at = |at: usize| dotted.shown(writing.words(), at);
            at(range.start)..at(range.end)
        };
        let composing = writing.composing();
        let sliver = look.set.size * 0.3;
        if composing.is_none() {
            for it in meeting(paragraphs.washes(shown(selected.clone()), sliver)) {
                brush.fill(it.moved(from), [0.0; 4], self.stands.wash);
            }
        }
        if writing.words().is_empty() {
            // One set larger or smaller than what is written stands in the
            // middle of the line that is for writing.
            let tall = self.placeholder.size().height;
            let over = match shared.one_line {
                true => (at.height - tall) / 2.0,
                false => 0.0,
            };
            let from = point(at.x, at.y + over);
            self.placeholder
                .paint(brush, from, 0.0..tall.max(at.height), None);
        }
        let shows = placed.gone.y..placed.gone.y + at.height;
        paragraphs.paint(brush, from, shows, None);
        if let Some(composing) = composing {
            let mut line = |range: Range<usize>, tall: f32| {
                for it in paragraphs.washes(shown(range), 0.0) {
                    let it = it.moved(from);
                    let it = rect(it.x, it.bottom() - tall, it.width - 1.0, tall);
                    brush.fill(it, [0.0; 4], look.ink);
                }
            };
            line(composing, 1.0);
            line(selected.clone(), 2.0);
        }
        let mut stand = |caret: Caret, ink: Shade| {
            let at_word = Caret {
                at: shown(caret.at..caret.at).start,
                ..caret
            };
            let caret = paragraphs.caret(at_word).moved(from);
            let x = caret.x.min(at.right() - 1.0).max(at.x - 1.0);
            brush.fill(rect(x, caret.y, 2.0, caret.height), [1.0; 4], ink);
        };
        if self.lit && selected.is_empty() && self.lands.is_none() {
            stand(writing.caret(), look.caret);
        }
        if let Some(lands) = self.lands {
            stand(lands, look.caret);
        }
        brush.clip = outer;
    }

    fn input(&mut self, input: &Input, _: Rect, _: Time) -> Came<A> {
        let mut came = Came::default();
        if matches!(input, Input::Down(_) | Input::Key(_) | Input::Access(_)) {
            self.shared.looks.set(true);
        }
        self.keep_drag();
        match input {
            Input::Down(press) => {
                self.pointer = press.at;
                self.down(press);
                if press.button == Button::Second {
                    came.menu = Some((self.menu(), press.at));
                }
            }
            Input::Moved(at) => {
                self.pointer = *at;
                self.dragged();
            }
            Input::Up(press) if press.button == Button::Main => self.lifted(press),
            Input::Scroll(scroll) => {
                let mut placed = self.shared.placed.get();
                placed.gone = placed.gone - scroll.by;
                self.shared.placed.set(placed);
            }
            Input::Key(press) if press.key == Key::Menu => {
                let selected = self.shared.selection();
                let range = selected.from.min(selected.to)..selected.from.max(selected.to);
                // In pixels, as an input method is told it.
                let at = self.shared.place(range);
                let scale = self.shared.placed.get().scale;
                let corner = point(at.x, at.bottom()) * (1.0 / scale);
                came.menu = Some((self.menu(), corner));
            }
            Input::Key(press) => self.key(press, &mut came),
            Input::Drag(window::Drag::Over { at, .. }) => {
                self.lands = Some(self.shared.nearest_in(self.shared.inside(*at)));
            }
            Input::Drag(window::Drag::Left) => self.lands = None,
            Input::Drag(window::Drag::Dropped { at, clip }) => {
                self.lands = None;
                let near = self.shared.nearest_in(self.shared.inside(*at));
                self.shared.writing.borrow_mut().go(near, false);
                self.take(clip, &mut came);
            }
            Input::Pasted(clip) => self.take(clip, &mut came),
            Input::Access(request) => self.asked(request),
            _ => {}
        }
        came.actions.extend(self.drain());
        came
    }

    fn edit(&mut self, edit: window::Edit) -> Came<A> {
        let mut came = Came::default();
        let shared = self.shared.clone();
        shared.writing.borrow_mut().finish();
        self.goal = None;
        match edit {
            window::Edit::Undo => shared.writing.borrow_mut().undo(),
            window::Edit::Redo => shared.writing.borrow_mut().redo(),
            window::Edit::Copy => came.asks.extend(self.copied()),
            window::Edit::Cut => {
                if let Some(copied) = self.copied() {
                    came.asks.push(copied);
                    shared.writing.borrow_mut().rub_out(0..0);
                }
            }
            window::Edit::Paste => came.asks.push(Ask::Paste),
            window::Edit::Delete => shared.writing.borrow_mut().rub_out(0..0),
            window::Edit::Reveal => self.reveals = true,
            window::Edit::SelectAll => {
                self.shared.looks.set(true);
                let mut writing = shared.writing.borrow_mut();
                let end = writing.words().len();
                writing.select(0, end);
            }
        }
        came.actions.extend(self.drain());
        came
    }

    fn drain(&mut self) -> Vec<A> {
        let mut writing = self.shared.writing.borrow_mut();
        let edits = writing.take_edits().into_iter();
        let mut said: Vec<A> = edits.map(|edit| (self.said.typed)(edit)).collect();
        let end = writing.words().len();
        let away = (writing.anchor(), writing.caret().at) != (end, end);
        if let Some((told, says)) = &mut self.said.caret
            && *told != away
        {
            *told = away;
            said.push(says(away));
        }
        said
    }

    fn leave(&mut self) {
        self.shared.looks.set(false);
        self.shared.writing.borrow_mut().finish();
        (self.drag, self.lands) = (None, None);
    }

    /// All of one line, for the first letter to take its place: a search is
    /// begun again, a name given anew.
    fn brought(&mut self) {
        if self.shared.one_line {
            let mut writing = self.shared.writing.borrow_mut();
            let end = writing.words().len();
            writing.select(0, end);
        }
    }

    fn takes_drops(&self) -> bool {
        true
    }

    fn takes_keys(&self) -> bool {
        true
    }

    fn takes_key(&self, press: &KeyPress) -> bool {
        if self.bound(press).is_some() || press.key == Key::Menu {
            return true;
        }
        let one_line = self.shared.one_line;
        match does(press, self.stands.command) {
            None => false,
            Some(Does::NewLine | Does::OpenLine) => !one_line,
            // What is around it scrolls where there is nothing to scroll in
            // it.
            Some(Does::Go(Way::PageUp | Way::PageDown)) => self.overflows(),
            Some(Does::Go(way @ (Way::Start | Way::End))) => {
                let writing = self.shared.writing.borrow();
                let end = if way == Way::Start {
                    0
                } else {
                    writing.words().len()
                };
                one_line || (writing.caret().at, writing.anchor()) != (end, end)
            }
            Some(_) => true,
        }
    }

    fn takes_scroll(&self, by: Point) -> bool {
        self.overflows() && (by.x.abs() > by.y.abs()) == self.shared.one_line
    }

    fn typing(&self) -> Option<Rc<dyn Typing>> {
        Some(self.shared.clone())
    }

    fn now(&self) -> (u64, u64) {
        let writing = self.shared.writing.borrow();
        (
            writing.words_moved,
            self.shared.place.get() + writing.caret_moved,
        )
    }

    fn wakes(&self, now: Time) -> Option<Time> {
        if self.pulled() != Point::default() {
            return Some(now + STEP);
        }
        if !(self.stands.focused && self.stands.active) {
            return None;
        }
        let next = self.phase(now) + 1;
        (next <= 2 * BLINKS).then(|| self.still_since + BLINK * next)
    }

    fn role(&self) -> Role {
        match (self.shared.secret, self.shared.one_line) {
            (true, _) => Role::PasswordInput,
            (_, true) => Role::TextInput,
            _ => Role::MultilineTextInput,
        }
    }

    fn lines_told(&self, id: Id, field: &mut accesskit::Node) -> Vec<Told> {
        let shared = &self.shared;
        if !self.said.placeholder.is_empty() {
            field.set_placeholder(&*self.said.placeholder);
        }
        let (anchor, caret) = {
            let writing = shared.writing.borrow();
            (writing.anchor(), writing.caret())
        };
        let ends = [Caret::new(anchor), caret];
        let ends = ends.map(|caret| Caret {
            at: shared.shown(caret.at),
            ..caret
        });
        let placed = shared.placed.get();
        let from = placed.at.at() - placed.gone;
        let words = self.words_shown();
        let paragraphs = shared.paragraphs.borrow();
        self.lines_for_ears(id, &paragraphs, &words).tell(
            field,
            &paragraphs,
            &words,
            ends,
            from,
            placed.scale,
        )
    }

    fn said(&self) -> String {
        self.words_shown().replace(HOLE, "")
    }
}

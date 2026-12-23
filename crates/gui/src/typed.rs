//! What is typed where there is no text to type it into, as in a terminal: an
//! input method sees only what it has not finished, and what it has goes to
//! the app.

use std::cell::{Cell, RefCell};
use std::ops::Range;

use crate::edit::{Given, Writing};
use crate::geom::{Point, Rect};
use crate::window::{Selection, Typing};

#[derive(Default)]
pub struct Typed {
    writing: RefCell<Writing>,
    /// How much of it was taken, in bytes.
    taken: Cell<usize>,
    /// Where the input method puts its own window, in pixels.
    place: Cell<Rect>,
    /// Moves with that.
    moved: Cell<u64>,
}

impl Typed {
    pub fn composing(&self) -> String {
        let writing = self.writing.borrow();
        let range = writing.composing();
        range.map_or(String::new(), |range| writing.words()[range].to_owned())
    }

    /// Up to where it is finished, in bytes.
    fn done(writing: &Writing) -> usize {
        let composing = writing.composing();
        composing.map_or(writing.words().len(), |it| it.start)
    }

    /// Whether [`Self::take`] would find anything.
    pub fn waits(&self) -> bool {
        Self::done(&self.writing.borrow()) > self.taken.get()
    }

    /// What was finished since it was last asked.
    pub fn take(&self) -> String {
        let mut writing = self.writing.borrow_mut();
        let end = Self::done(&writing);
        let from = self.taken.replace(end).min(end);
        let said = writing.words()[from..end].to_owned();
        if writing.composing().is_none() && !writing.words().is_empty() {
            let moved = writing.words_moved;
            *writing = Writing::new(Given::default());
            writing.words_moved = moved + 1;
            self.taken.set(0);
        }
        said
    }

    pub fn stands(&self, place: Rect) {
        if self.place.replace(place) != place {
            self.moved.set(self.moved.get() + 1);
        }
    }

    /// As [`crate::el::Kept::now`].
    pub fn now(&self) -> (u64, u64) {
        (self.writing.borrow().words_moved, self.moved.get())
    }
}

impl Typing for Typed {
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

    fn place(&self, _: Range<usize>) -> Rect {
        self.place.get()
    }

    fn nearest(&self, _: Point) -> usize {
        0
    }

    fn replace(&self, range: Option<Range<usize>>, with: &str) {
        self.writing.borrow_mut().typed(range, with.to_owned());
    }

    fn compose(&self, range: Option<Range<usize>>, with: &str, selected: Range<usize>) {
        self.writing.borrow_mut().compose(range, with, selected);
    }

    fn recompose(&self, _: Range<usize>) {}

    fn finish(&self) {
        self.writing.borrow_mut().finish();
    }

    fn select(&self, _: Selection) {}

    fn raw(&self) -> bool {
        true
    }
}

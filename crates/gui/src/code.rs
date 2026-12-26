//! Code, a command's output, a whole file: plain lines in one face, in
//! colours, as many as there are.
//!
//! Every line is as tall as the next, so where each one stands is known
//! without setting it: only those near what shows are. A file of twenty
//! thousand lines costs what is on screen.

use std::borrow::Cow;
use std::collections::HashMap;
use std::hash::Hash;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use crate::brush::Brush;
use crate::color::Shade;
use crate::edit::{paragraph_around, word_around};
use crate::el::{Came, El, Filling, Kept, Stands, slot};
use crate::geom::{Point, Rect, point, rect};
use crate::layout::Shop;
use crate::pick::{By, Reads};
use crate::sideways::Aside;
use crate::text::{Fonts, Lines, Paragraph, Shaped, Type, span};
use crate::window::{Input, Time};

/// Stretches of the text in a colour of their own, in bytes, in order.
pub type Inks = Arc<Vec<(Range<usize>, Shade)>>;

/// Lines as a screen describes them. See [`code`].
#[derive(Clone)]
pub struct Code {
    text: Arc<str>,
    inks: Inks,
    marks: Inks,
    set: Type,
    ink: Shade,
    leading: f32,
    wraps: bool,
    numbers: Option<(usize, Shade)>,
    fades: Option<Shade>,
    after: f32,
}

/// Lines that keep to one line each, and scroll sideways where they are too
/// long. How far they are scrolled is kept by the key.
pub fn code(text: impl Into<Arc<str>>, set: Type, ink: Shade) -> Code {
    Code {
        text: text.into(),
        inks: Arc::default(),
        marks: Arc::default(),
        set,
        ink,
        leading: 0.0,
        wraps: false,
        numbers: None,
        fades: None,
        after: 0.0,
    }
}

impl Code {
    pub fn inked(mut self, inks: Inks) -> Self {
        self.inks = inks;
        self
    }

    /// Stretches with a shade behind them.
    pub fn marked(mut self, marks: Inks) -> Self {
        self.marks = marks;
        self
    }

    pub fn leading(mut self, leading: f32) -> Self {
        self.leading = leading;
        self
    }

    /// Long lines go on under themselves, as far in as they start.
    pub fn wraps(mut self) -> Self {
        self.wraps = true;
        self
    }

    /// Numbers its lines from this one, in this colour. They are not part of
    /// the text.
    pub fn numbered(mut self, first: usize, ink: Shade) -> Self {
        self.numbers = Some((first, ink));
        self
    }

    /// Lines that go on past its end fade into this, which is behind them.
    pub fn fades(mut self, into: Shade) -> Self {
        self.fades = Some(into);
        self
    }

    /// Room after its longest line, which is seen once it is scrolled there.
    pub fn after(mut self, room: f32) -> Self {
        self.after = room;
        self
    }

    /// How far it is scrolled sideways is kept by its key.
    #[track_caller]
    pub fn el<A: 'static>(self, key: impl Hash) -> El<A> {
        slot(key, self)
    }
}

/// Over how many points a line that goes on fades.
const FADES: usize = 32;

/// How many letters a tab reaches to the next of.
const TAB: usize = 4;

/// One line, set.
struct Set {
    shaped: Shaped,
    lines: Rc<Lines>,
    /// Each tab, where it is in the line and in what is drawn for it, and as
    /// how many spaces.
    tabs: Vec<(usize, usize, usize)>,
}

impl Set {
    fn shown(&self, at: usize) -> usize {
        let before = self.tabs.iter().take_while(|tab| tab.0 < at);
        let long = self.lines_long();
        (at + before.map(|tab| tab.2 - 1).sum::<usize>()).min(long)
    }

    fn lines_long(&self) -> usize {
        let spans = self.shaped.said().spans.iter();
        spans.map(|span| span.words.len()).sum()
    }

    fn meant(&self, shown: usize) -> usize {
        let mut wider = 0;
        for &(at, drawn, spaces) in &self.tabs {
            if shown <= drawn {
                break;
            }
            if shown < drawn + spaces {
                return at + usize::from(shown - drawn > spaces / 2);
            }
            wider += spaces - 1;
        }
        shown - wider
    }
}

pub struct CodeKept {
    said: Code,
    /// Where each line starts.
    starts: Vec<usize>,
    /// How many rows are above each line, and above the end; none where each
    /// line is one.
    above: Vec<usize>,
    set: HashMap<usize, Set>,
    /// What the rows were counted at, and how many letters a row has.
    width: f32,
    /// The width of one letter, and how far down each row is from the last.
    letter: f32,
    row: f32,
    /// The longest line, where they do not wrap.
    longest: Option<f32>,
    aside: Aside,
}

fn starts_of(text: &str, from: usize) -> impl Iterator<Item = usize> + '_ {
    let breaks = text[from..].match_indices('\n');
    breaks.map(move |(at, _)| from + at + 1)
}

/// A line's words as they are drawn: a tab reaches to the next stop, and
/// another control sign is a space.
fn spaced(words: &str) -> Cow<'_, str> {
    if !words.contains(char::is_control) {
        return Cow::Borrowed(words);
    }
    let mut shown = String::with_capacity(words.len() + 4 * TAB);
    let mut column = 0;
    for sign in words.chars() {
        let spaces = match sign {
            '\t' => TAB - column % TAB,
            sign if sign.is_control() => 1,
            sign => {
                shown.push(sign);
                column += 1;
                continue;
            }
        };
        shown.extend(std::iter::repeat_n(' ', spaces));
        column += spaces;
    }
    Cow::Owned(shown)
}

/// How long each row of a line is, of letters as wide as each other, with
/// room for so many in the first and in each after it. A row ends after a
/// space or a sign that joins what is around it, where there is one, and
/// spaces go past its end.
fn rows(words: &str, first: usize, next: usize) -> Vec<usize> {
    let words = words.as_bytes();
    let blank = |sign: &u8| *sign == b' ';
    let mut rows = Vec::new();
    let (mut rest, mut room) = (words, first);
    while rest.len() > room {
        let start = rest.iter().take_while(|it| blank(it)).count();
        let start = start.min(room);
        let ends = |at: &usize| match rest[*at] {
            b' ' => true,
            b'/' | b'(' | b'[' | b'{' | b',' | b';' | b':' | b'.' | b'-' | b'=' | b'|' => {
                *at < room && (rest[at + 1].is_ascii_alphanumeric() || rest[at + 1] == b'"')
            }
            _ => false,
        };
        let end = (start..=room).rev().find(ends).map_or(room, |at| at + 1);
        let end = end + rest[end..].iter().take_while(|it| blank(it)).count();
        rows.push(end);
        (rest, room) = (&rest[end..], next);
    }
    if !rest.is_empty() || rows.is_empty() {
        rows.push(rest.len());
    }
    rows
}

impl<A: 'static> Filling<A> for Code {
    type Kept = CodeKept;

    fn make(&self) -> CodeKept {
        let starts = [0].into_iter().chain(starts_of(&self.text, 0));
        CodeKept {
            said: self.clone(),
            starts: starts.collect(),
            above: Vec::new(),
            set: HashMap::new(),
            width: -1.0,
            letter: 0.0,
            row: 0.0,
            longest: None,
            aside: Aside::default(),
        }
    }

    fn update(&self, kept: &mut CodeKept) {
        let was = std::mem::replace(&mut kept.said, self.clone());
        let same = Arc::ptr_eq(&was.text, &self.text) || was.text == self.text;
        let set_so = |code: &Code| {
            let numbered = code.numbers.is_some();
            (code.set, code.leading, code.wraps, numbered, code.after)
        };
        if set_so(&was) != set_so(self) {
            *kept = Filling::<A>::make(self);
            return;
        }
        if !same {
            if self.text.starts_with(&*was.text) {
                // More of the same: the last line may have grown, and those
                // above it stand.
                let last = kept.starts.len() - 1;
                let from = kept.starts[last];
                kept.starts.extend(starts_of(&self.text, from));
                kept.above.truncate(last + 1);
                kept.set.remove(&last);
            } else {
                *kept = CodeKept {
                    aside: kept.aside.clone(),
                    ..Filling::<A>::make(self)
                };
            }
            kept.longest = None;
            kept.width = -1.0;
        }
        let inks = Arc::ptr_eq(&was.inks, &self.inks) || was.inks == self.inks;
        if !inks || was.ink != self.ink {
            kept.set.clear();
        }
    }
}

impl CodeKept {
    fn line(&self, line: usize) -> Range<usize> {
        let end = self.starts.get(line + 1).map(|next| next - 1);
        self.starts[line]..end.unwrap_or(self.said.text.len())
    }

    /// The line a place in the text is on.
    fn line_of(&self, at: usize) -> usize {
        self.starts.partition_point(|start| *start <= at) - 1
    }

    fn rows_above(&self, line: usize) -> usize {
        self.above.get(line).copied().unwrap_or(line)
    }

    fn top(&self, line: usize) -> f32 {
        self.rows_above(line) as f32 * self.row
    }

    /// The line that far down.
    fn line_at(&self, y: f32) -> usize {
        let row = (y / self.row.max(1.0)).max(0.0) as usize;
        let line = match self.above.is_empty() {
            true => row,
            false => self.above.partition_point(|above| *above <= row) - 1,
        };
        line.min(self.starts.len() - 1)
    }

    /// The room the numbers take.
    fn gutter(&self) -> f32 {
        let Some((first, _)) = self.said.numbers else {
            return 0.0;
        };
        let digits = (first + self.starts.len() - 1).to_string().len();
        ((digits.max(2) + 2) as f32 * self.letter).ceil()
    }

    fn measure(&mut self, fonts: &mut Fonts) {
        if self.row == 0.0 {
            // Whole, so that every line of a file is as far below the last.
            self.row = (fonts.line_height(self.said.set) + self.said.leading).round();
            let letter = Paragraph::of(vec![span("0".repeat(20), self.said.set, self.said.ink)]);
            self.letter = fonts.shape(letter).natural / 20.0;
        }
    }

    /// How long the rows of a line are, where that needs no setting. A file
    /// has too many lines to set each only to know how tall it is.
    fn plain_rows(&self, line: usize) -> Option<Vec<usize>> {
        let words = &self.said.text[self.line(line)];
        let room = self.width - self.gutter();
        let fits = |room: f32| ((room + 0.01) / self.letter).max(1.0) as usize;
        if words.is_ascii() {
            let hang = self.hang(words);
            return Some(rows(&spaced(words), fits(room), fits(room - hang)));
        }
        let wide = words.chars().map(|sign| match sign {
            ' '..='~' => Some(1),
            // Chinese, Japanese and Korean: as wide as they are tall, which
            // is less than two letters.
            '\u{3000}'..='\u{9fff}' | '\u{ac00}'..='\u{d7a3}' | '\u{ff01}'..='\u{ff60}' => Some(2),
            _ => None,
        });
        let wide = wide.sum::<Option<usize>>()?;
        (wide <= fits(room)).then(|| vec![words.chars().count()])
    }

    /// How far in the rows that go on from a line's first start: further than
    /// its own words, so that they are not taken for lines of their own.
    fn hang(&self, words: &str) -> f32 {
        let blank = words.len() - words.trim_start_matches([' ', '\t']).len();
        let blank = spaced(&words[..blank]).len() + 2;
        let room = self.width - self.gutter();
        (blank as f32 * self.letter).min(room / 2.0)
    }

    /// Counts the rows above each line at a width.
    fn count(&mut self, fonts: &mut Fonts, width: f32) {
        self.measure(fonts);
        if !self.said.wraps || self.width == width {
            return;
        }
        if self.width >= 0.0 {
            self.above.clear();
            self.set.clear();
        }
        self.width = width;
        let from = self.above.len().saturating_sub(1);
        if self.above.is_empty() {
            self.above.push(0);
        }
        for line in from..self.starts.len() {
            let rows = match self.plain_rows(line) {
                Some(rows) => rows.len(),
                None => {
                    let rows = self.set_line(fonts, line).lines.lines.len();
                    // Kept only near what shows.
                    self.set.remove(&line);
                    rows
                }
            };
            self.above.push(self.above[line] + rows);
        }
    }

    fn natural(&mut self, fonts: &mut Fonts) -> f32 {
        self.measure(fonts);
        if let Some(longest) = self.longest {
            return longest;
        }
        let mut longest = 0.0_f32;
        for line in 0..self.starts.len() {
            let words = &self.said.text[self.line(line)];
            let wide = match words.is_ascii() {
                true => spaced(words).len() as f32 * self.letter,
                false => {
                    let wide = self.set_line(fonts, line).shaped.natural;
                    self.set.remove(&line);
                    wide
                }
            };
            longest = longest.max(wide);
        }
        *self.longest.insert(longest.ceil() + self.said.after)
    }

    fn set_line(&mut self, fonts: &mut Fonts, line: usize) -> &Set {
        if !self.set.contains_key(&line) {
            let set = self.make(fonts, line);
            self.set.insert(line, set);
        }
        &self.set[&line]
    }

    fn make(&self, fonts: &mut Fonts, line: usize) -> Set {
        let range = self.line(line);
        let words = &self.said.text[range.clone()];
        let mut spans = Vec::new();
        let mut tabs = Vec::new();
        let (mut drawn, mut column) = (0, 0);
        let mut put = |piece: Range<usize>, ink: Shade| {
            let mut shown = String::with_capacity(piece.len());
            for (at, sign) in words[piece.clone()].char_indices() {
                match sign {
                    '\t' => {
                        let spaces = TAB - column % TAB;
                        tabs.push((piece.start + at, drawn + shown.len(), spaces));
                        shown.extend(std::iter::repeat_n(' ', spaces));
                        column += spaces;
                    }
                    // A break of two signs, or an escape: nothing to see,
                    // and the place is kept.
                    sign if sign.is_control() => {
                        shown.push(' ');
                        column += 1;
                    }
                    sign => {
                        shown.push(sign);
                        column += 1;
                    }
                }
            }
            drawn += shown.len();
            if !shown.is_empty() {
                spans.push(span(shown, self.said.set, ink));
            }
        };
        let mut at = 0;
        let first = self
            .said
            .inks
            .partition_point(|ink| ink.0.end <= range.start);
        for (inked, ink) in &self.said.inks[first..] {
            if inked.start >= range.end {
                break;
            }
            let from = inked.start.max(range.start) - range.start;
            let to = inked.end.min(range.end) - range.start;
            put(at..from.max(at), self.said.ink);
            put(from.max(at)..to.max(at), *ink);
            at = to.max(at);
        }
        put(at..words.len(), self.said.ink);
        if spans.is_empty() {
            spans.push(span("", self.said.set, self.said.ink));
        }
        let mut shaped = fonts.shape(Paragraph {
            leading: self.said.leading,
            ..Paragraph::of(spans)
        });
        let lines = if self.said.wraps {
            shaped.hang(self.hang(words));
            let room = self.width - self.gutter();
            match self.plain_rows(line) {
                Some(rows) => fonts.rows(&mut shaped, &rows),
                None => fonts.lines(&mut shaped, room.max(self.letter)),
            }
        } else {
            let natural = shaped.natural;
            fonts.lines(&mut shaped, natural)
        };
        let lines = Rc::new(lines);
        Set {
            shaped,
            lines,
            tabs,
        }
    }

    /// Where a line's words start, from the top left of all.
    fn from(&self, line: usize) -> Point {
        point(self.gutter() - self.aside.0.borrow().gone(), self.top(line))
    }
}

impl Reads for CodeKept {
    fn long(&self) -> usize {
        self.said.text.len()
    }

    fn said(&self, words: Range<usize>) -> String {
        self.said.text[words].to_owned()
    }

    fn nearest(&mut self, fonts: &mut Fonts, at: Point) -> usize {
        let line = self.line_at(at.y);
        let from = self.from(line);
        let start = self.starts[line];
        let set = self.set_line(fonts, line);
        let near = set.shaped.nearest(at - from);
        start + set.meant(near.at)
    }

    fn line_below(&mut self, fonts: &mut Fonts, y: f32) -> Option<(usize, f32)> {
        let line = self.line_at(y);
        let top = self.top(line);
        let start = self.starts[line];
        let set = self.set_line(fonts, line);
        let lines = set.lines.clone();
        let row = lines.lines.iter().find(|row| top + row.bottom > y)?;
        Some((start + set.meant(row.words.start), top + row.baseline))
    }

    fn letters_at(&mut self, fonts: &mut Fonts, at: usize) -> Option<f32> {
        let line = self.line_of(at.min(self.said.text.len()));
        let (top, start) = (self.top(line), self.starts[line]);
        let set = self.set_line(fonts, line);
        let shown = set.shown(at.min(start + set.meant(set.lines_long())) - start);
        let mut rows = set.lines.lines.iter().rev();
        let row = rows.find(|row| row.words.start <= shown)?;
        Some(top + row.baseline)
    }

    fn around(&self, at: usize, by: By) -> Range<usize> {
        let at = self.said.text.floor_char_boundary(at);
        let line = self.line(self.line_of(at));
        let (start, end) = (line.start, (line.end + 1).min(self.said.text.len()));
        let words = &self.said.text[start..end];
        let around = match by {
            By::Letter => at - start..at - start,
            By::Word => word_around(words, at - start),
            By::Paragraph => paragraph_around(words, at - start),
        };
        start + around.start..start + around.end
    }

    fn washes(&mut self, fonts: &mut Fonts, words: Range<usize>, shows: Range<f32>) -> Vec<Rect> {
        let mut washes = Vec::new();
        if words.is_empty() {
            return washes;
        }
        let first = self.line_of(words.start).max(self.line_at(shows.start));
        // And the one after, which the room under the last goes down to.
        let last = self.line_of(words.end).min(self.line_at(shows.end) + 1);
        for line in first..=last {
            let from = self.from(line);
            let here = self.line(line);
            let set = self.set_line(fonts, line);
            let start = set.shown(words.start.max(here.start) - here.start);
            let end = set.shown(words.end.min(here.end).max(here.start) - here.start);
            let own = set.shaped.washes(start..end.max(start)).into_iter();
            washes.extend(own.map(|it| it.moved(from)));
            // The break after it is selected too: an empty line shows.
            if words.end > here.end {
                let long = set.lines_long();
                let end = set.shaped.caret(crate::caret::Caret::new(long)).moved(from);
                washes.push(rect(end.x, end.y, self.letter * 0.6, end.height));
            }
        }
        washes
    }

    fn aside(&mut self, by: f32) -> bool {
        self.aside.0.borrow_mut().go(by)
    }

    fn room_aside(&self) -> [f32; 2] {
        self.aside.0.borrow().room()
    }
}

impl<A> Kept<A> for CodeKept {
    fn widths(&mut self, shop: &mut Shop) -> (f32, f32) {
        let natural = self.natural(&mut shop.fonts) + self.gutter();
        ((self.gutter() + self.letter * 8.0).min(natural), natural)
    }

    fn height(&mut self, shop: &mut Shop, width: f32) -> f32 {
        self.count(&mut shop.fonts, width);
        let rows = self.rows_above(self.starts.len());
        rows as f32 * self.row - self.said.leading
    }

    fn settle(&mut self, shop: &mut Shop, at: Rect, stands: &Stands) -> bool {
        let most = match self.said.wraps {
            true => 0.0,
            false => self.natural(&mut shop.fonts) + self.gutter() - at.width,
        };
        let mut aside = self.aside.0.borrow_mut();
        let moved = aside.fit(most, at.width - self.gutter());
        let runs = aside.runs(stands.now);
        aside.pass(stands.now) || moved || runs
    }

    fn paint(&mut self, shop: &mut Shop, at: Rect, brush: &mut Brush) {
        let outer = brush.within(at);
        let shows = brush.shows();
        if shows.is_empty() {
            brush.clip = outer;
            return;
        }
        let first = self.line_at(shows.y - at.y);
        let last = self.line_at(shows.bottom() - at.y);
        let near = last - first + 1;
        self.set
            .retain(|line, _| (first.saturating_sub(near)..=last + near).contains(line));
        let gutter = self.gutter();
        let words = rect(at.x + gutter, at.y, at.width - gutter, at.height);
        if let Some((from, ink)) = self.said.numbers {
            for line in first..=last {
                let number = (from + line).to_string();
                let wide = number.len() as f32 * self.letter;
                let mut shaped =
                    shop.fonts
                        .shape(Paragraph::of(vec![span(number, self.said.set, ink)]));
                let lines = shop.fonts.lines(&mut shaped, wide + 1.0);
                let x = at.x + gutter - 2.0 * self.letter - wide;
                brush.words(point(x, at.y + self.top(line)), &lines, None);
            }
        }
        let whole = brush.within(words);
        let marks = self.said.marks.clone();
        let (from, to) = (self.starts[first], self.line(last).end);
        let after = marks.partition_point(|mark| mark.0.end <= from);
        for (mark, shade) in marks[after..].iter().take_while(|mark| mark.0.start < to) {
            let shows = shows.y - at.y..shows.bottom() - at.y;
            for wash in self.washes(&mut shop.fonts, mark.clone(), shows) {
                brush.fill(wash.moved(at.at()), [3.0; 4], *shade);
            }
        }
        for line in first..=last {
            let from = at.at() + self.from(line);
            let lines = self.set_line(&mut shop.fonts, line).lines.clone();
            brush.words(from, &lines, None);
        }
        if let Some(into) = self.said.fades
            && self.aside.0.borrow().room()[1] > 0.0
        {
            for step in 0..FADES {
                let by = (step + 1) as f32 / FADES as f32;
                let x = words.right() - (FADES - step) as f32;
                let strip = rect(x, words.y, 1.0, words.height);
                brush.fill(strip, [0.0; 4], into.faded(by));
            }
        }
        brush.clip = whole;
        self.aside
            .0
            .borrow()
            .paint(brush, words, self.said.ink.faded(0.35));
        brush.clip = outer;
    }

    fn input(&mut self, input: &Input, _: Rect, _: Time) -> Came<A> {
        if let Input::Scroll(scroll) = input {
            self.aside.0.borrow_mut().go(-scroll.by.x);
        }
        Came::default()
    }

    fn takes_scroll(&self, by: Point) -> bool {
        self.aside.0.borrow().takes(by)
    }

    fn goes_aside(&self) -> Option<Aside> {
        Some(self.aside.clone())
    }

    fn wakes(&self, _: Time) -> Option<Time> {
        self.aside.0.borrow().wakes()
    }

    fn reads(&mut self) -> Option<&mut dyn Reads> {
        Some(self)
    }

    fn role(&self) -> accesskit::Role {
        accesskit::Role::Label
    }

    fn said(&self) -> String {
        self.said.text.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cut(words: &str, first: usize, next: usize) -> Vec<&str> {
        let mut rest = words;
        let long = rows(words, first, next).into_iter().map(|long| {
            let (row, after) = rest.split_at(long);
            rest = after;
            row
        });
        long.collect()
    }

    #[test]
    fn rows_end_after_a_space_or_a_joining_sign_and_else_at_the_last_letter() {
        assert_eq!(cut("", 4, 4), [""]);
        assert_eq!(cut("four", 4, 4), ["four"]);
        assert_eq!(cut("one two", 4, 4), ["one ", "two"]);
        assert_eq!(cut("four   more", 4, 4), ["four   ", "more"]);
        assert_eq!(cut("four  ", 4, 4), ["four  "]);
        assert_eq!(cut("abcdefghij", 4, 3), ["abcd", "efg", "hij"]);
        // Or after a sign that joins two words, never the one it ends with.
        assert_eq!(cut("a::from(50)", 9, 9), ["a::from(", "50)"]);
        assert_eq!(cut("crates/relay.rs", 8, 8), ["crates/", "relay.rs"]);
        assert_eq!(cut("abc();", 5, 5), ["abc()", ";"]);
        // Never a row of nothing but the line's own start.
        assert_eq!(cut("  abcdef", 4, 4), ["  ab", "cdef"]);
        assert_eq!(cut("      ab", 4, 4), ["      ", "ab"]);
    }
}

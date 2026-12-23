//! Paragraphs one under another, set at a width and found about in as one
//! text. A paragraph is set again only when it is another, so a key in a long
//! message costs the paragraph it is typed in.

use std::ops::Range;
use std::rc::Rc;

use crate::brush::Brush;
use crate::color::Shade;
use crate::geom::{Point, Rect, Size, point, rect, size};
use crate::spot::Spot;
use crate::text::{Cut, Fonts, Lines, Paragraph, Shaped, Span};

#[derive(Default)]
pub(crate) struct Page {
    set: Vec<Set>,
    width: f32,
    leading: f32,
    size: Size,
}

struct Set {
    /// Where its words start in the whole, and how long they are.
    start: usize,
    long: usize,
    top: f32,
    shaped: Shaped,
    lines: Rc<Lines>,
}

impl Page {
    /// Sets these paragraphs, each the spans of one. Between two there is a
    /// line break in the text.
    pub fn level(
        &mut self,
        fonts: &mut Fonts,
        paragraphs: Vec<Vec<Span>>,
        width: f32,
        leading: f32,
    ) {
        if self.leading != leading {
            self.leading = leading;
            self.set.clear();
        }
        self.break_at(fonts, width);
        let same = |(set, spans): &(&Set, &Vec<Span>)| set.shaped.said().spans == **spans;
        let head = self.set.iter().zip(&paragraphs).take_while(same).count();
        let tail = self.set[head..].iter().rev();
        let tail = tail.zip(paragraphs[head..].iter().rev());
        let tail = tail.take_while(same).count();
        let middle = head..self.set.len() - tail;
        let last = paragraphs.len() - tail;
        let new = paragraphs.into_iter().take(last).skip(head).map(|spans| {
            let mut shaped = fonts.shape(Paragraph {
                spans,
                lines: None,
                cut: Cut::End,
                leading,
                centred: false,
            });
            Set {
                start: 0,
                long: shaped.said().spans.iter().map(|it| it.words.len()).sum(),
                top: 0.0,
                lines: Rc::new(fonts.lines(&mut shaped, width)),
                shaped,
            }
        });
        let new: Vec<_> = new.collect();
        self.set.splice(middle, new);
        self.stack();
    }

    /// The same words at another width.
    pub fn at_width(&mut self, fonts: &mut Fonts, width: f32) {
        if self.break_at(fonts, width) {
            self.stack();
        }
    }

    fn break_at(&mut self, fonts: &mut Fonts, width: f32) -> bool {
        let other = self.width != width;
        if other {
            self.width = width;
            for set in &mut self.set {
                set.lines = Rc::new(fonts.lines(&mut set.shaped, width));
            }
        }
        other
    }

    fn stack(&mut self) {
        let (mut start, mut top, mut wide) = (0, 0.0, 0.0_f32);
        for set in &mut self.set {
            (set.start, set.top) = (start, top);
            start += set.long + 1;
            top += set.lines.size.height + self.leading;
            wide = wide.max(set.lines.size.width);
        }
        self.size = size(wide, (top - self.leading).max(0.0));
    }

    pub fn size(&self) -> Size {
        self.size
    }

    pub fn len(&self) -> usize {
        self.set.last().map_or(0, |set| set.start + set.long)
    }

    /// Each line: its words, with the break that ends it, and where it is.
    pub fn lines(&self) -> impl Iterator<Item = (Range<usize>, Rect)> + '_ {
        let last = self.set.len().saturating_sub(1);
        self.set.iter().enumerate().flat_map(move |(at, set)| {
            let ends = set.lines.lines.len().saturating_sub(1);
            let lines = set.lines.lines.iter().enumerate();
            lines.map(move |(on, line)| {
                let start = set.start + line.words.start.min(set.long);
                let end = match on == ends {
                    true => set.start + set.long + usize::from(at != last),
                    false => set.start + line.words.end,
                };
                let place = rect(0.0, set.top + line.top, self.width, line.bottom - line.top);
                (start..end, place)
            })
        })
    }

    /// The paragraph a place is in.
    fn at(&self, at: usize) -> usize {
        let after = self.set.partition_point(|set| set.start <= at);
        after.saturating_sub(1)
    }

    fn within(&self, spot: Spot) -> Option<(&Set, Spot)> {
        let set = self.set.get(self.at(spot.at))?;
        let at = (spot.at - set.start).min(set.long);
        Some((set, Spot { at, ..spot }))
    }

    fn out(set: &Set, spot: Spot) -> Spot {
        Spot {
            at: set.start + spot.at,
            ..spot
        }
    }

    pub fn caret(&self, spot: Spot) -> Rect {
        let found = self.within(spot);
        found.map_or(Rect::default(), |(set, spot)| {
            set.shaped.caret(spot).moved(point(0.0, set.top))
        })
    }

    pub fn nearest(&self, at: Point) -> Spot {
        let below = self.set.partition_point(|set| set.top <= at.y);
        let Some(set) = self.set.get(below.saturating_sub(1)) else {
            return Spot::default();
        };
        Self::out(set, set.shaped.nearest(at - point(0.0, set.top)))
    }

    /// One letter to the left, or the end of the paragraph before.
    pub fn left(&self, spot: Spot) -> Spot {
        self.aside(spot, true)
    }

    pub fn right(&self, spot: Spot) -> Spot {
        self.aside(spot, false)
    }

    fn aside(&self, spot: Spot, left: bool) -> Spot {
        let Some((set, within)) = self.within(spot) else {
            return spot;
        };
        let next = match left {
            true => set.shaped.left(within),
            false => set.shaped.right(within),
        };
        if let Some(next) = next {
            return Self::out(set, next);
        }
        // Past the edge is on in a paragraph that runs that way.
        let on = left == set.shaped.is_rtl();
        let here = self.at(spot.at);
        match on {
            true => match self.set.get(here + 1) {
                Some(next) => Spot::new(next.start),
                None => spot,
            },
            false if here == 0 => spot,
            false => {
                let before = &self.set[here - 1];
                Spot::new(before.start + before.long)
            }
        }
    }

    /// Whether going left is going on, where a place is.
    pub fn is_rtl(&self, at: usize) -> bool {
        let set = self.set.get(self.at(at));
        set.is_some_and(|set| set.shaped.is_rtl())
    }

    /// So many lines down, or up, as near as can be to so far across; none
    /// past the first or the last.
    pub fn lines_on(&self, spot: Spot, by: isize, x: f32) -> Option<Spot> {
        let (set, within) = self.within(spot)?;
        let mut paragraph = self.at(spot.at);
        let mut line = set.shaped.line_of(within) as isize + by;
        while line < 0 {
            paragraph = paragraph.checked_sub(1)?;
            line += self.set[paragraph].shaped.line_count() as isize;
        }
        loop {
            let set = self.set.get(paragraph)?;
            let count = set.shaped.line_count() as isize;
            if line < count {
                return Some(Self::out(set, set.shaped.on_line(line as usize, x)));
            }
            line -= count;
            paragraph += 1;
        }
    }

    /// The two ends of the line a place is on.
    pub fn line_ends(&self, spot: Spot) -> [Spot; 2] {
        let Some((set, within)) = self.within(spot) else {
            return [spot; 2];
        };
        let ends = set.shaped.line_ends(set.shaped.line_of(within));
        ends.map(|end| Self::out(set, end))
    }

    /// What a selection covers. A line break in it shows as a little room
    /// after its line, so that an empty line can be seen to be selected.
    pub fn washes(&self, words: Range<usize>, sliver: f32) -> Vec<Rect> {
        let mut washes = Vec::new();
        if words.is_empty() {
            return washes;
        }
        let first = self.at(words.start);
        for set in self.set[first..]
            .iter()
            .take_while(|it| it.start < words.end)
        {
            let from = words.start.max(set.start) - set.start;
            let to = (words.end - set.start).min(set.long);
            let down = point(0.0, set.top);
            let own = set.shaped.washes(from..to.max(from));
            washes.extend(own.into_iter().map(|it| it.moved(down)));
            if words.end > set.start + set.long {
                let end = set.shaped.caret(Spot::new(set.long)).moved(down);
                let x = if set.shaped.is_rtl() {
                    end.x - sliver
                } else {
                    end.x
                };
                washes.push(rect(x, end.y, sliver, end.height));
            }
        }
        washes
    }

    /// Paints what shows of it between two places down.
    pub fn paint(&self, brush: &mut Brush, at: Point, shows: Range<f32>, ink: Option<Shade>) {
        let first = self
            .set
            .partition_point(|set| set.top + set.lines.size.height < shows.start);
        for set in &self.set[first..] {
            if set.top > shows.end {
                break;
            }
            brush.words(at + point(0.0, set.top), &set.lines, ink);
        }
    }

    /// The room of every hole in the words, in order.
    pub fn holes(&self) -> impl Iterator<Item = Rect> + '_ {
        self.set.iter().flat_map(|set| {
            let holes = set.lines.holes.iter();
            holes.map(|hole| hole.moved(point(0.0, set.top)))
        })
    }

    /// How wide it would be with no line broken.
    pub fn natural(&self) -> f32 {
        self.set
            .iter()
            .fold(0.0, |wide, set| wide.max(set.shaped.natural))
    }
}

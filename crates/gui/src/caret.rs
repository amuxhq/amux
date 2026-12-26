//! Finding places in words that have been set: where a caret stands, which
//! letter is under a point, what a selection covers.
//!
//! All of it is about a paragraph as it was last broken into lines, so it
//! follows [`Fonts::lines`](crate::text::Fonts::lines) at the width asked
//! about.

use std::ops::Range;

use parley::{Affinity, Cursor, Selection};

use crate::geom::{Point, Rect, rect};
use crate::text::Shaped;

/// A place between two letters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Caret {
    /// In bytes.
    pub at: usize,
    /// It belongs to the letter before it: at the end of a line that wraps,
    /// rather than at the start of the next, which is the same place in the
    /// words; and where directions meet, by that letter's side.
    pub back: bool,
}

impl Caret {
    pub fn new(at: usize) -> Self {
        Self { at, back: false }
    }

    fn cursor(self, on: &Shaped) -> Cursor {
        let side = match self.back {
            true => Affinity::Upstream,
            false => Affinity::Downstream,
        };
        Cursor::from_byte_index(&on.layout, self.at, side)
    }

    fn of(cursor: Cursor) -> Self {
        Self {
            at: cursor.index(),
            back: cursor.affinity() == Affinity::Upstream,
        }
    }
}

impl Shaped {
    fn is_blank(&self) -> bool {
        self.said.spans.iter().all(|span| span.words.is_empty())
    }

    pub fn line_count(&self) -> usize {
        self.layout.len()
    }

    /// Which line a place is on.
    pub fn line_of(&self, caret: Caret) -> usize {
        let at = caret.cursor(self).geometry(&self.layout, 0.0);
        self.line_near(((at.y0 + at.y1) / 2.0) as f32)
    }

    /// The line nearest a place down the unspaced lines.
    fn line_near(&self, y: f32) -> usize {
        let lines = self.layout.lines();
        let above = lines.take_while(|line| line.metrics().block_max_coord <= y);
        above.count().min(self.layout.len().saturating_sub(1))
    }

    /// The caret's place, with no width.
    pub fn caret(&self, caret: Caret) -> Rect {
        let at = caret.cursor(self).geometry(&self.layout, 0.0);
        let line = self.line_near(((at.y0 + at.y1) / 2.0) as f32);
        rect(
            at.x0 as f32,
            at.y0 as f32 + line as f32 * self.said.leading,
            0.0,
            (at.y1 - at.y0) as f32,
        )
    }

    /// The place nearest a point: on the line it is level with, however far
    /// to the side.
    pub fn nearest(&self, at: Point) -> Caret {
        let mut line = 0;
        while line + 1 < self.layout.len()
            && let Some(next) = self.layout.get(line + 1)
            && at.y >= next.metrics().block_min_coord + line as f32 * self.said.leading
        {
            line += 1;
        }
        self.on_line(line, at.x)
    }

    /// The place on a line nearest to so far across.
    pub fn on_line(&self, line: usize, x: f32) -> Caret {
        let Some(on) = self.layout.get(line).filter(|_| !self.is_blank()) else {
            return Caret::default();
        };
        let (top, bottom) = (on.metrics().block_min_coord, on.metrics().block_max_coord);
        Caret::of(Cursor::from_point(&self.layout, x, (top + bottom) / 2.0))
    }

    /// The first place on a line, and the last before it wraps or breaks.
    pub fn line_ends(&self, line: usize) -> [Caret; 2] {
        let Some(on) = self.layout.get(line).filter(|_| !self.is_blank()) else {
            return [Caret::default(); 2];
        };
        let words = on.text_range();
        let wraps = line + 1 < self.layout.len();
        [
            Caret::new(words.start),
            Caret {
                at: words.end,
                back: wraps,
            },
        ]
    }

    /// One letter to the left, as they stand on screen; none at the edge.
    pub fn left(&self, from: Caret) -> Option<Caret> {
        self.step(from, |cursor| cursor.previous_visual(&self.layout))
    }

    pub fn right(&self, from: Caret) -> Option<Caret> {
        self.step(from, |cursor| cursor.next_visual(&self.layout))
    }

    /// The same place seen from its two sides is one step where a line
    /// wraps, and none anywhere else.
    fn step(&self, from: Caret, step: impl Fn(Cursor) -> Cursor) -> Option<Caret> {
        if self.is_blank() {
            return None;
        }
        let mut was = from.cursor(self);
        loop {
            let next = step(was);
            if next == was {
                return None;
            }
            if next.index() != from.at {
                return Some(Caret::of(next));
            }
            was = next;
        }
    }

    pub fn is_rtl(&self) -> bool {
        self.layout.is_rtl()
    }

    /// What a selection of these words covers, a box or more for each line.
    pub fn washes(&self, words: Range<usize>) -> Vec<Rect> {
        if self.is_blank() {
            return Vec::new();
        }
        let [from, to] = [words.start, words.end].map(Caret::new);
        let to = Caret { back: true, ..to };
        let selected = Selection::new(from.cursor(self), to.cursor(self));
        let boxes = selected.geometry(&self.layout).into_iter();
        boxes
            .map(|(at, line)| {
                rect(
                    at.x0 as f32,
                    at.y0 as f32 + line as f32 * self.said.leading,
                    (at.x1 - at.x0) as f32,
                    (at.y1 - at.y0) as f32,
                )
            })
            .collect()
    }
}

/// The boxes of a selection, each down to the next line that is selected too:
/// room added between lines is part of what is selected.
pub(crate) fn meeting(mut washes: Vec<Rect>) -> Vec<Rect> {
    // A line has more than one box where directions meet.
    let (mut below, mut line) = (None, f32::MAX);
    for wash in washes.iter_mut().rev() {
        if wash.centre().y < line {
            below = (line < f32::MAX).then_some(line);
            line = wash.y;
        }
        if let Some(below) = below {
            wash.height = below - wash.y;
        }
    }
    washes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::Shade;
    use crate::geom::{point, size};
    use crate::text::{Fonts, Lines, Paragraph, Span, SystemFont, SystemFonts, Type, span};

    const SET: Type = Type::words(15.0);

    fn set(spans: Vec<Span>, width: f32, leading: f32) -> (Shaped, Lines) {
        let mut fonts = Fonts::new();
        fonts.from_system(Mono);
        let mut shaped = fonts.shape(Paragraph {
            leading,
            ..Paragraph::of(spans)
        });
        let lines = fonts.lines(&mut shaped, width);
        (shaped, lines)
    }

    fn plain(words: &'static str, width: f32) -> Shaped {
        set(vec![span(words, SET, Shade::default())], width, 0.0).0
    }

    /// A system with one font, which has a few signs Geist lacks.
    struct Mono;

    impl SystemFonts for Mono {
        fn font_for(&self, _: char, _: Type) -> Option<SystemFont> {
            let file: &'static [u8] = include_bytes!("../fonts/JetBrainsMono.ttf");
            Some(SystemFont {
                file: std::sync::Arc::new(file),
                face: 0,
            })
        }
    }

    /// Every stop of the caret from one edge to the other.
    fn walk(on: &Shaped, from: Caret, step: fn(&Shaped, Caret) -> Option<Caret>) -> Vec<usize> {
        let mut stops = vec![from.at];
        let mut at = from;
        while let Some(next) = step(on, at) {
            stops.push(next.at);
            at = next;
            assert!(stops.len() < 100, "goes round: {stops:?}");
        }
        stops
    }

    #[test]
    fn the_caret_steps_over_what_a_person_sees_as_one_letter() {
        let words = "ae\u{301}👩‍👩‍👧!";
        let on = plain(words, 500.0);
        let stops = [0, 1, 4, words.len() - 1, words.len()];
        assert_eq!(walk(&on, Caret::new(0), Shaped::right), stops);
        let back: Vec<_> = stops.into_iter().rev().collect();
        assert_eq!(walk(&on, Caret::new(words.len()), Shaped::left), back);
    }

    #[test]
    fn a_line_that_wraps_has_a_place_at_its_end_and_one_at_the_next_ones_start() {
        let on = plain("aaaa bbbb cccc", 45.0);
        assert!(on.line_count() >= 3);
        let [_, end] = on.line_ends(0);
        let [start, _] = on.line_ends(1);
        assert_eq!((end.at, start.at), (5, 5));
        assert_eq!((on.line_of(end), on.line_of(start)), (0, 1));
        let (end, start) = (on.caret(end), on.caret(start));
        assert!(end.x > 20.0 && end.y == 0.0);
        assert_eq!((start.x, start.y), (0.0, end.height));
        // Far to the side of a line is still on it.
        assert_eq!(on.nearest(point(900.0, 2.0)).at, 5);
        assert!(on.nearest(point(900.0, 2.0)).back);
        assert_eq!(on.nearest(point(-9.0, 22.0)), Caret::new(5));
        assert_eq!(on.nearest(point(900.0, 900.0)).at, 14);
    }

    #[test]
    fn a_caret_is_as_tall_on_an_empty_line_as_on_one_with_words() {
        let words = plain("words", 100.0).caret(Caret::new(2));
        let empty = plain("", 100.0);
        assert_eq!(empty.caret(Caret::default()).height, words.height);
        assert_eq!(empty.caret(Caret::default()).x, 0.0);
        assert_eq!(empty.nearest(point(80.0, 5.0)), Caret::default());
        assert!(empty.washes(0..0).is_empty());
        // And under room added between lines, no taller.
        let (spaced, _) = set(vec![span("a\nb", SET, Shade::default())], 100.0, 6.0);
        let second = spaced.caret(Caret::new(2));
        assert_eq!(
            (second.y, second.height),
            (words.height + 6.0, words.height)
        );
    }

    #[test]
    fn words_that_run_the_other_way_start_at_the_right_and_the_arrows_follow_the_eye() {
        let words = "שלום abc";
        let on = plain(words, 200.0);
        assert!(on.is_rtl());
        assert!(on.caret(Caret::new(0)).x > 190.0);
        // From the right edge leftwards: through the Hebrew, then the Latin
        // from its end to its start.
        let stops = walk(&on, Caret::new(0), Shaped::left);
        assert_eq!(&stops[..5], [0, 2, 4, 6, 8]);
        assert_eq!(
            on.caret(Caret::new(2)).height,
            on.caret(Caret::new(9)).height
        );
        // Selected across the two, it is two boxes that do not touch what is
        // left out.
        let washes = on.washes(4..10);
        assert_eq!(washes.len(), 2, "{washes:?}");
    }

    #[test]
    fn a_selection_fills_the_room_between_its_lines_and_none_after_the_last() {
        // The first line is two boxes, as directions meet in it.
        let words = "שלום abc\nsecond\nthird";
        let (on, _) = set(vec![span(words, SET, Shade::default())], 200.0, 6.0);
        let plain = on.washes(4..words.len() - 2);
        let met = meeting(plain.clone());
        assert_eq!(met.len(), plain.len());
        let second = met.iter().position(|it| it.y > met[0].y).unwrap();
        assert!(second > 1, "{met:?}");
        assert!(met[..second].iter().all(|it| it.bottom() == met[second].y));
        assert_eq!(met.last(), plain.last());
    }

    #[test]
    fn a_hole_among_the_words_keeps_its_room_and_is_one_step() {
        let spans = vec![
            span("see ", SET, Shade::default()),
            Span::hole(SET, size(60.0, 16.0)),
            span(" now", SET, Shade::default()),
        ];
        let (on, lines) = set(spans, 500.0, 0.0);
        let [hole] = &lines.holes[..] else {
            panic!("one hole, not {:?}", lines.holes)
        };
        assert_eq!((hole.width, hole.height), (60.0, 16.0));
        let (before, after) = (on.caret(Caret::new(4)), on.caret(Caret::new(7)));
        assert!((before.x - hole.x).abs() < 0.1 && (after.x - hole.right()).abs() < 0.1);
        assert_eq!(on.right(Caret::new(4)).map(|it| it.at), Some(7));
        assert_eq!(
            before.height,
            plain("see", 500.0).caret(Caret::new(1)).height
        );
        assert_eq!(on.nearest(point(hole.right() - 5.0, 5.0)).at, 7);
    }

    #[test]
    fn what_our_fonts_lack_is_drawn_in_the_systems_and_the_line_stays_as_tall() {
        let mut fonts = Fonts::new();
        fonts.from_system(Mono);
        let mut both = fonts.shape(Paragraph::of(vec![span(
            "a \u{2593} b",
            SET,
            Shade::default(),
        )]));
        let lines = fonts.lines(&mut both, 500.0);
        assert_eq!(lines.runs.len(), 3, "the middle one in another font");
        assert_ne!(lines.runs[1].glyphs[0].id, 0, "and it has a sign for it");
        assert_eq!(lines.size.height, fonts.line_height(SET));
    }
}

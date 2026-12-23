//! A line of a terminal made ready to draw: its grounds, its words where
//! their cells are, what is drawn as shapes, and the lines under and
//! through it. Kept for as long as the line is the same one.

use std::ops::Range;

use app_core::terminals::{TerminalLine, TerminalSpan, TerminalUnderlineStyle};
use gui::brush::Brush;
use gui::color::Shade;
use gui::geom::{Point, Rect, point, rect};
use gui::sketch::{Drawn, Line, Sketch};
use gui::text::{Fonts, Lines, Paragraph, Type, span};

use super::boxes;
use crate::ansi;
use crate::look::BOLD;

/// How large a cell is, and where in it letters stand.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cells {
    pub set: Type,
    pub wide: f32,
    pub tall: f32,
    /// The baseline, from a cell's top.
    pub base: f32,
    /// How far letters go below it.
    below: f32,
    /// What they lie on.
    pub ground: Shade,
}

impl Cells {
    pub fn of(fonts: &mut Fonts, size: f32, ground: Shade) -> Self {
        let set = Type::code(size);
        let mut shaped = fonts.shape(Paragraph::of(vec![span("MMMMMMMMMM", set, ansi::INK)]));
        let natural = shaped.natural;
        let lines = fonts.lines(&mut shaped, natural);
        let high = fonts.line_height(set);
        let line = &lines.lines[0];
        let above = line.baseline - line.top - (line.bottom - line.top - high) / 2.0;
        // A little more than the face's own, as terminals are set.
        let tall = (high * 1.06).ceil();
        Self {
            set,
            wide: lines.size.width / 10.0,
            tall,
            base: ((tall - high) / 2.0 + above).round(),
            below: high - above,
            ground,
        }
    }

    fn styled(&self, of: &TerminalSpan) -> Type {
        let set = if of.bold {
            self.set.weight(BOLD)
        } else {
            self.set
        };
        if of.italic { set.italic() } else { set }
    }

    /// How thick a line under words is.
    fn line(&self) -> f32 {
        (self.tall / 16.0).round().max(1.0)
    }

    fn across(&self, column: u32) -> f32 {
        column as f32 * self.wide
    }

    /// These columns of a row that starts here, in pixels. Each edge is
    /// worked out from its own column alone: neighbours then agree on it.
    fn pixels(&self, from: Point, columns: Range<u32>, scale: f32) -> Rect {
        let edge = |column| ((from.x + self.across(column)) * scale).round();
        let (left, right) = (edge(columns.start), edge(columns.end));
        let (top, bottom) = (from.y * scale, (from.y + self.tall) * scale);
        rect(
            left,
            top.round(),
            right - left,
            bottom.round() - top.round(),
        )
    }

    pub fn columns(&self, from: Point, columns: Range<u32>, scale: f32) -> Rect {
        self.pixels(from, columns, scale) * (1.0 / scale)
    }
}

/// A row as it is drawn, from the top left of its first cell.
#[derive(Default)]
pub struct Row {
    grounds: Vec<(Range<u32>, Shade)>,
    words: Vec<(Point, Lines)>,
    /// From which column, and how many the same in a row.
    boxes: Vec<(u32, u32, char, Shade)>,
    lines: Vec<(Rect, Shade)>,
    waves: Vec<(Rect, Sketch, Drawn)>,
}

/// Whether every cell of a span has one character. One in two cells is a
/// span of its own.
fn is_narrow(of: &TerminalSpan) -> bool {
    of.text.chars().count() == of.cells as usize
}

impl Row {
    pub fn of(line: &TerminalLine, cells: &Cells, fonts: &mut Fonts) -> Self {
        let mut row = Self::default();
        for span in &line.spans {
            let (ground, ink) = ansi::inks(span, cells.ground);
            if let Some(ground) = ground {
                let columns = span.column..span.column + span.cells;
                row.grounds.push((columns, ground));
            }
            if !span.invisible {
                row.span(span, ink, cells, fonts);
                row.underline(span, ink, cells);
            }
        }
        row
    }

    fn span(&mut self, of: &TerminalSpan, ink: Shade, cells: &Cells, fonts: &mut Fonts) {
        let set = cells.styled(of);
        if !is_narrow(of) {
            self.put(&of.text, of.column, of.cells, (set, ink), cells, fonts);
            return;
        }
        let paint = ansi::paint(of, cells.ground);
        let signs: Vec<char> = of.text.chars().collect();
        let mut at = 0;
        while at < signs.len() {
            let from = at;
            let sign = signs[at];
            let column = of.column + from as u32;
            if boxes::is_box(sign) {
                at += 1;
                while boxes::runs_on(sign) && signs.get(at) == Some(&sign) {
                    at += 1;
                }
                let ink = if boxes::is_patch(sign) { paint } else { ink };
                self.boxes.push((column, (at - from) as u32, sign, ink));
                continue;
            }
            while signs.get(at).is_some_and(|sign| !boxes::is_box(*sign)) {
                at += 1;
            }
            let text: String = signs[from..at].iter().collect();
            self.put(&text, column, (at - from) as u32, (set, ink), cells, fonts);
        }
    }

    /// Words over so many cells. Where a letter comes from another font than
    /// the face's, which keeps no cells, each stands in the middle of its own.
    fn put(
        &mut self,
        text: &str,
        column: u32,
        over: u32,
        (set, ink): (Type, Shade),
        cells: &Cells,
        fonts: &mut Fonts,
    ) {
        let whole = text.chars().count() as u32;
        let text = text.trim_end();
        let bare = text.trim_start();
        if bare.is_empty() {
            return;
        }
        let before = text[..text.len() - bare.len()].chars().count() as u32;
        let count = bare.chars().count() as u32;
        // Words that keep to their cells have as many as they are long.
        let over = if over == whole { count } else { over };
        let column = column + before;
        let mut shaped = fonts.shape(Paragraph::of(vec![span(bare.to_owned(), set, ink)]));
        let natural = shaped.natural;
        // One character, however wide, or one made of several.
        let one = over != count || count == 1;
        if !one && (natural - cells.across(count)).abs() >= 0.5 {
            for (at, sign) in bare.chars().enumerate() {
                let text = sign.to_string();
                self.put(&text, column + at as u32, 1, (set, ink), cells, fonts);
            }
            return;
        }
        let lines = fonts.lines(&mut shaped, natural);
        let left = cells.across(column)
            + if one {
                (cells.across(over) - natural) / 2.0
            } else {
                0.0
            };
        let top = cells.base - lines.lines.first().map_or(0.0, |line| line.baseline);
        self.words.push((point(left, top), lines));
    }

    fn underline(&mut self, of: &TerminalSpan, ink: Shade, cells: &Cells) {
        let (left, wide) = (cells.across(of.column), cells.across(of.cells));
        let thick = cells.line();
        let mut across = |down: f32, ink| self.lines.push((rect(left, down, wide, thick), ink));
        if of.strikethrough {
            // Through the middle of the small letters.
            across(cells.base - cells.set.size * 0.275, ink);
        }
        let own = ansi::underline(of, ink, cells.ground);
        let under = cells.base + (cells.below * 0.4).max(2.0);
        match of.underline {
            TerminalUnderlineStyle::None => {}
            TerminalUnderlineStyle::Single => across(under, own),
            TerminalUnderlineStyle::Double => {
                across(under - thick, own);
                across(under + thick, own);
            }
            TerminalUnderlineStyle::Dotted | TerminalUnderlineStyle::Dashed => {
                let on = match of.underline {
                    TerminalUnderlineStyle::Dotted => thick,
                    _ => cells.wide * 0.6,
                };
                let mut at = 0.0;
                while at < wide {
                    let one = rect(left + at, under, on.min(wide - at), thick);
                    self.lines.push((one, own));
                    at += on * 2.0;
                }
            }
            TerminalUnderlineStyle::Curly => {
                let (step, high) = (cells.wide / 2.0, thick * 2.0);
                let mut path = format!("M0 {high}");
                for at in 0..of.cells * 2 {
                    let lift = if at % 2 == 0 { -high } else { high };
                    path += &format!("q{} {lift} {step} 0", step / 2.0);
                }
                let mut wave = Sketch::default();
                wave.stroke(path, own, Line::wide(thick));
                let at = rect(left, under - high, wide, high * 2.0);
                self.waves.push((at, wave, Drawn::default()));
            }
        }
    }

    pub fn paint_grounds(&self, from: Point, (cells, scale): (&Cells, f32), brush: &mut Brush) {
        for (columns, ground) in &self.grounds {
            let at = cells.columns(from, columns.clone(), scale);
            brush.fill(at, [0.0; 4], *ground);
        }
    }

    pub fn paint_words(
        &mut self,
        from: Point,
        (cells, scale): (&Cells, f32),
        curves: &mut boxes::Curves,
        brush: &mut Brush,
    ) {
        for (at, lines) in &self.words {
            brush.words(from + *at, lines, None);
        }
        for (column, count, sign, ink) in &self.boxes {
            let cell = cells.pixels(from, *column..*column + *count, scale);
            let light = (cells.wide * scale / 8.0).round().max(1.0);
            boxes::draw(brush, cell, (scale, light), *sign, *ink, curves);
        }
        for (at, ink) in &self.lines {
            brush.fill(at.moved(from), [0.0; 4], *ink);
        }
        for (at, wave, drawn) in &mut self.waves {
            brush.sketch(at.moved(from), wave.clone(), drawn);
        }
    }
}

/// What a cell holds, for the cursor to stand on: from which column, over how
/// many, and drawn alone in this ink.
pub fn under(line: &TerminalLine, column: u32) -> Option<(u32, u32, TerminalSpan)> {
    let mut spans = line.spans.iter();
    let of = spans.find(|it| (it.column..it.column + it.cells).contains(&column))?;
    if !is_narrow(of) {
        return Some((of.column, of.cells, of.clone()));
    }
    let sign = of.text.chars().nth((column - of.column) as usize)?;
    let one = TerminalSpan {
        text: sign.to_string(),
        column,
        cells: 1,
        ..of.clone()
    };
    Some((column, 1, one))
}

impl Row {
    /// One character alone, all in one ink, as it is under the cursor.
    pub fn alone(of: &TerminalSpan, ink: Shade, cells: &Cells, fonts: &mut Fonts) -> Self {
        let mut row = Self::default();
        if !of.invisible {
            row.span(of, ink, cells, fonts);
        }
        for (.., own) in &mut row.boxes {
            *own = ink;
        }
        row
    }
}

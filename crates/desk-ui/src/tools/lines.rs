//! A line of code with its number, as a review and an open file have it.

use gui::code::{Inks, code};
use gui::color::Shade;
use gui::el::{Align, El, column, layers, maybe, row, words};
use gui::text::{Type, span};

use crate::Do;
use crate::theme::*;

/// How large a line's number is beside its code.
const SMALLER: f32 = 0.86;
/// Between the lines of code, of their size.
const LEADING: f32 = 0.26;
pub(super) const PICKED: Shade = ACCENT.alpha(31, 51);

/// How code is set beside its numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Set {
    pub size: f32,
    pub gutter: f32,
}

impl Set {
    /// Room for numbers as high as this.
    pub fn of(size: f32, last: u32) -> Self {
        let digits = last.max(1000).ilog10() + 1;
        // Letters of the code face are three fifths as wide as it is large.
        let numbers = digits as f32 * 0.6 * SMALLER * size + AFTER + 8.0;
        Self {
            size,
            gutter: numbers.max(size * 2.6 + 16.0).ceil(),
        }
    }

    pub fn number(&self) -> f32 {
        self.size * SMALLER
    }

    /// About how tall a line is.
    pub fn tall(&self) -> f32 {
        (self.size * 1.58).round()
    }
}

/// How much of the gutter is between a number and the code.
pub(super) const AFTER: f32 = 14.0;

/// Its number is not part of what is selected of it, nor what stands after
/// the number.
pub(super) fn line(
    set: Set,
    number: Option<(u32, Shade)>,
    after: Option<El<Do>>,
    text: &str,
    inks: Inks,
    marks: Inks,
) -> El<Do> {
    let leading = set.size * LEADING;
    // On the line its code stands on: both have the same face, and stand on
    // it as far below their tops as they are large.
    let lower = leading / 2.0 + (1.0 - SMALLER) * set.size * 1.02;
    let number = maybe(number, |(number, ink)| {
        let face = Type::code(set.number());
        words(span(number.to_string(), face, ink))
            .lines(1)
            .side(Align::End)
            .pads([lower, AFTER, 0.0, 0.0])
    });
    let code = code(text, Type::code(set.size), PROSE)
        .inked(inks)
        .marked(marks)
        .leading(leading)
        .wraps()
        .el("code")
        .grow()
        .pads([leading / 2.0, 16.0, leading / 2.0, 0.0]);
    row([
        layers([number, maybe(after, |it| it)])
            .width(set.gutter)
            .stiff()
            .level(Align::Stretch)
            .aside(),
        code,
    ])
    .cross(Align::Start)
}

pub(super) fn picked(line: El<Do>) -> El<Do> {
    layers([
        line.fill(PICKED),
        column([]).width(2.0).fill(ACCENT).side(Align::Start),
    ])
}

//! A line of code with its number, as a review and an open file have it.

use std::ops::Range;
use std::sync::Arc;

use app_core::ReviewCodeLine;
use gui::code::{Inks, code};
use gui::color::Shade;
use gui::el::{Align, El, column, layers, maybe, row, words};
use gui::text::{Type, span};
use gui::window::accesskit::Role;
use ui_format::LineKind;

use crate::code::shade;
use crate::look::Look;
use crate::review::side;

/// How an app sets its lines beside their numbers. What is not in points is
/// in the size of the code.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Numbers {
    /// How large a number is beside its code.
    pub smaller: f32,
    /// Between the lines.
    pub leading: f32,
    /// Before the longest number, between it and the code, and after the
    /// code.
    pub before: f32,
    pub after: f32,
    pub end: f32,
    /// There is room for numbers of so many digits however short they are.
    pub digits: u32,
    /// The gutter is no narrower than this many times the size and as many
    /// points.
    pub least: [f32; 2],
}

/// How code is set beside its numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Set {
    pub size: f32,
    pub gutter: f32,
    pub numbers: Numbers,
}

impl Set {
    /// Room for numbers as high as this.
    pub fn of(numbers: Numbers, size: f32, last: u32) -> Self {
        let digits = (last.max(1).ilog10() + 1).max(numbers.digits);
        // Letters of the code face are three fifths as wide as it is large.
        let wide = digits as f32 * 0.6 * numbers.smaller * size;
        let [times, points] = numbers.least;
        let gutter = numbers.before + wide + numbers.after;
        Self {
            size,
            gutter: gutter.max(size * times + points).ceil(),
            numbers,
        }
    }

    pub fn number(&self) -> f32 {
        self.size * self.numbers.smaller
    }

    /// About how tall a line is.
    pub fn tall(&self) -> f32 {
        (self.size * (1.32 + self.numbers.leading)).round()
    }
}

/// Behind a line that is picked.
pub fn wash(look: &Look) -> Shade {
    look.accent.alpha(31, 51)
}

/// Its number is not part of what is selected of it, nor what stands after
/// the number.
pub fn line<A: 'static>(
    look: &Look,
    set: Set,
    number: Option<(u32, Shade)>,
    after: Option<El<A>>,
    text: &str,
    inks: Inks,
    marks: Inks,
) -> El<A> {
    let Numbers {
        smaller,
        leading,
        after: apart,
        end,
        ..
    } = set.numbers;
    let leading = set.size * leading;
    // A screen reader reads the number and the code as the one line they are.
    let spoken = match number {
        Some((number, _)) => format!("line {number}: {text}"),
        None => text.to_owned(),
    };
    // On the line its code stands on: both have the same face, and stand on
    // it as far below their tops as they are large.
    let lower = leading / 2.0 + (1.0 - smaller) * set.size * 1.02;
    let number = maybe(number, |(number, ink)| {
        let face = Type::code(set.number());
        words(span(number.to_string(), face, ink))
            .lines(1)
            .side(Align::End)
            .pads([lower, apart, 0.0, 0.0])
    });
    let code = code(text, Type::code(set.size), look.prose)
        .inked(inks)
        .marked(marks)
        .leading(leading)
        .wraps()
        .el("code")
        .grow()
        .pads([leading / 2.0, end, leading / 2.0, 0.0]);
    row([
        layers([number, maybe(after, |it| it)])
            .width(set.gutter)
            .stiff()
            .level(Align::Stretch)
            .aside(),
        code,
    ])
    .cross(Align::Start)
    .role(Role::Label)
    .name(spoken)
}

pub fn picked<A>(look: &Look, line: El<A>) -> El<A> {
    layers([
        line.fill(wash(look)),
        column([]).width(2.0).fill(look.accent).side(Align::Start),
    ])
}

/// A line of a change as a screen reader says it: where it is, whose side it
/// is on, and what it says.
fn spoken(line: &ReviewCodeLine, number: Option<u32>, picked: bool) -> String {
    let at = number.map(|number| format!("line {number}"));
    let kind = (line.kind != LineKind::Context).then(|| side(line.kind).to_lowercase());
    let lead: Vec<_> = at.into_iter().chain(kind).collect();
    let marks = [(line.commented, ", commented"), (picked, ", selected")];
    let marks = marks.iter().filter(|it| it.0).map(|it| it.1);
    format!(
        "{}: {}{}",
        lead.join(", "),
        line.text,
        marks.collect::<String>()
    )
}

/// A line of a change: on the colour of its side, what of an edited line is
/// other marked more strongly.
pub fn changed<A: 'static>(
    look: &Look,
    set: Set,
    line_: &ReviewCodeLine,
    is_picked: bool,
    after: Option<El<A>>,
) -> El<A> {
    let mut inks = Vec::new();
    let mut marks: Vec<(Range<usize>, Shade)> = Vec::new();
    let mut at = 0;
    let of = |ink: Shade, [light, dark]: [u8; 2]| ink.alpha(light, dark);
    let marked = match line_.kind {
        LineKind::Removed => of(look.removed, look.washes.removed_part),
        LineKind::Added | LineKind::Context => of(look.added, look.washes.added_part),
    };
    for (words, kind, changed) in line_.run_slices() {
        let here = at..at + words.len();
        at = here.end;
        // One mark over all that changed together, whatever colours it has.
        match marks.last_mut() {
            Some((last, _)) if changed && last.end == here.start => last.end = here.end,
            _ if changed => marks.push((here.clone(), marked)),
            _ => {}
        }
        inks.push((here, shade(look, kind)));
    }
    let number_ink = match line_.kind {
        _ if line_.commented || is_picked => look.accent,
        LineKind::Added => look.added,
        LineKind::Removed => look.removed,
        LineKind::Context => look.tertiary,
    };
    let number = line_.new_line.or(line_.old_line);
    let wash = match line_.kind {
        LineKind::Added => Some(of(look.added, look.washes.added)),
        LineKind::Removed => Some(of(look.removed, look.washes.removed)),
        LineKind::Context => None,
    };
    let row = line(
        look,
        set,
        number.map(|number| (number, number_ink)),
        after,
        &line_.text,
        Arc::new(inks),
        Arc::new(marks),
    )
    .name(spoken(line_, number, is_picked));
    match (is_picked, wash) {
        (true, _) => picked(look, row),
        (false, Some(wash)) => row.fill(wash),
        (false, None) => row,
    }
}

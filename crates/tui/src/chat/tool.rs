//! The frame a tool draws in: Review, Files, or a sent review's round, each
//! a page with a list that leads into it. Beside the chat it shows one of
//! the two; at full size, under the chat's header, both.

use ratatui::Frame as Paint;
use ratatui::layout::{Position, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::text::{self, push};
use crate::theme::Theme;

/// The list's width at full size, its rule and margins in it.
const LIST: u16 = 45;
/// The least width at which a page and its list both show.
const BOTH: u16 = 110;
/// Where a part's words start, past a blank column and the cursor's bar, and
/// the margin they leave at its right.
pub(crate) const LEFT: usize = 2;
pub(crate) const RIGHT: usize = 2;

/// Which tool is open over or beside the chat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Review,
    Files,
    /// A sent review's round, read only.
    Round,
}

/// Where a tool draws.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Place {
    pub area: Rect,
    /// It has the whole width under the chat's header.
    pub full: bool,
    /// The terminal is wide enough for it beside the chat, so a control
    /// switches between the two.
    pub sizes: bool,
    /// It has the keys rather than the composer.
    pub keys: bool,
}

/// The parts of a tool on screen.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Parts {
    pub page: Option<Rect>,
    pub list: Option<Rect>,
}

impl Place {
    /// Draws the rule that sets the tool apart from the chat, and answers
    /// where its parts go: `listing` says which shows where only one can;
    /// with no `page` to show, the list has all of it.
    pub fn parts(&self, paint: &mut Paint<'_>, listing: bool, page: bool, theme: Theme) -> Parts {
        let rule = |paint: &mut Paint<'_>, x: u16| {
            let ink = if self.keys {
                theme.muted()
            } else {
                theme.hairline()
            };
            let lines: Vec<Line<'static>> = (0..self.area.height)
                .map(|_| Line::from(Span::styled("│", ink)))
                .collect();
            let column = Rect {
                x,
                width: 1.min(self.area.width),
                ..self.area
            };
            paint.render_widget(Paragraph::new(lines), column);
        };
        let one = |area: Rect| match listing || !page {
            true => Parts {
                list: Some(area),
                ..Parts::default()
            },
            false => Parts {
                page: Some(area),
                ..Parts::default()
            },
        };
        if !self.full {
            rule(paint, self.area.x);
            return one(Rect {
                x: self.area.x + 1,
                width: self.area.width.saturating_sub(1),
                ..self.area
            });
        }
        if !page || self.area.width < BOTH {
            return one(self.area);
        }
        let at = self.area.right() - LIST;
        rule(paint, at);
        Parts {
            page: Some(Rect {
                width: self.area.width - LIST,
                ..self.area
            }),
            list: Some(Rect {
                x: at + 1,
                width: LIST - 1,
                ..self.area
            }),
        }
    }

    /// Puts the controls every tool has at a title's right end: its size,
    /// and close. Answers the columns of each.
    pub fn controls<H>(
        &self,
        title: &mut Line<'static>,
        width: usize,
        (size, close): (H, H),
        theme: Theme,
    ) -> Vec<((usize, usize), H)> {
        let words = if self.full { "[side]" } else { "[full]" };
        let end = width.saturating_sub(RIGHT);
        let mut spots = Vec::new();
        let from = end.saturating_sub(3 + if self.sizes { 7 } else { 0 });
        text::pad_to(title, from);
        if self.sizes {
            spots.push(((from, from + words.len()), size));
            push(title, words, theme.muted(), width);
            push(title, " ", theme.muted(), width);
        }
        spots.push(((end - 3, end), close));
        push(title, "[x]", theme.muted(), width);
        spots
    }

    /// The columns [`Place::controls`] takes, and the gap before them.
    pub fn controls_width(&self) -> usize {
        if self.sizes { 14 } else { 7 }
    }
}

/// What was drawn where, for a click.
#[derive(Clone, Debug)]
pub(crate) struct Spots<H>(Vec<(Rect, H)>);

impl<H> Default for Spots<H> {
    fn default() -> Self {
        Spots(Vec::new())
    }
}

impl<H: Clone> Spots<H> {
    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// `hit` covers columns `from..to` of the line `row` lines into `part`.
    pub fn push(&mut self, part: Rect, row: usize, (from, to): (usize, usize), hit: H) {
        if from < to && row < usize::from(part.height) {
            self.0.push((
                Rect {
                    x: part.x + from as u16,
                    y: part.y + row as u16,
                    width: (to - from) as u16,
                    height: 1,
                },
                hit,
            ));
        }
    }

    /// What is at a cell: the last thing drawn there.
    pub fn at(&self, x: u16, y: u16) -> Option<H> {
        self.0
            .iter()
            .rev()
            .find(|(rect, _)| rect.contains(Position::new(x, y)))
            .map(|(_, hit)| hit.clone())
    }
}

/// A list's place: the row the keys are on and the first on screen.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ListAt {
    pub row: usize,
    top: usize,
    /// Rows on screen at the last draw.
    height: usize,
    /// The wheel moved the rows away from the keys' one, which waits off
    /// screen until a key moves it.
    loose: bool,
}

impl ListAt {
    pub fn go(&mut self, row: usize) {
        self.row = row;
        self.loose = false;
    }

    /// Moves the keys `by` rows of `len`, past those `skip` says no key
    /// rests on.
    pub fn step(&mut self, by: isize, len: usize, skip: impl Fn(usize) -> bool) {
        self.loose = false;
        let Some(last) = len.checked_sub(1) else {
            return;
        };
        let mut at = self.row.min(last).saturating_add_signed(by).min(last);
        while at > 0 && at < last && skip(at) {
            at = at.saturating_add_signed(by.signum());
        }
        if !skip(at) {
            self.row = at;
        }
    }

    pub fn page(&self) -> isize {
        self.height.saturating_sub(2).max(1) as isize
    }

    pub fn scroll_by(&mut self, by: isize) {
        self.top = self.top.saturating_add_signed(by);
        self.loose = true;
    }

    /// The rows on screen when `height` of `len` fit.
    pub fn shown(&mut self, len: usize, height: usize) -> std::ops::Range<usize> {
        self.height = height;
        self.row = self.row.min(len.saturating_sub(1));
        if !self.loose {
            if self.row < self.top {
                // Its folder's line above it stays in sight.
                self.top = self.row.saturating_sub(1);
            } else if height > 0 && self.row >= self.top + height {
                self.top = self.row + 1 - height;
            }
        }
        self.top = self.top.min(len.saturating_sub(height));
        self.top..(self.top + height).min(len)
    }
}

/// A list's row as a whole: what the keys are on has a bar at its side and
/// a surface under it, and what the page shows only the surface.
pub(crate) fn lit(line: &mut Line<'static>, here: bool, keys: bool, width: usize, theme: Theme) {
    let bar = match here && keys {
        true => Span::styled(" ▌", theme.attention()),
        false => Span::raw("  "),
    };
    line.spans.insert(0, bar);
    if here && let Some(surface) = theme.row_surface() {
        text::fill(line, surface, width.saturating_sub(1));
        for span in line.spans.iter_mut().skip(1) {
            span.style = span.style.patch(surface);
        }
    }
}

/// "+12 −4" in the inks of a change, nothing for a side with none.
pub(crate) fn counts(
    added: u32,
    removed: u32,
    theme: Theme,
) -> Vec<(String, ratatui::style::Style)> {
    let mut runs = Vec::new();
    if added > 0 {
        runs.push((format!("+{added}"), theme.ok()));
    }
    if removed > 0 {
        let gap = if added > 0 { " " } else { "" };
        runs.push((format!("{gap}\u{2212}{removed}"), theme.error()));
    }
    runs
}

/// Found words as runs, the ones searched for in the attention ink.
pub(crate) fn found(
    runs: &[ui_view::FoundRun],
    ink: ratatui::style::Style,
    theme: Theme,
) -> Vec<(String, ratatui::style::Style)> {
    runs.iter()
        .map(|run| {
            let ink = if run.lit { theme.attention() } else { ink };
            (text::expand_tabs(&run.text).into_owned(), ink)
        })
        .collect()
}

/// Draws `lines` from the top of `part`.
pub(crate) fn lay(paint: &mut Paint<'_>, part: Rect, lines: Vec<Line<'static>>) {
    paint.render_widget(Paragraph::new(lines), part);
}

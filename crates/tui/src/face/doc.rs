//! A page laid out as lines, with what a click along each does: the pages
//! that are lists of things to read and press (settings, usage, devices,
//! accounts), and the windows over them.
//!
//! What the keyboard reaches on such a page is the face's, as where a
//! list is scrolled is: the arrows walk the things that can be pressed,
//! Enter presses the one walked to, and a field walked to takes what is
//! typed. None of it decides anything; each press is the core's offer.

use app_core::{FieldId, Offer};
use app_term::TermIntent;
use ratatui::Frame as Paint;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::field::Editor;
use super::{Click, Spot};
use crate::text::{self, push};
use crate::theme::Theme;

pub(crate) const MARGIN: usize = 2;

/// Something on the page the arrows reach.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Stop {
    /// Pressed with Enter, as a click on it.
    Press(TermIntent),
    /// A field: it takes the keys, and Enter in it presses what follows.
    Field(FieldId, Option<TermIntent>),
}

/// What clicks along a doc's lines do: the line, its columns, the click.
pub(crate) type Spots = Vec<(usize, (usize, usize), Click)>;

#[derive(Default)]
pub(crate) struct Doc {
    pub(crate) lines: Vec<Line<'static>>,
    spots: Spots,
    /// Each stop's line, and the column of the button it presses where a
    /// line holds several, to show which one is walked to.
    stops: Vec<(usize, Option<usize>, Stop)>,
    /// Where the caret of the field walked to is.
    caret: Option<(usize, usize)>,
    pub(crate) width: usize,
    pub(crate) theme: Theme,
}

impl Doc {
    pub(crate) fn new(width: usize, theme: Theme) -> Self {
        Self {
            width,
            theme,
            ..Self::default()
        }
    }

    /// A new line, starting at the margin.
    pub(crate) fn line(&mut self) -> &mut Self {
        self.lines.push(Line::from(Span::raw(" ".repeat(MARGIN))));
        self
    }

    /// `left`'s lines with `side`'s beside them from `column`, what can be
    /// pressed in `side` kept where it is drawn. `side`'s lines start at
    /// its own margin, which `column` already stands for.
    pub(crate) fn beside(&mut self, left: Vec<Line<'static>>, side: Doc, column: usize) {
        let first = self.lines.len();
        let shift = column - MARGIN;
        for at in 0..left.len().max(side.lines.len()) {
            let mut line = Line::from(Span::raw(" ".repeat(MARGIN)));
            if let Some(left) = left.get(at) {
                line.spans.extend(left.spans.iter().cloned());
            }
            if let Some(words) = side.lines.get(at).filter(|words| !words.spans.is_empty()) {
                text::pad_to(&mut line, column);
                let mut spans = words.spans.clone();
                if let Some(lead) = spans.first_mut()
                    && lead.content.chars().all(|c| c == ' ')
                {
                    let rest = lead.content.len().saturating_sub(MARGIN);
                    *lead = Span::raw(" ".repeat(rest));
                }
                line.spans.extend(spans);
            }
            self.lines.push(line);
        }
        let moved = |(row, (from, to), click): (usize, (usize, usize), Click)| {
            (first + row, (from + shift, to + shift), click)
        };
        self.spots.extend(side.spots.into_iter().map(moved));
        self.stops.extend(
            side.stops.into_iter().map(|(row, column, stop)| {
                (first + row, column.map(|column| column + shift), stop)
            }),
        );
        if let Some((row, col)) = side.caret {
            self.caret = Some((first + row, col + shift));
        }
    }

    /// A new line from the first column, for what draws inside a box.
    pub(crate) fn bare(&mut self) -> &mut Self {
        self.lines.push(Line::default());
        self
    }

    pub(crate) fn blank(&mut self) -> &mut Self {
        self.lines.push(Line::default());
        self
    }

    fn last(&mut self) -> &mut Line<'static> {
        if self.lines.is_empty() {
            self.line();
        }
        self.lines.last_mut().expect("a line was just made")
    }

    pub(crate) fn at(&self) -> usize {
        self.lines.last().map_or(0, text::line_width)
    }

    /// Words on the current line.
    pub(crate) fn put(&mut self, words: impl AsRef<str>, style: Style) -> &mut Self {
        let width = self.width;
        push(self.last(), words, style, width);
        self
    }

    /// Spaces up to `column`, or one where the line already reaches it, so
    /// a long label never runs into what follows it.
    pub(crate) fn pad_to(&mut self, column: usize) -> &mut Self {
        let column = column.min(self.width).max(self.at() + 1);
        text::pad_to(self.last(), column);
        self
    }

    /// Words wrapped over as many lines as they need, each indented by
    /// `indent`.
    pub(crate) fn para(&mut self, words: &str, indent: usize, style: Style) -> &mut Self {
        let room = self.width.saturating_sub(indent + MARGIN).max(8);
        for part in text::wrap(words, room) {
            self.lines.push(Line::from(Span::raw(" ".repeat(indent))));
            self.put(part, style);
        }
        self
    }

    /// A heading over a rule.
    pub(crate) fn heading(&mut self, words: &str) -> &mut Self {
        let theme = self.theme;
        self.blank().line();
        self.put(
            words,
            theme.muted().add_modifier(ratatui::style::Modifier::BOLD),
        );
        self.put(" ", theme.muted());
        let rule = self.width.saturating_sub(self.at() + MARGIN);
        self.put("─".repeat(rule), theme.hairline())
    }

    /// What clicking the columns `from..to` of the current line does.
    pub(crate) fn spot(&mut self, from: usize, to: usize, click: Click) -> &mut Self {
        let row = self.lines.len().saturating_sub(1);
        self.spots.push((row, (from, to), click));
        self
    }

    /// `[words]`, pressed by a click or Enter where it is offered, faint
    /// where it is not now, and nothing where there is nothing to press.
    pub(crate) fn offer(&mut self, words: &str, offer: &Offer) -> &mut Self {
        let theme = self.theme;
        match offer {
            Offer::Hidden => self,
            Offer::Disabled(_) => self
                .put(format!("[{words}]"), theme.faint())
                .put(" ", theme.muted()),
            Offer::Ready(act) => {
                let from = self.at();
                self.put(format!("[{words}]"), theme.attention());
                let to = self.at();
                let intent = TermIntent::Act(act.clone());
                let row = self.lines.len().saturating_sub(1);
                self.stops
                    .push((row, Some(from), Stop::Press(intent.clone())));
                self.spot(from, to, Click::Do(intent));
                self.put(" ", theme.muted())
            }
        }
    }

    /// Words a click or Enter acts on, drawn as they are.
    pub(crate) fn press(&mut self, words: &str, style: Style, intent: TermIntent) -> &mut Self {
        let from = self.at();
        self.put(words, style);
        let to = self.at();
        let row = self.lines.len().saturating_sub(1);
        self.stops.push((row, None, Stop::Press(intent.clone())));
        self.spot(from, to, Click::Do(intent))
    }

    /// A field: its words with its caret where it is walked to, and a click
    /// on it walks to it. A secret shows as bullets.
    pub(crate) fn field(
        &mut self,
        id: FieldId,
        editor: Option<&Editor>,
        placeholder: &str,
        enter: Option<TermIntent>,
        focused: bool,
        secret: bool,
    ) -> &mut Self {
        let theme = self.theme;
        let row = self.lines.len().saturating_sub(1);
        let from = self.at();
        self.put(
            "▎ ",
            if focused {
                theme.attention()
            } else {
                theme.muted()
            },
        );
        let words = editor.map_or("", Editor::text).to_owned();
        let words = match secret {
            true => "•".repeat(words.chars().count()),
            false => words,
        };
        let start = self.at();
        if words.is_empty() {
            self.put(placeholder, theme.faint());
        } else {
            self.put(&words, theme.text());
        }
        if focused {
            let caret = editor.map_or(0, |editor| {
                let before: String = words.chars().take(editor.cursor_chars()).collect();
                text::str_width(&before)
            });
            self.caret = Some((row, start + caret));
        }
        let to = self.width.saturating_sub(MARGIN).max(self.at());
        self.stops.push((row, None, Stop::Field(id.clone(), enter)));
        self.spot(from, to, Click::Field(id))
    }

    /// The whole current line, pressed by a click along it or by Enter
    /// once walked to.
    pub(crate) fn press_line(&mut self, intent: TermIntent) -> &mut Self {
        let row = self.lines.len().saturating_sub(1);
        self.stops.push((row, None, Stop::Press(intent.clone())));
        let width = self.width;
        self.spot(0, width, Click::Do(intent))
    }

    pub(crate) fn stops(&self) -> Vec<Stop> {
        self.stops.iter().map(|(_, _, stop)| stop.clone()).collect()
    }

    /// The line the stop `at` is on, to keep it in sight.
    pub(crate) fn stop_line(&self, at: usize) -> Option<usize> {
        self.stops.get(at).map(|(row, _, _)| *row)
    }

    /// Marks the line of the stop walked to, and its button reversed, as a
    /// line can hold several.
    pub(crate) fn mark(&mut self, at: Option<usize>) {
        let theme = self.theme;
        let Some(&(row, column, _)) = at.and_then(|at| self.stops.get(at)) else {
            return;
        };
        let Some(line) = self.lines.get_mut(row) else {
            return;
        };
        if let Some(column) = column {
            let mut left = 0;
            for span in &mut line.spans {
                if left == column {
                    span.style = span.style.add_modifier(Modifier::REVERSED);
                    break;
                }
                left += text::str_width(&span.content);
            }
        }
        if let Some(first) = line.spans.first_mut()
            && first.content.len() >= MARGIN
        {
            *first = Span::styled(format!("{}›", " ".repeat(MARGIN - 1)), theme.attention());
        }
    }

    /// The lines, what clicks along them do, and where the caret is, for
    /// drawing inside something else.
    pub(crate) fn into_parts(self) -> (Vec<Line<'static>>, Spots, Option<(usize, usize)>) {
        (self.lines, self.spots, self.caret)
    }

    /// Paints the lines from `top`, `height` of them, at `area`.
    pub(crate) fn paint(self, paint: &mut Paint<'_>, area: Rect, top: usize) -> Vec<Spot> {
        let height = usize::from(area.height);
        let shown = top..top + height;
        let mut spots: Vec<Spot> = self
            .spots
            .into_iter()
            .filter(|(row, _, _)| shown.contains(row))
            .map(|(row, (from, to), click)| Spot {
                area: Rect::new(
                    area.x + from.min(usize::from(area.width)) as u16,
                    area.y + (row - top) as u16,
                    to.saturating_sub(from).min(usize::from(area.width)) as u16,
                    1,
                ),
                click,
            })
            .collect();
        // A button placed after a field on the same line is found before
        // the field's full-width hit area.
        spots.sort_by_key(|spot| matches!(spot.click, Click::Field(_)));
        if let Some((row, column)) = self.caret.filter(|(row, _)| shown.contains(row)) {
            paint.set_cursor_position(Position::new(
                area.x + column.min(usize::from(area.width).saturating_sub(1)) as u16,
                area.y + (row - top) as u16,
            ));
        }
        let lines: Vec<Line<'static>> = self.lines.into_iter().skip(top).take(height).collect();
        paint.render_widget(Paragraph::new(lines), area);
        spots
    }
}

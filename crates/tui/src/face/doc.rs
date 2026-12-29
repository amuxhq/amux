//! A page laid out as lines, with what a click along each does: the pages
//! that are lists of things to read and press (settings, usage, devices,
//! accounts), and the windows over them.
//!
//! What the keyboard reaches on such a page is the face's, as where a
//! list is scrolled is: the arrows walk the things that can be pressed,
//! Enter presses the one walked to, and a field walked to takes what is
//! typed. None of it decides anything; each press is the core's offer.

use std::ops::Range;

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

/// Where what is typed goes, as a field is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Typing {
    Here,
    /// To another field beside it, or to none until the arrows come to one.
    Beside,
    /// To something else on screen. The bar before a field reads as a caret,
    /// so there is none.
    Elsewhere,
}

impl From<bool> for Typing {
    fn from(here: bool) -> Self {
        match here {
            true => Self::Here,
            false => Self::Beside,
        }
    }
}

/// Something on the page the arrows reach.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Stop {
    /// Pressed with Enter, as a click on it.
    Press(TermIntent),
    /// A field: it takes the keys, and Enter in it presses what follows.
    Field(FieldId, Option<TermIntent>),
    /// A row and what can be done with it, each said in the footer with its
    /// key once the row is walked to: Enter does the first that is not
    /// careful.
    Row(Vec<RowAction>),
}

impl Stop {
    /// Whether this is what `other` was. A field is itself whatever Enter
    /// does in it, which typing there may change.
    pub(crate) fn is(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Field(one, _), Self::Field(other, _)) => one == other,
            _ => self == other,
        }
    }
}

/// Something a row does, by its words.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RowAction {
    pub(crate) words: String,
    pub(crate) intent: TermIntent,
    /// It cannot be had back without asking (sign out, unpair, remove), so
    /// it takes a letter of its own and never Enter.
    pub(crate) careful: bool,
}

/// The keys of a row's actions: Enter for the first that is not careful,
/// then a letter of each one's words that no other takes and the page does
/// not walk with.
pub(crate) fn row_keys(actions: &[RowAction]) -> Vec<(String, String, TermIntent)> {
    let mut taken: Vec<char> = vec!['j', 'k', 'q'];
    let mut out = Vec::new();
    let enter = actions.iter().position(|action| !action.careful);
    for (at, RowAction { words, intent, .. }) in actions.iter().enumerate() {
        let key = match Some(at) == enter {
            true => "enter".to_owned(),
            false => {
                let letter = words
                    .chars()
                    .filter(char::is_ascii_alphabetic)
                    .map(|c| c.to_ascii_lowercase())
                    .find(|c| !taken.contains(c));
                match letter {
                    Some(letter) => {
                        taken.push(letter);
                        letter.to_string()
                    }
                    None => continue,
                }
            }
        };
        out.push((key, words.clone(), intent.clone()));
    }
    out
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
    /// Its first lines, which stay while the rest scrolls under them.
    pub(crate) pinned: usize,
    /// The first stop that asks something waiting for an answer, walked to
    /// when nothing else is, so its keys are in the footer.
    pub(crate) asking: Option<usize>,
    /// Runs of stops of which one is in force: up and down pass each as one,
    /// and begin on that.
    choices: Vec<Choices>,
}

/// Several things to press of which one is in force.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Choices {
    stops: Range<usize>,
    chosen: usize,
}

/// Where the arrows go from a stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Way {
    Up,
    Down,
    /// Only among what stands side by side.
    Left,
    Right,
}

/// What the arrows walk on a page.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Walks {
    /// Whether each stop is one of several on its line.
    beside: Vec<bool>,
    choices: Vec<Choices>,
}

impl Walks {
    fn among(&self, at: usize) -> Option<&Choices> {
        self.choices.iter().find(|all| all.stops.contains(&at))
    }

    /// The stop reached from `at`, which stays where there is none that way.
    pub(crate) fn go(&self, at: usize, way: Way) -> usize {
        let last = self.beside.len().saturating_sub(1);
        let among = self.among(at);
        let next = match (way, among) {
            (Way::Up, Some(all)) => all.stops.start.checked_sub(1),
            (Way::Down, Some(all)) => Some(all.stops.end),
            (Way::Up | Way::Left, _) => at.checked_sub(1),
            (Way::Down | Way::Right, _) => Some(at + 1),
        };
        let Some(next) = next.filter(|next| *next <= last) else {
            return at;
        };
        match way {
            Way::Up | Way::Down => self.among(next).map_or(next, |all| all.chosen),
            Way::Left | Way::Right => {
                let with_it = self.among(next) == among && self.beside[at] && self.beside[next];
                if with_it { next } else { at }
            }
        }
    }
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

    /// What the current row can do where it is offered, and nothing where
    /// it is not now.
    pub(crate) fn offer(&mut self, words: &str, offer: &Offer) -> &mut Self {
        match offer {
            Offer::Ready(act) => self.act(words, TermIntent::Act(act.clone()), false),
            Offer::Disabled(_) | Offer::Hidden => self,
        }
    }

    /// What the current row can do that cannot be had back without
    /// asking: never Enter's.
    pub(crate) fn careful(&mut self, words: &str, offer: &Offer) -> &mut Self {
        match offer {
            Offer::Ready(act) => self.act(words, TermIntent::Act(act.clone()), true),
            Offer::Disabled(_) | Offer::Hidden => self,
        }
    }

    /// Something the current row does. It is said in the footer with its
    /// key once the row is walked to, not drawn on the row as a button; on
    /// a line of its own, the line says the first action's words.
    pub(crate) fn action(&mut self, words: &str, intent: TermIntent) -> &mut Self {
        self.act(words, intent, false)
    }

    fn act(&mut self, words: &str, intent: TermIntent, careful: bool) -> &mut Self {
        // On a line of its own, the row says what it does.
        if self
            .lines
            .last()
            .is_none_or(|line| line.spans.iter().all(|span| span.content.trim().is_empty()))
        {
            let theme = self.theme;
            self.lines.pop();
            self.line();
            let mut letters = words.chars();
            let said: String = letters
                .next()
                .map(|first| first.to_uppercase().chain(letters).collect())
                .unwrap_or_default();
            self.put(said, theme.text());
        }
        let row = self.lines.len().saturating_sub(1);
        if !matches!(self.stops.last(), Some((at, _, Stop::Row(_))) if *at == row) {
            self.stops.push((row, None, Stop::Row(Vec::new())));
        }
        let Some((_, _, Stop::Row(actions))) = self.stops.last_mut() else {
            unreachable!("a row's stop was just made");
        };
        // A click along the row does what Enter does there, so a careful
        // action is never one click away.
        let clicks = !careful && actions.iter().all(|action| action.careful);
        actions.push(RowAction {
            words: words.to_owned(),
            intent: intent.clone(),
            careful,
        });
        if clicks {
            let width = self.width;
            self.spot(0, width, Click::Do(intent));
        }
        self
    }

    /// Marks the current line's actions as answering something asked, so
    /// the page walks to them while nothing else is walked to.
    pub(crate) fn asks(&mut self) -> &mut Self {
        let row = self.lines.len().saturating_sub(1);
        if self.asking.is_none() && self.stops.last().is_some_and(|(at, ..)| *at == row) {
            self.asking = Some(self.stops.len() - 1);
        }
        self
    }

    /// A key and what it does, as [`Doc::hint`] draws it, that the arrows
    /// also walk to and Enter presses there.
    pub(crate) fn press_hint(&mut self, key: &str, words: &str, intent: TermIntent) -> &mut Self {
        let theme = self.theme;
        let row = self.lines.len().saturating_sub(1);
        let from = self.at();
        self.put(key, theme.emphasis())
            .put(format!(" {words}"), theme.faint());
        let to = self.at();
        self.stops
            .push((row, Some(from), Stop::Press(intent.clone())));
        self.spot(from, to, Click::Do(intent));
        self.put("   ", theme.faint())
    }

    /// A key and what it does, as the keys row says them; a click does it.
    pub(crate) fn hint(&mut self, key: &str, words: &str, intent: Option<TermIntent>) -> &mut Self {
        let theme = self.theme;
        let from = self.at();
        self.put(key, theme.emphasis())
            .put(format!(" {words}"), theme.faint());
        let to = self.at();
        if let Some(intent) = intent {
            self.spot(from, to, Click::Do(intent));
        }
        self.put("   ", theme.faint())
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
        typing: impl Into<Typing>,
        secret: bool,
    ) -> &mut Self {
        let theme = self.theme;
        let row = self.lines.len().saturating_sub(1);
        let from = self.at();
        let typing = typing.into();
        let (bar, ink) = match typing {
            Typing::Here => ("▎ ", theme.attention()),
            Typing::Beside => ("▎ ", theme.muted()),
            Typing::Elsewhere => ("", theme.muted()),
        };
        self.put(bar, ink);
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
        if typing == Typing::Here {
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

    /// A field of many lines, each cut where the page ends and gone on with
    /// under it, with `hidden` parts of it as dots.
    pub(crate) fn text(
        &mut self,
        id: FieldId,
        editor: &Editor,
        focused: bool,
        hidden: &[std::ops::Range<usize>],
    ) -> &mut Self {
        use unicode_segmentation::UnicodeSegmentation as _;
        let theme = self.theme;
        let ink = match focused {
            true => theme.attention(),
            false => theme.muted(),
        };
        let (words, caret) = (editor.text(), editor.at());
        let room = self.width.saturating_sub(2 * MARGIN + 2).max(8);
        let first = self.lines.len();
        let (mut row, mut wide) = (String::new(), 0);
        let mut at_caret = first;
        let begin = |doc: &mut Self| {
            doc.line().put("▎ ", ink);
        };
        begin(self);
        let mut flush = |doc: &mut Self, row: &mut String| {
            doc.put(std::mem::take(row), theme.code());
        };
        for (at, sign) in words.grapheme_indices(true).chain([(words.len(), "")]) {
            let shown = match hidden.iter().any(|part| part.contains(&at)) {
                true => "•",
                false if sign == "\t" => "    ",
                false => sign,
            };
            let takes = text::str_width(shown);
            if sign != "\n" && wide + takes > room {
                flush(self, &mut row);
                begin(self);
                wide = 0;
            }
            if at == caret {
                at_caret = self.lines.len() - 1;
                if focused {
                    self.caret = Some((at_caret, MARGIN + 2 + wide));
                }
            }
            if sign == "\n" {
                flush(self, &mut row);
                begin(self);
                wide = 0;
                continue;
            }
            row.push_str(shown);
            wide += takes;
        }
        flush(self, &mut row);
        self.stops
            .push((at_caret, None, Stop::Field(id.clone(), None)));
        for line in first..self.lines.len() {
            self.spots
                .push((line, (MARGIN, self.width), Click::Field(id.clone())));
        }
        self
    }

    /// Words pressed where a line holds several, so the one walked to is
    /// told apart.
    pub(crate) fn button(&mut self, words: &str, style: Style, intent: TermIntent) -> &mut Self {
        let from = self.at();
        self.put(words, style);
        let to = self.at();
        let row = self.lines.len().saturating_sub(1);
        self.stops
            .push((row, Some(from), Stop::Press(intent.clone())));
        self.spot(from, to, Click::Do(intent))
    }

    /// The whole current line, pressed by a click along it or by Enter
    /// once walked to.
    pub(crate) fn press_line(&mut self, intent: TermIntent) -> &mut Self {
        let row = self.lines.len().saturating_sub(1);
        self.stops.push((row, None, Stop::Press(intent.clone())));
        let width = self.width;
        self.spot(0, width, Click::Do(intent))
    }

    /// Everything pressed since the stop `from` is one choice, of which the
    /// one at `chosen` is in force.
    pub(crate) fn choice(&mut self, from: usize, chosen: usize) {
        let stops = from..self.stops.len();
        if stops.contains(&chosen) {
            self.choices.push(Choices { stops, chosen });
        }
    }

    pub(crate) fn walks(&self) -> Walks {
        Walks {
            beside: self.stops.iter().map(|(_, at, _)| at.is_some()).collect(),
            choices: self.choices.clone(),
        }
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
        // A key hint walked to is reversed whole: its key and its words, up
        // to the gap before the next.
        if let Some(column) = column {
            let mut left = 0;
            let mut inside = false;
            for span in &mut line.spans {
                inside |= left == column;
                if inside && left > column && span.content.trim().is_empty() {
                    break;
                }
                if inside {
                    span.style = span.style.add_modifier(Modifier::REVERSED);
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
        let pinned = self.pinned.min(height);
        // Where a line of the doc lands on screen: a pinned one where it is,
        // the rest `top` further up, under them.
        let at = |row: usize| match row < pinned {
            true => Some(row),
            false => (row >= pinned + top && row < top + height).then(|| row - top),
        };
        let mut spots: Vec<Spot> = self
            .spots
            .into_iter()
            .filter_map(|(row, (from, to), click)| {
                let y = at(row)?;
                Some(Spot {
                    area: Rect::new(
                        area.x + from.min(usize::from(area.width)) as u16,
                        area.y + y as u16,
                        to.saturating_sub(from).min(usize::from(area.width)) as u16,
                        1,
                    ),
                    click,
                })
            })
            .collect();
        // A button placed after a field on the same line is found before
        // the field's full-width hit area.
        spots.sort_by_key(|spot| matches!(spot.click, Click::Field(_)));
        if let Some((y, column)) = self
            .caret
            .and_then(|(row, column)| Some((at(row)?, column)))
        {
            paint.set_cursor_position(Position::new(
                area.x + column.min(usize::from(area.width).saturating_sub(1)) as u16,
                area.y + y as u16,
            ));
        }
        let mut lines: Vec<Line<'static>> = Vec::with_capacity(height);
        let mut all = self.lines.into_iter();
        lines.extend(all.by_ref().take(pinned));
        lines.extend(all.skip(top).take(height - pinned));
        paint.render_widget(Paragraph::new(lines), area);
        spots
    }
}

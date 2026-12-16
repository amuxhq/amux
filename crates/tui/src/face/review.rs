//! The review of an agent's changes, beside the chat or over it: its rows
//! as the core composed them, scrolled here, each a click away from what
//! it offers.

use std::collections::HashMap;

use app_core::kit::ChatId;
use app_core::review::{
    ReviewAct, ReviewQuestion, ReviewShown, ReviewSpot, TextInstead, WrittenOf,
};
use app_core::{
    Act, ChatPane, FieldId, Offer, ReviewBanner, ReviewBreak, ReviewCodeLine, ReviewCommentAt,
    ReviewCommentRow, ReviewCommentState, ReviewEmpty, ReviewFileFlag, ReviewFileHead, ReviewLines,
    ReviewNoLines, ReviewRow, ReviewRowOf, ReviewView,
};
use app_term::TermIntent;
use ratatui::Frame as Paint;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ui_format::{LineKind, TokenKind};

use super::{Click, Face, Out, Spot};
use crate::chat::tool::{self, RIGHT};
use crate::code::{self, Runs};
use crate::text::{self, push};
use crate::theme::Theme;

const LEFT: usize = 2;

/// Where the review is scrolled to, which is the face's to keep, and what
/// the core was last told of it.
#[derive(Debug, Default)]
pub(crate) struct ReviewFace {
    /// The first line on screen.
    top: usize,
    /// The last place the core sent the review to.
    jumped: u64,
    /// The last non-line row walked to with the keyboard.
    last_focus: Option<String>,
    told: Option<(Option<ReviewSpot>, Vec<String>)>,
}

impl ReviewFace {
    pub(crate) fn scroll(&mut self, delta: isize) {
        self.top = self.top.saturating_add_signed(delta);
    }
}

/// "1 file", "3 files".
fn counted(count: u32, noun: &str) -> String {
    match count {
        1 => format!("1 {noun}"),
        many => format!("{many} {noun}s"),
    }
}

fn offer(gap: &ReviewBreak) -> Option<(&ReviewLines, String)> {
    use app_core::ReviewWholeOf;
    if let Some(all) = &gap.all {
        return Some((all, format!("show {}", counted(gap.hidden, "line"))));
    }
    if let Some(whole) = &gap.whole {
        let of = match whole.of {
            ReviewWholeOf::Function => "function",
            ReviewWholeOf::Type => "type",
            ReviewWholeOf::Value => "value",
        };
        return Some((&whole.lines, format!("whole {of}, {} lines", whole.count)));
    }
    let lines = gap.up.as_ref().or(gap.down.as_ref())?;
    let count = lines.end - lines.start + 1;
    let words = match count == gap.hidden {
        true => format!("show {count} lines"),
        false => format!("{count} more"),
    };
    Some((lines, words))
}

/// Lines laid out with what a click along each does.
struct Laid {
    lines: Vec<Line<'static>>,
    spots: Vec<(usize, (usize, usize), Click)>,
}

impl Laid {
    fn push(&mut self, line: Line<'static>) {
        self.lines.push(line);
    }

    fn click(&mut self, from: usize, to: usize, act: Act) {
        let row = self.lines.len().saturating_sub(1);
        self.spots
            .push((row, (from, to), Click::Do(TermIntent::Act(act))));
    }

    /// `[words]` on the last line where it is offered.
    fn offer(&mut self, words: &str, offer: &Offer, width: usize, theme: Theme) {
        let Some(line) = self.lines.last_mut() else {
            return;
        };
        match offer {
            Offer::Hidden => {}
            Offer::Disabled(_) => push(line, format!("[{words}] "), theme.faint(), width),
            Offer::Ready(act) => {
                let from = text::line_width(line);
                push(line, format!("[{words}]"), theme.attention(), width);
                let to = text::line_width(line);
                push(line, " ", theme.muted(), width);
                self.click(from, to, act.clone());
            }
        }
    }

    fn say(&mut self, words: &str, ink: Style, width: usize) {
        for part in text::wrap(words, width.saturating_sub(LEFT + RIGHT).max(1)) {
            let mut line = Line::from(Span::raw(" ".repeat(LEFT)));
            push(&mut line, part, ink, width);
            self.lines.push(line);
        }
    }
}

pub(super) fn draw(
    face: &mut Face,
    chat: &ChatId,
    paint: &mut Paint<'_>,
    area: Rect,
) -> (Vec<Spot>, Vec<Out>) {
    let theme = face.theme();
    let width = usize::from(area.width);
    let height = usize::from(area.height);
    let Some(pane) = face.screen.chats.get(chat).cloned() else {
        return (Vec::new(), Vec::new());
    };
    let mut laid = Laid {
        lines: Vec::new(),
        spots: Vec::new(),
    };
    let Some(shown) = pane.parts.review.clone() else {
        laid.say("Opening the review…", theme.muted(), width);
        return (paint_laid(paint, area, laid, 0), Vec::new());
    };
    title(&mut laid, &shown, chat, width, theme);
    let comment = FieldId::ReviewComment(chat.clone());
    let editor = face.editor(&comment).map(|editor| editor.text().to_owned());
    let caret = face.editor(&comment).map(|editor| editor.cursor_chars());
    let writing = face.screen.frame.field.as_ref() == Some(&comment);
    let focus = match &face.screen.frame.at {
        app_term::At::Chat(at) => at.review_row.clone(),
        _ => None,
    };
    let head = laid.lines.len();
    let mut starts: HashMap<String, usize> = HashMap::new();
    let mut cursor = None;
    // The lines of code, whose number and sign a drag over them leaves out.
    let mut code_rows = std::collections::HashSet::new();
    let mut gutter = 0;
    if let Some(said) = said(&shown, &pane) {
        for (words, ink) in said {
            laid.say(&words, ink, width);
        }
    } else {
        let draw = draws(&pane, &shown, width, theme);
        let picked = shown.page.as_ref().and_then(|page| page.picked.as_ref());
        let mut inside = false;
        let under = shown
            .page
            .as_ref()
            .and_then(|page| page.writing.as_ref())
            .and_then(|writing| writing.under.clone());
        for (at, row) in pane.review.iter().enumerate() {
            if let Some(picked) = picked
                && row.key == picked.first
            {
                inside = true;
            }
            let focused = focus.as_deref() == Some(row.key.as_str());
            let drawn = draw.row(at, row, inside || focused);
            starts.insert(row.key.clone(), laid.lines.len());
            let code = matches!(row.of, ReviewRowOf::Line(_));
            gutter = draw.gutter;
            for line in drawn.lines {
                if code {
                    code_rows.insert(laid.lines.len());
                }
                laid.push(line);
                if let Some(act) = &drawn.hit {
                    laid.click(0, width, Act::Review(chat.clone(), act.clone()));
                }
            }
            if let ReviewRowOf::File(file) = &row.of
                && file.in_change
                && shown.round.is_none()
            {
                let end = width.saturating_sub(RIGHT);
                let read = ReviewAct::Read {
                    path: file.path.clone(),
                    read: !file.read,
                };
                laid.click(end.saturating_sub(3), end, Act::Review(chat.clone(), read));
            }
            if let ReviewRowOf::Comment(comment) = &row.of
                && comment.state == ReviewCommentState::Draft
                && !comment.folded
                && let Some(offers) = shown
                    .page
                    .as_ref()
                    .and_then(|page| page.comments.iter().find(|one| one.id == comment.id))
                && offers.edit != Offer::Hidden
            {
                let mut line = Line::from(draw.bar(inside || focused));
                line.spans.push(Span::raw(" ".repeat(draw.gutter - 2)));
                push(&mut line, "▎ ", theme.attention(), width);
                laid.push(line);
                laid.offer("edit", &offers.edit, width, theme);
                laid.offer("delete", &offers.delete, width, theme);
            }
            if let Some(picked) = picked
                && row.key == picked.last
            {
                inside = false;
                let mut line = Line::from(Span::raw(" ".repeat(draw.gutter)));
                push(&mut line, "", theme.muted(), width);
                laid.push(line);
                laid.offer("comment", &picked.comment, width, theme);
            }
            if under.as_deref() == Some(row.key.as_str())
                && let Some(page) = &shown.page
                && let Some(view) = &page.writing
            {
                let at = write(&mut laid, view, editor.as_deref(), caret, &draw, theme);
                if writing {
                    cursor = Some(at);
                }
            }
        }
    }
    let review = &mut face.chats.entry(chat.clone()).or_default().review;
    let mut outs = Vec::new();
    if let Some(page) = &shown.page
        && let Some(jump) = &page.jump
        && jump.n != review.jumped
        && let Some(start) = starts.get(&jump.row)
    {
        review.jumped = jump.n;
        review.top = (start - head.min(*start)).saturating_sub(jump.below.max(0) as usize);
    }
    let body = height.saturating_sub(head);
    if focus != review.last_focus {
        review.last_focus = focus.clone();
        if let Some(start) = focus.as_deref().and_then(|key| starts.get(key)).copied() {
            let line = start.saturating_sub(head);
            review.top = review.top.min(line).max((line + 2).saturating_sub(body));
        }
    }
    let furthest = laid.lines.len().saturating_sub(head + body);
    review.top = review.top.min(furthest);
    // What is on screen, for the core to keep the reader's place and mark
    // what was looked at.
    let top_row = starts
        .iter()
        .filter(|(_, start)| **start <= head + review.top)
        .max_by_key(|(_, start)| **start)
        .map(|(row, start)| ReviewSpot {
            row: row.clone(),
            below: (head + review.top - start) as i32,
        });
    let files: Vec<String> = pane
        .review
        .iter()
        .filter_map(|row| match &row.of {
            ReviewRowOf::File(file) => {
                let start = *starts.get(&row.key)?;
                (start >= head + review.top && start < head + review.top + body)
                    .then(|| file.path.clone())
            }
            _ => None,
        })
        .collect();
    let reading = (top_row.clone(), files.clone());
    if shown.page.is_some() && review.told.as_ref() != Some(&reading) {
        review.told = Some(reading);
        outs.push(Out::from(Act::Review(
            chat.clone(),
            ReviewAct::Reading {
                at: top_row,
                files,
                jump: review.jumped,
            },
        )));
    }
    let top = review.top;
    // The title and what stands over the rows stay; the rows scroll.
    let mut kept = Laid {
        lines: laid.lines[..head].to_vec(),
        spots: laid
            .spots
            .iter()
            .filter(|(row, ..)| *row < head)
            .cloned()
            .collect(),
    };
    kept.lines
        .extend(laid.lines.iter().skip(head + top).take(body).cloned());
    kept.spots.extend(
        laid.spots
            .into_iter()
            .filter(|(row, ..)| *row >= head + top && *row < head + top + body)
            .map(|(row, columns, click)| (row - top, columns, click)),
    );
    let rows = (0..head).chain(head + top..head + top + body);
    face.tool_gutters = rows
        .map(|row| match code_rows.contains(&row) {
            true => gutter as u16,
            false => 0,
        })
        .collect();
    let spots = paint_laid(paint, area, kept, 0);
    if let Some((row, column)) = cursor
        && row >= head + top
        && row < head + top + body
    {
        paint.set_cursor_position(Position::new(
            area.x + column.min(width.saturating_sub(1)) as u16,
            area.y + (row - top) as u16,
        ));
    }
    (spots, outs)
}

fn paint_laid(paint: &mut Paint<'_>, area: Rect, laid: Laid, top: usize) -> Vec<Spot> {
    let height = usize::from(area.height);
    let spots = laid
        .spots
        .into_iter()
        .filter(|(row, ..)| (top..top + height).contains(row))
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
    let lines: Vec<Line<'static>> = laid.lines.into_iter().skip(top).take(height).collect();
    paint.render_widget(Paragraph::new(lines), area);
    spots
}

/// "Review  Since main", how many files are read, its views as clicks,
/// the question asked of it, what went wrong, and its banners.
fn title(laid: &mut Laid, shown: &ReviewShown, chat: &ChatId, width: usize, theme: Theme) {
    let mut line = Line::from(Span::raw(" ".repeat(LEFT)));
    let header = shown
        .page
        .as_ref()
        .and_then(|page| page.header.as_ref())
        .or_else(|| shown.round.as_ref().and_then(|round| round.header.as_ref()));
    let name = match &shown.round {
        Some(round) => format!("Review, round {}", round.number),
        None => "Review".to_owned(),
    };
    push(&mut line, name, theme.bright(), width);
    let mut views = Vec::new();
    if let Some(header) = header.filter(|_| shown.round.is_none()) {
        let base = &header.base_branch;
        for tab in &header.views {
            let words = match tab.view {
                ReviewView::SinceLast => "Since last review".to_owned(),
                ReviewView::All if base.is_empty() => "Uncommitted".to_owned(),
                ReviewView::All => format!("Since {base}"),
            };
            views.push((tab.view, words));
        }
        if views.is_empty() {
            let words = match header.view {
                ReviewView::SinceLast => "Since last review".to_owned(),
                ReviewView::All if base.is_empty() => "Uncommitted".to_owned(),
                ReviewView::All => format!("Since {base}"),
            };
            views.push((header.view, words));
        }
    }
    laid.push(line);
    let several = views.len() > 1;
    for (view, words) in views {
        let line = laid.lines.last_mut().expect("the title was just pushed");
        push(line, "  ", theme.faint(), width);
        let from = text::line_width(line);
        let shown_now = header.is_some_and(|header| header.view == view);
        let ink = match several && shown_now {
            true => theme.text(),
            false => theme.muted(),
        };
        push(line, words, ink, width);
        let to = text::line_width(line);
        if several && !shown_now {
            laid.spots.push((
                laid.lines.len() - 1,
                (from, to),
                Click::Do(TermIntent::Act(Act::Review(
                    chat.clone(),
                    ReviewAct::View(view),
                ))),
            ));
        }
    }
    if let Some(header) = header.filter(|header| header.files > 0 && shown.round.is_none()) {
        let line = laid.lines.last_mut().expect("the title was just pushed");
        push(
            line,
            format!("  {} of {} read", header.read, header.files),
            theme.muted(),
            width,
        );
    }
    laid.push(Line::from(Span::raw(" ".repeat(LEFT))));
    if let Some(page) = &shown.page {
        laid.offer("refresh", &page.refresh, width, theme);
        laid.offer("start over", &page.start_over, width, theme);
        laid.offer("send comments", &page.to_message, width, theme);
    }
    laid.offer("discard drafts", &shown.discard, width, theme);
    if let Some(round) = &shown.round {
        laid.offer("the review now", &round.to_review, width, theme);
    }
    if let Some(question) = &shown.question {
        let (words, comments, confirm, cancel) = match question {
            ReviewQuestion::Discard {
                comments,
                confirm,
                cancel,
            } => ("Discard", comments, confirm, cancel),
            ReviewQuestion::StartOver {
                comments,
                confirm,
                cancel,
            } => ("Start over and discard", comments, confirm, cancel),
        };
        laid.say(
            &format!(
                "{words} {}? This can’t be undone.",
                counted(*comments, "draft")
            ),
            theme.warning(),
            width,
        );
        laid.push(Line::from(Span::raw(" ".repeat(LEFT))));
        laid.offer("yes", confirm, width, theme);
        laid.offer("no", cancel, width, theme);
    }
    if let Some(trouble) = &shown.trouble {
        laid.say(
            &format!(
                "That did not work: {}",
                super::words::not_done(&trouble.why)
            ),
            theme.error(),
            width,
        );
    }
    let banners = shown
        .page
        .as_ref()
        .map(|page| page.banners.as_slice())
        .or_else(|| shown.round.as_ref().map(|round| round.banners.as_slice()))
        .unwrap_or_default();
    for banner in banners {
        laid.lines.extend(banner_lines(banner, width, theme));
    }
    laid.push(Line::default());
}

/// What is said in place of the rows: the text of a round that is gone,
/// that the review is being opened, or that there is nothing in it.
fn said(shown: &ReviewShown, pane: &ChatPane) -> Option<Vec<(String, Style)>> {
    let theme_free = |words: &str| (words.to_owned(), Style::default());
    if let Some(round) = &shown.round {
        if let Some(text) = &round.text {
            let why = match round.why {
                Some(TextInstead::Unreachable) => {
                    "The agent's device can't be reached and none of this round was loaded, so \
                     this is what the agent read."
                }
                _ => {
                    "The agent's device no longer holds this round, so this is what the agent read."
                }
            };
            let mut said = vec![theme_free(why), theme_free("")];
            said.extend(text.lines().map(theme_free));
            return Some(said);
        }
        if round.opening {
            return Some(vec![theme_free("Reading the round…")]);
        }
    }
    let page = shown.page.as_ref()?;
    if page.opening {
        return Some(vec![theme_free("Opening the review…")]);
    }
    if pane.review.iter().next().is_some() {
        return None;
    }
    Some(match page.empty {
        Some(ReviewEmpty::Nothing) => {
            vec![theme_free("Nothing to review: no changes and no comments.")]
        }
        Some(ReviewEmpty::NothingSince) => {
            vec![theme_free("Nothing changed since your last review.")]
        }
        None => Vec::new(),
    })
}

fn draws(pane: &ChatPane, shown: &ReviewShown, width: usize, theme: Theme) -> Draw {
    let digits = pane
        .review
        .iter()
        .filter_map(|row| match &row.of {
            ReviewRowOf::Line(line) => line.new_line.or(line.old_line),
            _ => None,
        })
        .max()
        .unwrap_or(0)
        .to_string()
        .len()
        .max(4);
    let header = shown.page.as_ref().and_then(|page| page.header.as_ref());
    Draw {
        width,
        digits,
        // The bar, the number, a space, the sign and a space.
        gutter: LEFT + digits + 3,
        theme,
        round: shown.round.is_some(),
        since_rounds: header
            .is_some_and(|header| header.view == ReviewView::All && header.rounds > 0),
    }
}

/// The comment being written, under its row: its words with the caret,
/// what becomes of it, and its controls. Answers where the caret is.
fn write(
    laid: &mut Laid,
    view: &app_core::review::ReviewWritingView,
    words: Option<&str>,
    caret: Option<usize>,
    draw: &Draw,
    theme: Theme,
) -> (usize, usize) {
    let indent = draw.gutter;
    let width = draw.width;
    let placeholder = match (&view.of, view.first) {
        (WrittenOf::Draft, _) => "change the draft; empty deletes it",
        (_, None) => "a comment for the agent on this file",
        (_, Some(_)) => "a comment for the agent on these lines",
    };
    let words = words.unwrap_or_default();
    let room = width.saturating_sub(indent + RIGHT + 2).max(4);
    let mut at = (laid.lines.len(), indent + 2);
    if words.is_empty() {
        let mut line = Line::from(Span::raw(" ".repeat(indent)));
        push(&mut line, "▎ ", theme.attention(), width);
        push(&mut line, placeholder, theme.faint(), width);
        laid.push(line);
    } else {
        let caret = caret.unwrap_or(words.chars().count());
        let mut seen = 0;
        for (index, part) in text::wrap(words, room).into_iter().enumerate() {
            let count = part.chars().count();
            if caret >= seen && caret <= seen + count {
                let before: String = part.chars().take(caret - seen).collect();
                at = (laid.lines.len(), indent + 2 + text::str_width(&before));
            }
            seen += count + usize::from(index > 0 || words.contains(' '));
            let mut line = Line::from(Span::raw(" ".repeat(indent)));
            push(&mut line, "▎ ", theme.attention(), width);
            push(&mut line, part, theme.text(), width);
            laid.push(line);
        }
    }
    if let Some(failed) = &view.failed {
        let mut line = Line::from(Span::raw(" ".repeat(indent + 2)));
        push(
            &mut line,
            format!("not saved: {}", super::words::not_done(failed)),
            theme.error(),
            width,
        );
        laid.push(line);
    }
    if view.lost {
        let mut line = Line::from(Span::raw(" ".repeat(indent + 2)));
        push(
            &mut line,
            "the lines it was on are gone",
            theme.warning(),
            width,
        );
        laid.push(line);
    }
    laid.push(Line::from(Span::raw(" ".repeat(indent + 2))));
    laid.offer("save", &view.save, width, theme);
    laid.offer("cancel", &view.cancel, width, theme);
    laid.offer("delete", &view.delete, width, theme);
    at
}

/// A row as drawn, with what a click on it does.
struct Drawn {
    lines: Vec<Line<'static>>,
    hit: Option<ReviewAct>,
}

/// How rows are drawn at one width.
struct Draw {
    width: usize,
    digits: usize,
    gutter: usize,
    theme: Theme,
    /// All changes, after a round has been sent: a file says when it
    /// changed since then.
    since_rounds: bool,
    /// A sent round: its files are where its comments are, not the change
    /// as it stands, so a head says nothing of how the file changes now.
    round: bool,
}

impl Draw {
    fn bar(&self, selected: bool) -> Span<'static> {
        if selected {
            Span::styled(" ▌", self.theme.attention())
        } else {
            Span::raw("  ")
        }
    }

    fn row(&self, at: usize, row: &ReviewRow, selected: bool) -> Drawn {
        let quiet = |words: &str| {
            let mut line = self.bar(selected).into();
            text::pad_to(&mut line, self.gutter);
            push(&mut line, words, self.theme.faint(), self.width);
            vec![line]
        };
        let (lines, hit) = match &row.of {
            ReviewRowOf::File(head) => {
                let mut lines = Vec::new();
                if at > 0 {
                    lines.push(Line::default());
                }
                lines.push(self.head(head, selected, None));
                let fold = ReviewAct::Fold {
                    path: head.path.clone(),
                    folded: !head.folded,
                };
                (lines, Some(fold))
            }
            ReviewRowOf::Line(line) => (
                self.code(line, selected),
                Some(ReviewAct::Tap(row.key.clone())),
            ),
            ReviewRowOf::Break(gap) => {
                let open = offer(gap).map(|(lines, _)| ReviewAct::Lines {
                    path: gap.path.clone(),
                    start: lines.start,
                    end: lines.end,
                });
                (vec![self.gap(gap, selected)], open)
            }
            ReviewRowOf::Comment(comment) => {
                let hit = match comment.folded || matches!(comment.at, ReviewCommentAt::Outdated) {
                    true => Some(ReviewAct::Toggle(comment.id.clone())),
                    false => None,
                };
                (self.comment(comment, selected), hit)
            }
            ReviewRowOf::Loading { .. } => (quiet("loading…"), None),
            ReviewRowOf::NoLines { why, .. } => {
                let words = match why {
                    ReviewNoLines::Binary => "a binary file: no lines to show",
                    ReviewNoLines::TooLarge => "too large a change to show here",
                };
                (quiet(words), None)
            }
        };
        Drawn { lines, hit }
    }

    /// The columns from the bar to the right margin, on a surface of their
    /// own.
    fn on_surface(&self, line: &mut Line<'static>) {
        if let Some(surface) = self.theme.row_surface() {
            text::fill(line, surface, self.width.saturating_sub(RIGHT - 1));
            for span in line.spans.iter_mut().skip(1) {
                span.style = span.style.patch(surface);
            }
        }
    }

    /// A file's head: folded or open, its folder receding and its name
    /// bright until it is read, what is out of the ordinary about it, its
    /// counts, and whether it is read. Held at the top of the page, it says
    /// the functions the code under it is in, `scope`.
    fn head(
        &self,
        head: &ReviewFileHead,
        selected: bool,
        scope: Option<&[String]>,
    ) -> Line<'static> {
        let theme = self.theme;
        let mut right: Runs = Vec::new();
        if head.in_change {
            right.extend(tool::counts(head.added, head.removed, theme));
        }
        if !self.round && head.in_change {
            let (mark, ink) = match head.read {
                true => ("✓", theme.bright()),
                false => ("·", theme.muted()),
            };
            right.push((format!("  {mark} "), ink));
        }
        let right_width: usize = right.iter().map(|(words, _)| text::str_width(words)).sum();
        let end = self.width.saturating_sub(RIGHT);
        let room = end.saturating_sub(right_width + 1);

        let mut line = Line::from(self.bar(selected));
        push(
            &mut line,
            if head.folded { "▸ " } else { "▾ " },
            theme.muted(),
            room,
        );
        let (folder, name) = match head.path.rsplit_once('/') {
            Some((folder, name)) => (format!("{folder}/"), name),
            None => (String::new(), head.path.as_str()),
        };
        // A long folder is cut at its start, as the name says most.
        let left = room.saturating_sub(text::line_width(&line) + text::str_width(name));
        push(&mut line, text::tail(&folder, left), theme.muted(), room);
        let ink = if head.read {
            theme.muted()
        } else {
            theme.bright()
        };
        push(&mut line, name, ink, room);
        if let Some(scope) = scope {
            if !scope.is_empty() {
                let words = scope.join(" › ");
                let left = room.saturating_sub(text::line_width(&line) + 3);
                // The innermost says the most when they do not all fit.
                let words = match text::str_width(&words) > left {
                    true => scope.last().cloned().unwrap_or_default(),
                    false => words,
                };
                push(&mut line, format!(" › {words}"), theme.muted(), room);
            }
        } else {
            let said = self.said_of(head);
            for (words, ink) in said {
                push(&mut line, "  ", theme.faint(), room);
                push(&mut line, words, ink, room);
            }
        }
        text::pad_to(&mut line, end.saturating_sub(right_width));
        for (words, ink) in right {
            push(&mut line, words, ink, end);
        }
        self.on_surface(&mut line);
        line
    }

    /// What is out of the ordinary about a file.
    fn said_of(&self, head: &ReviewFileHead) -> Runs {
        let theme = self.theme;
        let mut said: Runs = Vec::new();
        if let Some(old) = &head.old_path {
            said.push((format!("was {old}"), theme.faint()));
        }
        match head.status {
            app_core::FileStatus::Added => said.push(("new".into(), theme.faint())),
            app_core::FileStatus::Deleted => said.push(("deleted".into(), theme.faint())),
            _ => {}
        }
        if head.binary {
            said.push(("binary".into(), theme.faint()));
        }
        for flag in &head.flags {
            let words = match flag {
                ReviewFileFlag::Generated => "generated",
                ReviewFileFlag::Lockfile => "lock file",
                ReviewFileFlag::Vendored => "vendored",
                ReviewFileFlag::Large => "large",
            };
            said.push((words.into(), theme.faint()));
        }
        if head.comments > 0 {
            said.push((counted(head.comments, "comment"), theme.attention()));
        }
        if self.round {
            // Nothing of how the file changes now.
        } else if !head.in_change {
            said.push(("no longer changed".into(), theme.faint()));
        } else if self.since_rounds && head.changed_since_last {
            said.push(("changed since your last review".into(), theme.faint()));
        }
        said
    }

    /// Lines left out: which way they can be shown, what the code beside
    /// them is in, and what Enter shows of them.
    fn gap(&self, gap: &ReviewBreak, selected: bool) -> Line<'static> {
        let (theme, digits) = (self.theme, self.digits);
        let arrows = match (&gap.all, &gap.down, &gap.up) {
            (Some(_), ..) => "↕",
            (None, Some(_), Some(_)) => "↓↑",
            (None, Some(_), None) => "↓",
            (None, None, _) => "↑",
        };
        let offer = match gap.loading {
            true => "loading…".to_owned(),
            false => offer(gap).map(|(_, words)| words).unwrap_or_default(),
        };
        let end = self.width.saturating_sub(RIGHT);
        let offer_at = end.saturating_sub(text::str_width(&offer) + 1);
        let mut line = Line::from(self.bar(selected));
        push(
            &mut line,
            format!("{arrows:>digits$}   "),
            theme.muted(),
            self.width,
        );
        let left = offer_at.saturating_sub(text::line_width(&line) + 2);
        let whole = gap.scope.join(" › ");
        let words = match gap.scope.last() {
            None if gap.all.is_some() => String::new(),
            None => counted(gap.hidden, "line"),
            Some(last) if text::str_width(&whole) > left => last.clone(),
            Some(_) => whole,
        };
        push(
            &mut line,
            text::expand_tabs(&words),
            theme.muted(),
            offer_at.saturating_sub(2),
        );
        text::pad_to(&mut line, offer_at);
        let ink = if selected {
            theme.text()
        } else {
            theme.muted()
        };
        push(&mut line, offer, ink, end);
        self.on_surface(&mut line);
        line
    }

    /// One line of code: its number, its sign, its words coloured as the
    /// host highlighted them, the words that changed from its partner
    /// heavier; a commented line's number in the attention ink. A long one
    /// wraps under its own indentation.
    fn code(&self, code: &ReviewCodeLine, selected: bool) -> Vec<Line<'static>> {
        let (theme, digits) = (self.theme, self.digits);
        let end = self.width.saturating_sub(RIGHT);
        let (sign, base) = self.side(code.kind);
        let number = match code.new_line.or(code.old_line) {
            Some(number) => format!("{number:>digits$} "),
            None => " ".repeat(digits + 1),
        };
        let ink = if code.commented {
            theme.attention()
        } else {
            theme.muted()
        };
        let room = end.saturating_sub(self.gutter);
        let (indent, parts) = code::wrapped(self.runs(code, base), room);
        parts
            .into_iter()
            .enumerate()
            .map(|(at, part)| {
                let mut line = Line::from(self.bar(selected));
                if at == 0 {
                    line.spans.push(Span::styled(number.clone(), ink));
                    line.spans.push(Span::styled(format!("{sign} "), base));
                } else {
                    line.spans.push(Span::raw(" ".repeat(digits + 1)));
                    line.spans.push(Span::styled(" ".repeat(2 + indent), base));
                }
                line.spans.extend(
                    part.into_iter()
                        .map(|(words, style)| Span::styled(words, style)),
                );
                if code.kind != LineKind::Context {
                    text::fill(&mut line, base, end);
                }
                line
            })
            .collect()
    }

    fn side(&self, kind: LineKind) -> (char, Style) {
        match kind {
            LineKind::Added => ('+', self.theme.diff_added()),
            LineKind::Removed => ('-', self.theme.diff_removed()),
            LineKind::Context => (' ', self.theme.diff_context()),
        }
    }

    /// A line's words in their inks, tabs widened.
    fn runs(&self, code: &ReviewCodeLine, base: Style) -> Runs {
        let ink = |kind: TokenKind, changed: bool| {
            let style = self.theme.syntax_on_diff(base, kind);
            match changed {
                true => style.add_modifier(Modifier::BOLD),
                false => style,
            }
        };
        code::widened(
            code.run_slices()
                .into_iter()
                .map(|(words, kind, changed)| (words.to_owned(), ink(kind, changed)))
                .collect(),
        )
    }

    /// A comment under its lines: a rail in the attention ink for a draft
    /// and the muted one for a sent comment, a line saying which it is and
    /// where it sits, the code it was written on when that is not drawn
    /// above it, then its words. An outdated comment folds to one line.
    fn comment(&self, comment: &ReviewCommentRow, selected: bool) -> Vec<Line<'static>> {
        let (theme, width) = (self.theme, self.width.saturating_sub(RIGHT));
        let indent = self.gutter;
        let rail = match comment.state {
            ReviewCommentState::Draft => theme.attention(),
            ReviewCommentState::Sent { .. } => theme.muted(),
        };
        let lead = |selected: bool| {
            let mut line = Line::from(self.bar(selected));
            line.spans.push(Span::raw(" ".repeat(indent - 2)));
            push(&mut line, "▎ ", rail, width);
            line
        };
        let mut about: Vec<(String, ratatui::style::Style)> = vec![match comment.state {
            ReviewCommentState::Draft => ("Draft".into(), theme.attention()),
            ReviewCommentState::Sent { round } => (format!("Sent in round {round}"), theme.muted()),
        }];
        match comment.at {
            ReviewCommentAt::Lines { start, end } if !comment.snippet.is_empty() => {
                about.push((lines_words(start, end), theme.faint()));
            }
            ReviewCommentAt::Lines { .. } => {}
            ReviewCommentAt::File => about.push(("on the file".into(), theme.faint())),
            ReviewCommentAt::Outdated => about.push(("outdated".into(), theme.warning())),
        }
        if comment.changed_near {
            about.push(("the code near it changed".into(), theme.warning()));
        }
        if !comment.scope.is_empty() && !comment.snippet.is_empty() {
            about.push((format!("in {}", comment.scope.join(" › ")), theme.faint()));
        }
        let mut head = lead(selected);
        if comment.folded {
            push(&mut head, "▸ ", theme.muted(), width);
        }
        for (at, (words, ink)) in about.into_iter().enumerate() {
            if at > 0 {
                push(&mut head, " · ", theme.faint(), width);
            }
            push(&mut head, words, ink, width);
        }
        if comment.folded {
            let first = text::first_line(&comment.text);
            push(&mut head, " · ", theme.faint(), width);
            push(&mut head, first, theme.text(), width);
            return vec![head];
        }
        let mut lines = vec![head];
        for code in &comment.snippet {
            let (sign, base) = self.side(code.kind);
            let mut line = lead(selected);
            push(&mut line, format!("{sign} "), base, width);
            text::push_runs(&mut line, &self.runs(code, base), width);
            lines.push(line);
        }
        let room = width.saturating_sub(indent + 3).max(1);
        for part in text::wrap(&comment.text, room) {
            let mut line = lead(selected);
            push(&mut line, part, theme.text(), width);
            lines.push(line);
        }
        lines
    }
}

/// A banner: a mark, what it says, and the key that acts on it.
fn banner_lines(banner: &ReviewBanner, width: usize, theme: Theme) -> Vec<Line<'static>> {
    let (words, ink, key): (String, _, Option<(&str, &str)>) = match banner {
        ReviewBanner::ChangedSinceYouStarted => (
            "Changed since you started. Refreshing moves your drafts to the code as it is now."
                .into(),
            theme.warning(),
            Some(("r", "refresh")),
        ),
        ReviewBanner::ChangedSince => (
            "The agent changed code since this snapshot.".into(),
            theme.warning(),
            Some(("r", "refresh")),
        ),
        ReviewBanner::MovedDrafts { count } => (
            format!(
                "Refreshing moved {}; any whose lines were edited are now on their files.",
                counted(*count, "draft")
            ),
            theme.muted(),
            None,
        ),
        ReviewBanner::MergeUnderway => (
            "A merge or rebase was under way: conflicted files hold their markers.".into(),
            theme.warning(),
            None,
        ),
        ReviewBanner::NotARepository => (
            "This agent's folder isn't a git repository, so it has no review.".into(),
            theme.muted(),
            None,
        ),
        ReviewBanner::RoundGone => (
            "The round's snapshot is gone from the agent's device: its comments show with \
             the code saved with them."
                .into(),
            theme.muted(),
            None,
        ),
        ReviewBanner::SnapshotFailed { message } => (
            format!("Couldn't take a snapshot of the working tree: {message}"),
            theme.error(),
            Some(("r", "try again")),
        ),
        ReviewBanner::Unreachable => (
            "This agent's device can't be reached: what was loaded still reads, and comments \
             can't be saved until it's back."
                .into(),
            theme.warning(),
            None,
        ),
    };
    let room = width.saturating_sub(6).max(1);
    let mut lines = Vec::new();
    for (at, part) in text::wrap(&words, room).into_iter().enumerate() {
        let mut line = Line::from(Span::raw("  "));
        push(&mut line, if at == 0 { "● " } else { "  " }, ink, width);
        push(&mut line, part, theme.text(), width);
        lines.push(line);
    }
    if let Some((key, action)) = key
        && let Some(last) = lines.last_mut()
        && text::line_width(last) + 4 + key.len() + action.len() <= width
    {
        push(last, "  ", theme.faint(), width);
        push(last, key, theme.emphasis(), width);
        push(last, format!(" {action}"), theme.faint(), width);
    }
    lines
}

/// "line 41", "lines 41–42".
fn lines_words(start: u32, end: u32) -> String {
    if start == end {
        format!("line {start}")
    } else {
        format!("lines {start}–{end}")
    }
}

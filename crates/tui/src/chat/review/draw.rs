//! The review page and its map as drawn.

use ratatui::layout::Position;
use ratatui::style::{Modifier, Style};
use ui_view::{
    ReviewBanner, ReviewCodeLine, ReviewEmpty, ReviewFileFlag, ReviewNoLines, TokenKind,
};

use super::map::MapRow;
use super::*;
use crate::chat::composer::editor_lines;
use crate::chat::tool::{self, LEFT, Place, RIGHT};
use crate::code::{self, Runs};
use crate::text::push;

/// What the body shows when there are no rows: words alone.
type Said = Vec<Line<'static>>;

impl Page {
    /// Paints the page, its map, or both where they fit.
    pub(crate) fn draw(&mut self, paint: &mut Paint<'_>, place: Place, theme: Theme) {
        self.spots.clear();
        let parts = place.parts(paint, self.listing, true, theme);
        self.stream_area = Rect::default();
        self.stream_gutters.clear();
        if let Some(part) = parts.page {
            let controls = parts.list.is_none().then_some(&place);
            self.draw_page(paint, part, controls, place.keys, theme);
        }
        if let Some(part) = parts.list {
            self.draw_map(paint, part, &place, theme);
        }
        if let Some(asking) = &self.asking {
            asking.draw(paint, place.area, theme);
        }
    }

    fn draw_page(
        &mut self,
        paint: &mut Paint<'_>,
        part: Rect,
        controls: Option<&Place>,
        keys: bool,
        theme: Theme,
    ) {
        let width = usize::from(part.width);
        let mut lines = vec![self.title(part, controls, keys && !self.listing, theme)];
        lines.push(Line::default());
        for banner in &self.page.banners {
            lines.extend(banner_lines(banner, width, theme));
        }
        if !self.page.banners.is_empty() {
            lines.push(Line::default());
        }
        let top = lines.len().min(usize::from(part.height));
        let body = Rect {
            y: part.y + top as u16,
            height: part.height - top as u16,
            ..part
        };
        let room = usize::from(body.height);
        self.height = room;
        self.stream_area = body;
        if let Some(said) = self.said(width, theme) {
            self.scroll = self.scroll.min(said.len().saturating_sub(room));
            lines.extend(said.into_iter().skip(self.scroll).take(room));
            self.stream_gutters = vec![0; room];
            return tool::lay(paint, part, lines);
        }
        let draw = self.draws(width, theme);
        if self.laid.as_ref().is_none_or(|laid| laid.width != width) {
            let heights = (0..self.page.rows.len())
                .map(|at| draw.row(at, &self.page.rows[at], false).lines.len() as u16)
                .collect();
            self.laid = Some(Laid {
                width,
                heights,
                digits: draw.digits,
            });
            self.keep_screen_line();
        }
        let mut starts = self.laid.as_ref().map(Laid::starts).unwrap_or_default();
        // The comment being written opens under its row and moves the rest
        // down.
        let editor = self.editor(&draw);
        if let Some((under, editor, _)) = &editor {
            for start in &mut starts[under + 1..] {
                *start += editor.len();
            }
        }
        self.follow(&starts, editor.is_some());
        let end = self.scroll + room;
        let (first, last) = self.selected();
        let mut gutters = Vec::with_capacity(room);
        let from = starts
            .partition_point(|start| *start <= self.scroll)
            .saturating_sub(1);
        let mut at_line = starts.get(from).copied().unwrap_or(0);
        let mut spots = Vec::new();
        for at in from..self.page.rows.len() {
            if at_line >= end {
                break;
            }
            let row = &self.page.rows[at];
            let lit = keys && !self.listing && (first..=last).contains(&at);
            let drawn = draw.row(at, row, lit);
            let blank = usize::from(matches!(row.of, ReviewRowOf::File(_)) && at > 0);
            let mut all = drawn.lines;
            let own = all.len();
            if let Some((under, editor, _)) = &editor
                && *under == at
            {
                all.extend(editor.iter().cloned());
            }
            for (index, line) in all.into_iter().enumerate() {
                if at_line < self.scroll || at_line >= end {
                    at_line += 1;
                    continue;
                }
                let y = lines.len();
                if index >= blank && index < own {
                    spots.push((y, (0, width), drawn.hit.clone()));
                    if let ReviewRowOf::File(head) = &row.of {
                        spots.extend(self.read_spot(y, head, width));
                    }
                }
                gutters.push(if drawn.code { draw.gutter as u16 } else { 0 });
                lines.push(line);
                at_line += 1;
            }
        }
        gutters.resize(room, 0);
        // The head of the file being read stays at the top, and says which
        // function the code under it is in.
        let sticky = (self.head_of(from)).filter(|(head, _)| {
            let start = starts[*head] + usize::from(*head > 0);
            start < self.scroll
        });
        if let Some((at, head)) = sticky {
            let head = head.clone();
            let scope = self.scope_from(from, &starts);
            if let Some(line) = lines.get_mut(top) {
                *line = draw.head(&head, false, Some(&scope));
                gutters[0] = 0;
                spots.push((top, (0, width), Hit::Head(at)));
                spots.extend(self.read_spot(top, &head, width));
            }
        }
        for (row, columns, hit) in spots {
            self.spots.push(part, row, columns, hit);
        }
        self.stream_gutters = gutters;
        tool::lay(paint, part, lines);
        if let Some((under, _, Some((line, col)))) = editor {
            let line = starts[under + 1] - editor_height(&starts, under, &self.laid) + line;
            if keys && (self.scroll..end).contains(&line) {
                paint.set_cursor_position(Position::new(
                    part.x + (col.min(width.saturating_sub(1))) as u16,
                    body.y + (line - self.scroll) as u16,
                ));
            }
        }
    }

    /// A file's tick, which marks it read.
    fn read_spot(
        &self,
        row: usize,
        head: &ReviewFileHead,
        width: usize,
    ) -> Option<(usize, (usize, usize), Hit)> {
        let end = width.saturating_sub(RIGHT);
        (self.round.is_none() && head.in_change)
            .then(|| (row, (end - 3, end), Hit::Read(head.path.clone())))
    }

    /// The rows were laid out again: the cursor's keeps its line on screen.
    fn keep_screen_line(&mut self) {
        let Some(starts) = self.laid.as_ref().map(Laid::starts) else {
            return;
        };
        if let Some(end) = starts.get(self.cursor + 1) {
            self.scroll = (end - self.lines_of_row(self.cursor)).saturating_sub(self.screen);
        }
    }

    /// Scrolls so the cursor's row shows, under the file's head unless it is
    /// one, with the comment being written below it.
    fn follow(&mut self, starts: &[usize], writing: bool) {
        let total = starts.last().copied().unwrap_or(0);
        if let Some(end) = starts.get(self.cursor + 1).copied() {
            let editor = match writing {
                true => {
                    end - starts[self.cursor]
                        - usize::from(
                            self.laid
                                .as_ref()
                                .map_or(0, |laid| laid.heights[self.cursor]),
                        )
                }
                false => 0,
            };
            let first = end - editor - self.lines_of_row(self.cursor);
            let head = self.heads.binary_search(&self.cursor).is_ok();
            let above = usize::from(!head);
            if std::mem::take(&mut self.high) {
                self.scroll = first.saturating_sub(if head { 0 } else { 4 });
            }
            let (from, _) = self.selected();
            let first_of_range = starts[from + 1].min(first);
            if first < self.scroll + above {
                self.scroll = first.saturating_sub(above);
            } else if end > self.scroll + self.height {
                let most = if writing {
                    first_of_range.min(first)
                } else {
                    first
                };
                self.scroll = (end - self.height).min(most.saturating_sub(above));
            }
            self.scroll = self.scroll.min(total.saturating_sub(self.height));
            self.screen = first.saturating_sub(self.scroll);
        }
    }

    /// The functions around the first code on screen under the sticky head.
    fn scope_from(&self, from: usize, starts: &[usize]) -> Vec<String> {
        let Some((_, head)) = self.head_of(from) else {
            return Vec::new();
        };
        let under = starts
            .partition_point(|start| *start <= self.scroll + 1)
            .saturating_sub(1);
        let scope = (self.page.rows.iter().skip(under)).find_map(|row| match &row.of {
            ReviewRowOf::Line(line) => Some(line.scope.filter(|_| line.path == head.path)),
            ReviewRowOf::File(_) => Some(None),
            _ => None,
        });
        scope
            .flatten()
            .and_then(|at| head.scopes.get(at as usize))
            .map(|scope| scope.labels.clone())
            .unwrap_or_default()
    }

    /// "Review  Since main", how many files are read, and the controls when
    /// the map is not beside it to carry them.
    fn title(
        &mut self,
        part: Rect,
        controls: Option<&Place>,
        keys: bool,
        theme: Theme,
    ) -> Line<'static> {
        let width = usize::from(part.width);
        let end = width.saturating_sub(controls.map_or(RIGHT, Place::controls_width));
        let mut line = Line::from(Span::raw(" ".repeat(LEFT)));
        let ink = if keys { theme.bright() } else { theme.text() };
        let mut right = String::new();
        let mut views = Vec::new();
        let name = match &self.round {
            Some(round) => {
                if let Some(header) = self.header().filter(|_| round.gone.is_none()) {
                    right = counted(header.sent, "comment");
                }
                format!("Review, round {}", round.number)
            }
            None => "Review".to_owned(),
        };
        if let Some(header) = self.header().filter(|_| self.round.is_none()) {
            if header.files > 0 {
                right = format!("{} of {} read", header.read, header.files);
            }
            views = header.views.iter().map(|tab| tab.view).collect();
            if views.is_empty() {
                views.push(header.view);
            }
        }
        let shown = self.view();
        let base = self
            .header()
            .map(|header| header.base_branch.clone())
            .unwrap_or_default();
        // The counts go first when there is no room for both.
        let names: Vec<String> = views
            .iter()
            .map(|view| match view {
                ReviewView::SinceLast => "Since last review".to_owned(),
                ReviewView::All if base.is_empty() => "Uncommitted".to_owned(),
                ReviewView::All => format!("Since {base}"),
            })
            .collect();
        let left = LEFT
            + name.len()
            + names
                .iter()
                .map(|name| 2 + text::str_width(name))
                .sum::<usize>();
        let room = match end.checked_sub(text::str_width(&right) + 2) {
            Some(room) if left <= room => room,
            _ => {
                right.clear();
                end
            }
        };
        push(&mut line, name, ink, room);
        let several = views.len() > 1;
        for (view, name) in views.into_iter().zip(names) {
            push(&mut line, "  ", theme.faint(), room);
            let from = text::line_width(&line);
            let ink = match several && view == shown {
                true => theme.text(),
                false => theme.muted(),
            };
            push(&mut line, name, ink, room);
            if several {
                let to = text::line_width(&line);
                self.spots.push(part, 0, (from, to), Hit::View(view));
            }
        }
        if !right.is_empty() {
            text::pad_to(&mut line, end - text::str_width(&right));
            push(&mut line, right, theme.muted(), end);
        }
        if let Some(place) = controls {
            let spots = place.controls(&mut line, width, (Hit::Size, Hit::Close), theme);
            for (columns, hit) in spots {
                self.spots.push(part, 0, columns, hit);
            }
        }
        line
    }

    /// What is said in place of the rows: the text of a round that is gone,
    /// that the review is being opened, or that there is nothing in it.
    fn said(&self, width: usize, theme: Theme) -> Option<Said> {
        let room = width.saturating_sub(LEFT + RIGHT).max(1);
        let say = |words: &str, ink: Style| -> Said {
            text::wrap(words, room)
                .into_iter()
                .map(|part| {
                    let mut line = Line::from(Span::raw(" ".repeat(LEFT)));
                    push(&mut line, part, ink, width);
                    line
                })
                .collect()
        };
        if let Some(text) = self.gone() {
            let why = if self.round.as_ref().is_some_and(|round| round.unreachable) {
                "The agent's device can't be reached and none of this round was loaded, so this \
                 is what the agent read."
            } else {
                "The agent's device no longer holds this round, so this is what the agent read."
            };
            let mut lines = say(why, theme.muted());
            lines.push(Line::default());
            lines.extend(text.lines().flat_map(|line| say(line, theme.text())));
            return Some(lines);
        }
        if self.page.opening {
            let words = match self.round {
                Some(_) => "Reading the round…",
                None => "Opening the review…",
            };
            return Some(say(words, theme.muted()));
        }
        if !self.page.rows.is_empty() {
            return None;
        }
        Some(match self.page.empty {
            Some(ReviewEmpty::Nothing) => say(
                "Nothing to review: no changes and no comments.",
                theme.muted(),
            ),
            Some(ReviewEmpty::NothingSince) => say(
                "Nothing changed since your last review. Press s for all changes.",
                theme.muted(),
            ),
            None => Vec::new(),
        })
    }

    fn draws(&self, width: usize, theme: Theme) -> Draw {
        let digits = match &self.laid {
            Some(laid) if laid.width == width => laid.digits,
            _ => self
                .page
                .rows
                .iter()
                .filter_map(|row| match &row.of {
                    ReviewRowOf::Line(line) => line.new_line.or(line.old_line),
                    _ => None,
                })
                .max()
                .unwrap_or(0)
                .to_string()
                .len()
                .max(4),
        };
        Draw {
            width,
            digits,
            // The bar, the number, a space, the sign and a space.
            gutter: LEFT + digits + 3,
            theme,
            round: self.round.is_some(),
            since_rounds: self
                .header()
                .is_some_and(|header| header.view == ReviewView::All && header.rounds > 0),
        }
    }

    /// The comment being written: the row it is under, its lines, and its
    /// cursor among them.
    #[allow(clippy::type_complexity)]
    fn editor(&self, draw: &Draw) -> Option<(usize, Vec<Line<'static>>, Option<(usize, usize)>)> {
        let composing = self.composing.as_ref()?;
        let under = self.row_index(&composing.under)?;
        let theme = draw.theme;
        let indent = draw.gutter;
        let placeholder = match (composing.editing, composing.whole_file) {
            (true, _) => "change the draft; empty deletes it",
            (false, true) => "a comment for the agent on this file",
            (false, false) => "a comment for the agent on these lines",
        };
        let room = draw.width.saturating_sub(indent + RIGHT).max(4);
        let (editor, at) = editor_lines(&composing.editor, placeholder, room, theme);
        let cursor = (!composing.saving).then_some((at.0, indent + at.1));
        let mut lines: Vec<Line<'static>> = editor
            .into_iter()
            .map(|mut line| {
                line.spans.insert(0, Span::raw(" ".repeat(indent)));
                line
            })
            .collect();
        let said = match (&composing.failed, composing.saving) {
            (Some(why), _) => Some((format!("not saved: {why}"), theme.error())),
            (None, true) => Some(("saving…".to_owned(), theme.faint())),
            (None, false) => None,
        };
        if let Some((words, ink)) = said {
            let mut line = Line::from(Span::raw(" ".repeat(indent + 2)));
            push(&mut line, words, ink, draw.width);
            lines.push(line);
        }
        Some((under, lines, cursor))
    }

    /// The map, or the search in its place.
    fn draw_map(&mut self, paint: &mut Paint<'_>, part: Rect, place: &Place, theme: Theme) {
        let width = usize::from(part.width);
        let room = width.saturating_sub(place.controls_width());
        let keys = place.keys && self.listing;
        let mut title = Line::from(Span::raw(" ".repeat(LEFT)));
        let mut cursor = None;
        if let Some(words) = &self.finding {
            push(&mut title, "/ ", theme.muted(), room);
            if words.is_empty() {
                cursor = Some(text::line_width(&title));
                push(
                    &mut title,
                    "files, functions, changed lines",
                    theme.faint(),
                    room,
                );
            } else {
                let shown = text::tail(words.text(), room.saturating_sub(LEFT + 3));
                push(&mut title, shown, theme.bright(), room);
                cursor = Some(text::line_width(&title));
            }
        } else {
            let ink = if keys { theme.bright() } else { theme.text() };
            push(&mut title, "Changes", ink, room);
        }
        for (columns, hit) in place.controls(&mut title, width, (Hit::Size, Hit::Close), theme) {
            self.spots.push(part, 0, columns, hit);
        }
        let mut lines = vec![title, Line::default()];
        let rows = self.map_rows();
        let height = usize::from(part.height).saturating_sub(lines.len());
        if !self.listing {
            self.map_to_here();
        }
        let shown = self.list.shown(rows.len(), height);
        if rows.is_empty() && self.finding.as_ref().is_some_and(|words| !words.is_empty()) {
            let mut line = Line::from(Span::raw(" ".repeat(LEFT)));
            push(&mut line, "Nothing matches.", theme.muted(), width);
            lines.push(line);
        }
        let scope = self.scope_here();
        for at in shown {
            let row = &rows[at];
            let mut line = self.map_line(row, width, &scope, theme);
            tool::lit(&mut line, at == self.list.row, keys, width, theme);
            let y = lines.len();
            if !matches!(row, MapRow::Folder(_) | MapRow::More(_)) {
                self.spots.push(part, y, (0, width), Hit::Map(at));
            }
            if let MapRow::File {
                path, opens: true, ..
            } = row
            {
                self.spots
                    .push(part, y, (1, LEFT + 2), Hit::Unfold(path.clone()));
            }
            lines.push(line);
        }
        tool::lay(paint, part, lines);
        if keys && let Some(x) = cursor {
            paint.set_cursor_position(Position::new(part.x + x as u16, part.y));
        }
    }

    /// The functions around the cursor, for the map to mark the one being
    /// read.
    fn scope_here(&self) -> Vec<String> {
        let (Some((_, head)), Some(row)) = (self.head_of(self.cursor), self.row()) else {
            return Vec::new();
        };
        match &row.of {
            ReviewRowOf::Line(line) => line
                .scope
                .and_then(|at| head.scopes.get(at as usize))
                .map(|scope| scope.labels.clone())
                .unwrap_or_default(),
            ReviewRowOf::Break(gap) => gap.scope.clone(),
            _ => Vec::new(),
        }
    }

    /// One row of the map, without the column its bar takes.
    fn map_line(
        &self,
        row: &MapRow,
        width: usize,
        scope: &[String],
        theme: Theme,
    ) -> Line<'static> {
        let end = width.saturating_sub(LEFT + RIGHT);
        let mut left: Runs = Vec::new();
        let mut right: Runs = Vec::new();
        match row {
            MapRow::Folder(folder) => {
                let name = if folder.is_empty() { "." } else { folder };
                left.push((text::tail(name, end), theme.faint()));
            }
            MapRow::File { path, open, opens } => {
                let Some(head) = self.file(path) else {
                    return Line::default();
                };
                let arrow = match (opens, open) {
                    (false, _) => "  ",
                    (true, true) => "▾ ",
                    (true, false) => "▸ ",
                };
                left.push((arrow.into(), theme.muted()));
                let name = path.rsplit('/').next().unwrap_or(path);
                let ink = match head.read || !head.in_change {
                    true => theme.muted(),
                    false => theme.text(),
                };
                left.push((name.to_owned(), ink));
                if head.comments > 0 {
                    left.push((
                        format!("  {}", counted(head.comments, "comment")),
                        theme.attention(),
                    ));
                }
                right = match head.read {
                    true => vec![("✓".into(), theme.muted())],
                    false => tool::counts(head.added, head.removed, theme),
                };
            }
            MapRow::Definition { path, entry } => {
                let Some(entry) = self.file(path).and_then(|head| head.outline.get(*entry)) else {
                    return Line::default();
                };
                let reading = self.here() == Some(path) && scope.starts_with(&entry.scope);
                let ink = match (entry.gone, reading) {
                    (true, _) => theme.muted(),
                    (_, true) => theme.bright(),
                    _ => theme.text(),
                };
                left.push(("    ".into(), theme.muted()));
                if !entry.word.is_empty() {
                    left.push((format!("{} ", entry.word), theme.muted()));
                }
                left.push((entry.name.clone(), ink));
                right = tool::counts(entry.added, entry.removed, theme);
            }
            MapRow::FoundFile(at) => {
                let found = &self.found.files[*at];
                left.extend(tool::found(&found.name, theme.text(), theme));
                left.push(("  ".into(), theme.muted()));
                left.extend(tool::found(&found.folder, theme.muted(), theme));
                right = tool::counts(found.added, found.removed, theme);
            }
            MapRow::FoundDefinition(at) => {
                let found = &self.found.definitions[*at];
                if !found.word.is_empty() {
                    left.push((format!("{} ", found.word), theme.muted()));
                }
                left.extend(tool::found(&found.name, theme.text(), theme));
                let file = found.path.rsplit('/').next().unwrap_or_default();
                left.push((format!("  {file}"), theme.muted()));
                right = tool::counts(found.added, found.removed, theme);
            }
            MapRow::FoundLine(at) => {
                let found = &self.found.lines[*at];
                left.push(match found.added {
                    true => ("+ ".into(), theme.ok()),
                    false => ("\u{2212} ".into(), theme.error()),
                });
                let mut runs = tool::found(&found.text, theme.text(), theme);
                if let Some((first, _)) = runs.first_mut() {
                    *first = first.trim_start().to_owned();
                }
                left.extend(runs);
            }
            MapRow::More(more) => left.push((format!("{more} more changed lines"), theme.faint())),
        }
        let right_width: usize = right.iter().map(|(words, _)| text::str_width(words)).sum();
        let room = match right_width {
            0 => end,
            wide => end.saturating_sub(wide + 1),
        };
        let mut line = Line::default();
        text::push_runs(&mut line, &left, room);
        if right_width > 0 {
            text::pad_to(&mut line, end.saturating_sub(right_width));
            text::push_runs(&mut line, &right, end);
        }
        line
    }

    /// The keys for where the person is, the most needed first.
    pub(crate) fn hints(&self, full: bool) -> Vec<(&'static str, String)> {
        let mut keys: Vec<(&'static str, String)> = Vec::new();
        let mut add = |key, words: &str| keys.push((key, words.to_owned()));
        if self.asking.is_some() {
            return Vec::new();
        }
        if self.gone().is_some() {
            add("j/k", "scroll");
            add("esc", "back");
            return keys;
        }
        if let Some(composing) = &self.composing {
            if !composing.saving {
                add("enter", "save the comment");
                add("ctrl+j", "new line");
            }
            add("esc", "cancel");
            return keys;
        }
        let size = if full { "beside the chat" } else { "full size" };
        if self.listing {
            add("enter", "go");
            if self.finding.is_some() {
                add("↑↓", "move");
                add("esc", "back");
                return keys;
            }
            add("l", "unfold");
            if self.round.is_none() {
                add("x", "read");
            }
            add("/", "find");
            add("h", "back to the code");
            add("f", size);
            return keys;
        }
        if self.mark.is_some() {
            add("j/k", "extend");
            add("c", "comment on the lines");
            add("esc", "clear");
            return keys;
        }
        let Some(header) = self.header() else {
            if self.round.is_none() {
                add("r", "try again");
            }
            add("esc", "back");
            return keys;
        };
        let round = self.round.is_some();
        if self.page.rows.is_empty() {
            if !round {
                add("r", "refresh");
            }
            add("f", size);
            if header.start_over {
                add("S", "start over");
            }
            add("esc", "back");
            return keys;
        }
        match self.row().map(|row| &row.of) {
            Some(ReviewRowOf::Break(gap)) if !gap.loading => {
                if let Some((_, words)) = offer(gap) {
                    add("enter", &words);
                }
                if gap.all.is_none() {
                    add("+", "a few more lines");
                }
                add("-", "only the changes");
                add("o", "whole file");
                add("f", size);
                add("esc", "back");
                return keys;
            }
            Some(ReviewRowOf::File(head)) => {
                add("enter", if head.folded { "open" } else { "fold" });
            }
            Some(ReviewRowOf::Comment(comment)) => {
                if comment.folded {
                    add("enter", "open");
                } else if comment.at == ReviewCommentAt::Outdated {
                    add("enter", "fold");
                } else if comment.state == ReviewCommentState::Draft && !round {
                    add("enter", "edit");
                }
                if !round {
                    add("d", "delete");
                }
            }
            _ => {}
        }
        add("J K", "change");
        add("[ ]", "file");
        if !round {
            let read = self.head_of(self.cursor).is_some_and(|(_, head)| head.read);
            if self.page.banners.iter().any(|banner| {
                matches!(
                    banner,
                    ReviewBanner::ChangedSince | ReviewBanner::ChangedSinceYouStarted
                )
            }) {
                add("r", "refresh");
            }
            add("x", if read { "unread" } else { "read" });
            if self.on_line() {
                add("v", "select");
            }
            add("c", "comment");
        }
        add("h", "list");
        add("/", "find");
        add("o", "whole file");
        if !round && header.drafts > 0 {
            add("w", "write message");
        }
        if header.views.len() > 1 {
            add(
                "s",
                match header.view {
                    ReviewView::All => "since last review",
                    ReviewView::SinceLast => "all changes",
                },
            );
        }
        add("f", size);
        if !round {
            if header.discard_drafts {
                add("D", "discard drafts");
            }
            if header.start_over {
                add("S", "start over");
            }
        }
        add("esc", "back");
        keys
    }
}

/// How many lines the comment being written takes under the row `under`.
fn editor_height(starts: &[usize], under: usize, laid: &Option<Laid>) -> usize {
    let row = laid
        .as_ref()
        .map_or(0, |laid| usize::from(laid.heights[under]));
    starts[under + 1] - starts[under] - row
}

/// A row as drawn.
struct Drawn {
    lines: Vec<Line<'static>>,
    hit: Hit,
    /// Code, whose gutter a copy leaves out.
    code: bool,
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
        let (lines, hit, code) = match &row.of {
            ReviewRowOf::File(head) => {
                let mut lines = Vec::new();
                if at > 0 {
                    lines.push(Line::default());
                }
                lines.push(self.head(head, selected, None));
                (lines, Hit::Open(at), false)
            }
            ReviewRowOf::Line(line) => (self.code(line, selected), Hit::Row(at), true),
            ReviewRowOf::Break(gap) => (vec![self.gap(gap, selected)], Hit::Open(at), false),
            ReviewRowOf::Comment(comment) => {
                let hit = match comment.folded {
                    true => Hit::Open(at),
                    false => Hit::Row(at),
                };
                (self.comment(comment, selected), hit, false)
            }
            ReviewRowOf::Loading { .. } => (quiet("loading…"), Hit::Row(at), false),
            ReviewRowOf::NoLines { why, .. } => {
                let words = match why {
                    ReviewNoLines::Binary => "a binary file: no lines to show",
                    ReviewNoLines::TooLarge => "too large a change to show here",
                };
                (quiet(words), Hit::Row(at), false)
            }
        };
        Drawn { lines, hit, code }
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
            ui_view::FileStatus::Added => said.push(("new".into(), theme.faint())),
            ui_view::FileStatus::Deleted => said.push(("deleted".into(), theme.faint())),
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

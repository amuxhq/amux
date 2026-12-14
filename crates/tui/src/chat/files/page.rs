//! The file being read: its name and place over a body that scrolls, opened
//! on the line it was opened at. Code is coloured and numbered, its changed
//! lines marked, and its long lines wrap under their own indentation; prose
//! is drawn as a reply is, or as its source.

use std::rc::Rc;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ui_view::{FileBody, FileLink, FileMarks, FilePage, LinesChanged};

use super::super::tool::{self, LEFT, RIGHT};
use crate::markdown::{LinkTo, markdown_lines};
use crate::text::{self, pad_to, push};
use crate::theme::Theme;

/// Lines of the file kept above the one it was opened at, so it is read in
/// its place.
const ABOVE: usize = 3;

#[derive(Debug)]
pub(super) struct FileView {
    link: FileLink,
    page: Option<FilePage>,
    /// Why the last read failed; the page read before it stays.
    failed: Option<String>,
    reading: bool,
    /// Prose as its source.
    source: bool,
    marks: Option<FileMarks>,
    scroll: usize,
    /// The body's height on the last frame, for paging.
    height: usize,
    /// The line it was opened at is still to be scrolled to.
    to_line: bool,
    /// The file's line the keys are on, from 0, where its lines are
    /// numbered; and where a range being selected started.
    cursor: usize,
    mark: Option<usize>,
    laid: Option<Laid>,
}

#[derive(Clone, Debug)]
struct Laid {
    width: usize,
    theme: Theme,
    body: Rc<Body>,
}

/// The file's lines as drawn at one width.
#[derive(Debug, Default)]
struct Body {
    lines: Vec<Line<'static>>,
    /// Columns at each line's start that are not the file's words.
    gutters: Vec<u16>,
    /// The links in prose: the line, its columns, and where it goes.
    links: Vec<(usize, (usize, usize), LinkTo)>,
    /// The drawn line each of the file's lines starts at, when numbered.
    starts: Vec<usize>,
}

/// What of the file is on screen.
pub(super) struct Shown {
    pub lines: Vec<Line<'static>>,
    pub gutters: Vec<u16>,
    pub links: Vec<(usize, (usize, usize), LinkTo)>,
}

impl FileView {
    pub fn open(link: FileLink) -> FileView {
        FileView {
            page: None,
            failed: None,
            reading: true,
            source: false,
            marks: None,
            scroll: 0,
            height: 0,
            to_line: true,
            cursor: link.line.map_or(0, |line| line.saturating_sub(1) as usize),
            mark: None,
            link,
            laid: None,
        }
    }

    pub fn link(&self) -> &FileLink {
        &self.link
    }

    pub fn page(&self) -> Option<&FilePage> {
        self.page.as_ref()
    }

    /// Where it is on its device, once it was read.
    pub fn path(&self) -> Option<&str> {
        self.page.as_ref().map(|page| page.path.as_str())
    }

    pub fn read(&mut self, read: Result<FilePage, String>) {
        self.reading = false;
        self.laid = None;
        match read {
            Ok(page) => {
                self.page = Some(page);
                self.failed = None;
            }
            Err(why) => self.failed = Some(why),
        }
    }

    /// What to read to have it as it is now.
    pub fn again(&mut self) -> FileLink {
        self.reading = true;
        if let Some(page) = &self.page {
            // Where it was found, wherever the link it came from leads now.
            self.link.path = page.path.clone();
        }
        self.link.clone()
    }

    pub fn mark(&mut self, marks: &FileMarks) {
        if self.marks.as_ref() != Some(marks) {
            self.marks = Some(marks.clone());
            self.laid = None;
        }
    }

    /// The wheel: the keys' line stays on screen.
    pub fn scroll_by(&mut self, lines: isize) {
        self.to_line = false;
        self.scroll = self.scroll.saturating_add_signed(lines);
        if let Some(laid) = &self.laid {
            let most = laid.body.lines.len().saturating_sub(self.height);
            self.scroll = self.scroll.min(most);
            let starts = &laid.body.starts;
            if let (Some((first, _)), true) = (self.shown(), self.mark.is_none()) {
                // The first line drawn from its start, and the last.
                let first = first + usize::from(starts[first] < self.scroll);
                let end = self.scroll + self.height;
                let last = starts.partition_point(|start| *start < end).max(1) - 1;
                self.cursor = self.cursor.clamp(first.min(last), last);
            }
        }
    }

    /// The first of the file's lines on screen and how far into it the
    /// screen starts, where its lines are numbered.
    fn shown(&self) -> Option<(usize, usize)> {
        let starts = &self.laid.as_ref()?.body.starts;
        let line = starts
            .partition_point(|start| *start <= self.scroll)
            .checked_sub(1)?;
        Some((line, self.scroll - starts[line]))
    }

    /// Puts the keys on a line, the screen following.
    fn go(&mut self, line: usize) {
        self.to_line = false;
        let Some(laid) = &self.laid else { return };
        let starts = &laid.body.starts;
        self.cursor = line.min(starts.len().saturating_sub(1));
        let from = starts[self.cursor];
        let to = starts
            .get(self.cursor + 1)
            .copied()
            .unwrap_or(laid.body.lines.len());
        self.scroll = self.scroll.max(to.saturating_sub(self.height)).min(from);
    }

    pub fn key(&mut self, key: KeyEvent) {
        let page = self.height.saturating_sub(2).max(1) as isize;
        let by = match key.code {
            KeyCode::Char('j') | KeyCode::Down => 1,
            KeyCode::Char('k') | KeyCode::Up => -1,
            KeyCode::PageDown | KeyCode::Char(' ') => page,
            KeyCode::PageUp => -page,
            KeyCode::Home | KeyCode::Char('g') => isize::MIN,
            KeyCode::End | KeyCode::Char('G') => isize::MAX,
            KeyCode::Char('v') if self.line_read().is_some() => {
                self.mark = match self.mark {
                    Some(_) => None,
                    None => Some(self.cursor),
                };
                return;
            }
            _ => return,
        };
        if self.line_read().is_none() {
            self.scroll_by(by);
            return;
        }
        if key.modifiers.contains(KeyModifiers::SHIFT)
            && matches!(key.code, KeyCode::Down | KeyCode::Up)
            && self.mark.is_none()
        {
            self.mark = Some(self.cursor);
        }
        self.go(self.cursor.saturating_add_signed(by));
    }

    /// The keys are on the line drawn at `row` of the body.
    pub fn point(&mut self, row: usize) {
        if let Some((line, _)) = self.lines_at(row, row) {
            self.mark = None;
            self.go(line.saturating_sub(1) as usize);
        }
    }

    /// The lines selected, counted from 1.
    pub fn selected(&self) -> Option<(u32, u32)> {
        let mark = self.mark?;
        let (first, last) = (mark.min(self.cursor), mark.max(self.cursor));
        Some((first as u32 + 1, last as u32 + 1))
    }

    /// The lines the file was opened at, while the keys are still there.
    pub fn named(&self) -> Option<(u32, u32)> {
        let page = self.page()?;
        let first = page.line?;
        let last = page.last_line.unwrap_or(first);
        (first..=last)
            .contains(&self.line_read()?)
            .then_some((first, last))
    }

    /// Lets the selected lines go; whether there were any.
    pub fn let_go(&mut self) -> bool {
        self.mark.take().is_some()
    }

    fn is_prose(&self) -> bool {
        matches!(self.page(), Some(page) if matches!(page.body, FileBody::Prose { .. }))
    }

    /// Prose as a page, or as its source.
    pub fn turn(&mut self) {
        if self.is_prose() {
            self.source = !self.source;
            self.scroll = 0;
            (self.cursor, self.mark) = (0, None);
            self.to_line = false;
            self.laid = None;
        }
    }

    /// What turning it shows, for prose.
    pub fn turns(&self) -> Option<&'static str> {
        self.is_prose()
            .then_some(if self.source { "as a page" } else { "source" })
    }

    pub fn picture(&self) -> Option<(String, Vec<u8>)> {
        match self.page() {
            Some(FilePage {
                name,
                body: FileBody::Image { bytes, .. },
                ..
            }) => Some((name.clone(), bytes.clone())),
            _ => None,
        }
    }

    pub fn name(&self) -> String {
        match &self.page {
            Some(page) => page.name.clone(),
            None => {
                let path = self.link.path.as_str();
                path.rsplit(['/', '\\']).next().unwrap_or(path).to_owned()
            }
        }
    }

    /// The line the keys are on, where the file has numbers.
    pub fn line_read(&self) -> Option<u32> {
        let body = &self.laid.as_ref()?.body;
        (!body.starts.is_empty()).then_some(self.cursor as u32 + 1)
    }

    /// The file's lines drawn on rows `from..=to` of the body.
    pub fn lines_at(&self, from: usize, to: usize) -> Option<(u32, u32)> {
        let starts = &self.laid.as_ref()?.body.starts;
        let line = |row: usize| {
            let at = starts.partition_point(|start| *start <= self.scroll + row);
            at as u32
        };
        (!starts.is_empty()).then(|| (line(from), line(to)))
    }

    /// Where the file is, the function being read, its counts, and how the
    /// read went. Answers the columns of the counts.
    pub fn under(
        &self,
        changed: Option<LinesChanged>,
        width: usize,
        theme: Theme,
    ) -> (Line<'static>, Option<(usize, usize)>) {
        let end = width.saturating_sub(RIGHT);
        let note = match (&self.failed, &self.page) {
            (Some(_), Some(_)) => "could not be refreshed".to_owned(),
            _ if self.reading => "reading…".to_owned(),
            (_, Some(page)) if page.cut => format!("only the start of {}", text::bytes(page.size)),
            _ => String::new(),
        };
        let counts = changed.map_or_else(Vec::new, |changed| {
            tool::counts(changed.added, changed.removed, theme)
        });
        let wide = |words: &str| match text::str_width(words) {
            0 => 0,
            wide => wide + 2,
        };
        let counted: String = counts.iter().map(|(words, _)| words.as_str()).collect();
        let room = end.saturating_sub(wide(&counted) + wide(&note));
        let mut line = Line::from(Span::raw(" ".repeat(LEFT)));
        let place = match &self.page {
            Some(page) => page.place.as_str(),
            None => self.link.path.as_str(),
        };
        let scope = self.scope().unwrap_or_default();
        let left = room.saturating_sub(LEFT);
        // The function says more than the folders once there is no room for
        // both.
        let scope_room = match text::str_width(place) + 3 + text::str_width(&scope) <= left {
            true => text::str_width(&scope),
            false => (left / 2).min(text::str_width(&scope)),
        };
        let place_room = left.saturating_sub(if scope.is_empty() { 0 } else { scope_room + 3 });
        push(
            &mut line,
            text::tail(place, place_room),
            theme.muted(),
            room,
        );
        if !scope.is_empty() {
            push(&mut line, format!(" › {scope}"), theme.text(), room);
        }
        let mut columns = None;
        if !counts.is_empty() {
            push(&mut line, "  ", theme.muted(), end);
            let from = text::line_width(&line);
            for (words, ink) in counts {
                push(&mut line, words, ink, end);
            }
            columns = Some((from, text::line_width(&line)));
        }
        if !note.is_empty() {
            push(&mut line, format!("  {note}"), theme.faint(), end);
        }
        (line, columns)
    }

    /// The innermost functions the line the keys are on is in.
    fn scope(&self) -> Option<String> {
        let scopes = &self.page()?.scopes;
        let line = self.line_read()?;
        let at = scopes.partition_point(|scope| scope.line <= line);
        let scope = scopes.get(at.checked_sub(1)?)?;
        (!scope.labels.is_empty()).then(|| scope.labels.join(" › "))
    }

    /// The body at `width`, as much of it as `height` lines show, with a
    /// bar at the lines the keys are on when it has them.
    pub fn draw(&mut self, width: usize, height: usize, keys: bool, theme: Theme) -> Shown {
        let kept =
            (self.laid.as_ref()).is_some_and(|laid| laid.width == width && laid.theme == theme);
        if !kept {
            // Laid out at another width, what is read keeps its place.
            let held = self.shown();
            let body = Rc::new(self.lay(width, theme));
            let lines = body.starts.len();
            if let Some((line, into)) = held
                && let Some(start) = body.starts.get(line.min(lines.saturating_sub(1)))
            {
                self.scroll = start + into;
            }
            if lines > 0 {
                self.cursor = self.cursor.min(lines - 1);
            }
            self.laid = Some(Laid { width, theme, body });
        }
        let body = self.laid.as_ref().expect("just laid").body.clone();
        self.height = height;
        if self.to_line && self.page.is_some() {
            let start = body.starts.get(self.cursor).copied().unwrap_or(0);
            self.scroll = start.saturating_sub(ABOVE);
        }
        self.scroll = self.scroll.min(body.lines.len().saturating_sub(height));
        let shown = self.scroll..(self.scroll + height).min(body.lines.len());
        let mut lines = body.lines[shown.clone()].to_vec();
        if keys && !body.starts.is_empty() {
            let from = self.mark.unwrap_or(self.cursor);
            let (first, last) = (from.min(self.cursor), from.max(self.cursor));
            let start = body.starts[first];
            let end = (body.starts.get(last + 1).copied()).unwrap_or(body.lines.len());
            for at in start.max(shown.start)..end.min(shown.end) {
                // The margin every line starts with.
                lines[at - shown.start].spans[0] = Span::styled(" ▌", theme.attention());
            }
        }
        Shown {
            lines,
            gutters: body.gutters[shown.clone()].to_vec(),
            links: body
                .links
                .iter()
                .filter(|(line, ..)| shown.contains(line))
                .map(|(line, columns, link)| (line - self.scroll, *columns, link.clone()))
                .collect(),
        }
    }

    /// The whole file drawn.
    fn lay(&self, width: usize, theme: Theme) -> Body {
        let room = width.saturating_sub(LEFT + RIGHT).max(1);
        let margin = || Line::from(Span::raw(" ".repeat(LEFT)));
        let said = |words: &str, style: Style| {
            let lines: Vec<Line<'static>> = text::wrap(words, room)
                .into_iter()
                .map(|words| {
                    let mut line = margin();
                    line.spans.push(Span::styled(words, style));
                    line
                })
                .collect();
            Body {
                gutters: vec![LEFT as u16; lines.len()],
                lines,
                ..Body::default()
            }
        };
        let Some(page) = &self.page else {
            return match &self.failed {
                Some(why) => said(why, theme.muted()),
                None => said("", theme.faint()),
            };
        };
        match &page.body {
            FileBody::Prose { markdown } if !self.source => {
                let mut body = Body::default();
                for (at, drawn) in markdown_lines(markdown, false, room, theme)
                    .iter()
                    .enumerate()
                {
                    let mut line = margin();
                    line.spans.extend(drawn.spans.clone());
                    body.lines.push(line);
                    body.gutters.push(LEFT as u16);
                    body.links.extend(
                        drawn
                            .links
                            .iter()
                            .map(|(from, to, link)| (at, (LEFT + from, LEFT + to), link.clone())),
                    );
                }
                body
            }
            FileBody::Prose { markdown } => self.numbered(page, &markdown.source, width, theme),
            FileBody::Text { text } if text.is_empty() => {
                said("This file is empty.", theme.muted())
            }
            FileBody::Text { text } => self.numbered(page, text, width, theme),
            FileBody::Image { .. } => said(
                &format!("A picture, {}. Press o to open it.", text::bytes(page.size)),
                theme.muted(),
            ),
            FileBody::Other => said(
                &format!("No preview for this file, {}.", text::bytes(page.size)),
                theme.muted(),
            ),
        }
    }

    /// How the change touched a line: lines it wrote, or the first one after
    /// lines it only took away.
    fn mark_at(&self, line: u32) -> Option<bool> {
        self.marks.as_ref()?.lines.iter().find_map(|marked| {
            let wrote = (marked.start..marked.start + marked.count).contains(&line);
            let took = marked.count == 0 && marked.start == line;
            (wrote || took).then_some(wrote)
        })
    }

    /// The file's lines with their numbers, the ones it was opened at marked
    /// and the ones the agent changed with a bar.
    fn numbered(&self, page: &FilePage, text: &str, width: usize, theme: Theme) -> Body {
        let text = text::expand_tabs(text);
        let code = crate::code::file(&page.path, &text, theme);
        let digits = code.len().to_string().len().max(3);
        let gutter = LEFT + digits + 2;
        let end = width.saturating_sub(RIGHT);
        let room = end.saturating_sub(gutter).max(1);
        let named = page
            .line
            .map(|line| line as usize..=page.last_line.unwrap_or(line) as usize);
        let mut body = Body::default();
        for (at, runs) in code.into_iter().enumerate() {
            let number = at + 1;
            body.starts.push(body.lines.len());
            let is_named = named.as_ref().is_some_and(|named| named.contains(&number));
            // Where amux cannot tint, the number's ink alone marks the line.
            let ink = if is_named {
                theme.bright()
            } else {
                theme.faint()
            };
            let bar = match self.mark_at(number as u32) {
                Some(true) => Span::styled("▎ ", theme.ok()),
                Some(false) => Span::styled("▎ ", theme.error()),
                None => Span::raw("  "),
            };
            let (indent, parts) = crate::code::wrapped(runs, room);
            for (part, runs) in parts.into_iter().enumerate() {
                let mut line = Line::from(Span::raw(" ".repeat(LEFT)));
                let number = match part {
                    0 => format!("{number:>digits$}"),
                    _ => " ".repeat(digits),
                };
                line.spans.push(Span::styled(number, ink));
                line.spans.push(bar.clone());
                let mut gutter = gutter;
                if part > 0 {
                    gutter += indent;
                    pad_to(&mut line, gutter);
                }
                line.spans.extend(
                    runs.into_iter()
                        .map(|(words, style)| Span::styled(words, style)),
                );
                if is_named && let Some(surface) = theme.row_surface() {
                    text::fill(&mut line, surface, end);
                    for span in line.spans.iter_mut().skip(1) {
                        span.style = span.style.patch(surface);
                    }
                }
                body.lines.push(line);
                body.gutters.push(gutter as u16);
            }
        }
        body
    }
}

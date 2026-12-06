//! A file the agent named, beside the chat: its name and whole path over a
//! body that scrolls, opened on the line the agent named. Code is coloured
//! and numbered and its long lines wrap; prose is drawn as a reply is, or as
//! its source. The chat places it, in the overview's place.

use std::rc::Rc;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::text::{Line, Span};
use ui_view::{FileBody, FileLink, FilePage};

use crate::markdown::{LinkTo, markdown_lines};
use crate::text::{self, pad_to, push};
use crate::theme::Theme;

/// Lines of the file kept above the one the agent named, so it is read in
/// its place.
const ABOVE: usize = 3;

/// A file open beside the chat.
#[derive(Debug)]
pub struct FilePane {
    link: FileLink,
    page: Option<FilePage>,
    /// Why the last read failed; the page read before it stays.
    failed: Option<String>,
    reading: bool,
    /// Whether the file has the keys rather than the composer.
    pub keys: bool,
    /// Prose as its source.
    source: bool,
    scroll: usize,
    /// The body's height on the last frame, for paging.
    height: usize,
    /// The line the agent named is still to be scrolled to.
    to_line: bool,
    laid: Option<(usize, Theme, Rc<Body>)>,
}

/// What a key asks of the chat.
#[derive(Debug, PartialEq, Eq)]
pub enum FileAction {
    None,
    Close,
    /// Read it again.
    Read(FileLink),
    /// Open it in the app the system picks for it.
    Open {
        name: String,
        bytes: Vec<u8>,
    },
}

/// The file's lines as drawn at one width.
#[derive(Debug, Default)]
pub struct Body {
    pub lines: Vec<Line<'static>>,
    /// Columns at each line's start that are not the file's words.
    pub gutter: usize,
    /// The links in prose: the line, its columns, and where it goes.
    pub(crate) links: Vec<(usize, (usize, usize), LinkTo)>,
    /// The drawn line each of the file's lines starts at, when numbered.
    starts: Vec<usize>,
}

impl FilePane {
    pub fn open(link: FileLink) -> FilePane {
        FilePane {
            link,
            page: None,
            failed: None,
            reading: true,
            keys: true,
            source: false,
            scroll: 0,
            height: 0,
            to_line: true,
            laid: None,
        }
    }

    pub fn link(&self) -> &FileLink {
        &self.link
    }

    /// Takes in a read, unless another file was opened since it was asked.
    pub fn read(&mut self, link: &FileLink, read: Result<FilePage, String>) {
        if *link != self.link {
            return;
        }
        self.reading = false;
        self.laid = None;
        match read {
            Ok(page) => {
                // A line in prose is a line of its source.
                if self.to_line {
                    self.source = page.line.is_some();
                }
                self.page = Some(page);
                self.failed = None;
            }
            Err(why) => self.failed = Some(why),
        }
    }

    pub fn scroll_by(&mut self, lines: isize) {
        self.to_line = false;
        self.scroll = self.scroll.saturating_add_signed(lines);
    }

    pub fn key(&mut self, key: KeyEvent) -> FileAction {
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return FileAction::None;
        }
        let page = self.height.saturating_sub(2).max(1) as isize;
        match key.code {
            KeyCode::Esc => return FileAction::Close,
            KeyCode::Char('j') | KeyCode::Down => self.scroll_by(1),
            KeyCode::Char('k') | KeyCode::Up => self.scroll_by(-1),
            KeyCode::PageDown | KeyCode::Char(' ') => self.scroll_by(page),
            KeyCode::PageUp => self.scroll_by(-page),
            KeyCode::Home | KeyCode::Char('g') => self.scroll_by(isize::MIN),
            KeyCode::End | KeyCode::Char('G') => self.scroll_by(isize::MAX),
            KeyCode::Char('r') => {
                self.reading = true;
                return FileAction::Read(self.link.clone());
            }
            KeyCode::Char('m') if self.is_prose() => {
                self.source = !self.source;
                self.scroll = 0;
                self.laid = None;
            }
            KeyCode::Char('o') => {
                if let Some(FilePage {
                    name,
                    body: FileBody::Image { bytes, .. },
                    ..
                }) = &self.page
                {
                    return FileAction::Open {
                        name: name.clone(),
                        bytes: bytes.clone(),
                    };
                }
            }
            _ => {}
        }
        FileAction::None
    }

    fn is_prose(&self) -> bool {
        matches!(
            &self.page,
            Some(FilePage {
                body: FileBody::Prose { .. },
                ..
            })
        )
    }

    fn is_image(&self) -> bool {
        matches!(
            &self.page,
            Some(FilePage {
                body: FileBody::Image { .. },
                ..
            })
        )
    }

    /// The keys it takes, for the hint line.
    pub fn hints(&self) -> Vec<(&'static str, &'static str)> {
        let mut hints = vec![("esc", "close"), ("r", "read again")];
        if self.is_prose() {
            hints.push(("m", if self.source { "as a page" } else { "source" }));
        }
        if self.is_image() {
            hints.push(("o", "open the picture"));
        }
        hints
    }

    /// Its name, and its whole path under it with how much of the file is
    /// here. The path is cut from its start, as the name's end tells most.
    pub fn heading(&self, width: usize, theme: Theme) -> [Line<'static>; 2] {
        let (name, path) = match &self.page {
            Some(page) => (page.name.as_str(), page.path.as_str()),
            None => {
                let path = self.link.path.as_str();
                (path.rsplit(['/', '\\']).next().unwrap_or(path), path)
            }
        };
        let ink = if self.keys {
            theme.bright()
        } else {
            theme.text()
        };
        let mut title = Line::default();
        push(&mut title, name, ink, width);
        let note = match (&self.failed, &self.page) {
            (Some(_), Some(_)) => " · could not be read again".to_owned(),
            (_, _) if self.reading => " · reading…".to_owned(),
            (_, Some(page)) if page.cut => {
                format!(" · only the start of {}", text::bytes(page.size))
            }
            _ => String::new(),
        };
        let room = width.saturating_sub(text::str_width(&note));
        let mut under = Line::default();
        push(&mut under, text::tail(path, room), theme.faint(), room);
        push(&mut under, note, theme.muted(), width);
        [title, under]
    }

    /// The body at `width`, `height` lines of it on screen, and the first of
    /// them.
    pub fn body(&mut self, width: usize, height: usize, theme: Theme) -> (Rc<Body>, usize) {
        let kept = self
            .laid
            .as_ref()
            .filter(|(at, drawn_in, _)| *at == width && *drawn_in == theme)
            .map(|(_, _, body)| body.clone());
        let body = match kept {
            Some(body) => body,
            None => {
                let (body, settled) = self.lay(width.max(1), theme);
                let body = Rc::new(body);
                self.laid = settled.then(|| (width, theme, body.clone()));
                body
            }
        };
        self.height = height;
        if self.to_line
            && let Some(page) = &self.page
        {
            let line = page.line.map_or(0, |line| line as usize - 1);
            self.scroll = body
                .starts
                .get(line.min(body.starts.len().saturating_sub(1)))
                .map_or(0, |start| start.saturating_sub(ABOVE));
        }
        self.scroll = self.scroll.min(body.lines.len().saturating_sub(height));
        (body, self.scroll)
    }

    /// The whole file drawn, and whether its colours are settled.
    fn lay(&self, width: usize, theme: Theme) -> (Body, bool) {
        let said = |words: &str, style| {
            let lines = text::wrap(words, width)
                .into_iter()
                .map(|line| Line::from(Span::styled(line, style)))
                .collect();
            (
                Body {
                    lines,
                    ..Body::default()
                },
                true,
            )
        };
        let Some(page) = &self.page else {
            return match &self.failed {
                Some(why) => said(why, theme.error()),
                None => said("", theme.faint()),
            };
        };
        match &page.body {
            FileBody::Prose { markdown } if !self.source => {
                let drawn = markdown_lines(markdown, false, width, theme);
                let mut body = Body::default();
                for (at, line) in drawn.iter().enumerate() {
                    body.lines.push(Line::from(line.spans.clone()));
                    body.links.extend(
                        line.links
                            .iter()
                            .map(|(from, to, link)| (at, (*from, *to), link.beside(&page.path))),
                    );
                }
                (body, !crate::code::drew_unsettled())
            }
            FileBody::Prose { markdown } => numbered(page, &markdown.source, width, theme),
            FileBody::Text { text } if text.is_empty() => said("The file is empty.", theme.faint()),
            FileBody::Text { text } => numbered(page, text, width, theme),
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
}

/// The file's lines with their numbers, the ones the agent named marked. A
/// line too long wraps under itself, past the numbers.
fn numbered(page: &FilePage, text: &str, width: usize, theme: Theme) -> (Body, bool) {
    let text = text::expand_tabs(text);
    let (code, settled) = crate::code::file(&page.path, &text, theme);
    let digits = code.len().to_string().len();
    let gutter = digits + 2;
    let room = width.saturating_sub(gutter).max(1);
    let named = page
        .line
        .map(|line| line as usize..=page.last_line.unwrap_or(line) as usize);
    let mut body = Body {
        gutter,
        ..Body::default()
    };
    for (at, runs) in code.into_iter().enumerate() {
        let number = at + 1;
        body.starts.push(body.lines.len());
        let first = body.lines.len();
        let is_named = named.as_ref().is_some_and(|named| named.contains(&number));
        // Where amux cannot tint, the number's ink alone marks the line.
        let ink = if is_named {
            theme.bright()
        } else {
            theme.faint()
        };
        let mut line = Line::from(Span::styled(format!("{number:>digits$}  "), ink));
        let mut used = 0;
        for (words, style) in runs {
            let mut rest = words.as_str();
            while !rest.is_empty() {
                let mut take = text::clip_to_width(rest, room - used);
                if take.is_empty() && used > 0 {
                    body.lines.push(std::mem::take(&mut line));
                    pad_to(&mut line, gutter);
                    used = 0;
                    continue;
                }
                if take.is_empty() {
                    // One character wider than the whole column.
                    take = &rest[..rest.chars().next().map_or(0, char::len_utf8)];
                }
                line.spans.push(Span::styled(take.to_owned(), style));
                used = (used + text::str_width(take)).min(room);
                rest = &rest[take.len()..];
            }
        }
        body.lines.push(line);
        if is_named && let Some(surface) = theme.row_surface() {
            for line in &mut body.lines[first..] {
                text::fill(line, surface, width);
                for span in &mut line.spans {
                    span.style = span.style.patch(surface);
                }
            }
        }
    }
    (body, settled)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(name: &str, text: &str, line: Option<u32>) -> (FileLink, FilePage) {
        let link = FileLink {
            line,
            ..FileLink::whole(name)
        };
        let read = wire::ReadFileResponse {
            path: format!("/work/{name}"),
            bytes: text.as_bytes().to_vec(),
            size: text.len() as u64,
        };
        let page = ui_view::file_page(&link, read);
        (link, page)
    }

    fn shown(name: &str, text: &str, line: Option<u32>) -> FilePane {
        let (link, page) = page(name, text, line);
        let mut pane = FilePane::open(link.clone());
        pane.read(&link, Ok(page));
        pane
    }

    fn words(body: &Body) -> Vec<String> {
        body.lines.iter().map(ToString::to_string).collect()
    }

    fn press(pane: &mut FilePane, c: char) -> FileAction {
        pane.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE))
    }

    #[test]
    fn a_long_line_wraps_past_its_number() {
        let mut pane = shown("a.txt", "abcdefgh\n\nij", None);
        let (body, top) = pane.body(8, 10, Theme::default());
        assert_eq!(words(&body), ["1  abcde", "   fgh", "2  ", "3  ij"]);
        assert_eq!(top, 0);
    }

    #[test]
    fn it_opens_on_the_line_named_and_then_stays_where_the_reader_puts_it() {
        let text: String = (1..=100).map(|n| format!("line {n}\n")).collect();
        let mut pane = shown("a.txt", &text, Some(50));
        assert_eq!(pane.body(40, 10, Theme::default()).1, 49 - ABOVE);
        press(&mut pane, 'j');
        assert_eq!(pane.body(40, 10, Theme::default()).1, 50 - ABOVE);
        press(&mut pane, 'G');
        assert_eq!(pane.body(40, 10, Theme::default()).1, 90);
        press(&mut pane, 'g');
        assert_eq!(pane.body(40, 10, Theme::default()).1, 0);
    }

    #[test]
    fn a_line_past_the_end_opens_on_the_end() {
        let mut pane = shown("a.txt", "a\nb\nc", Some(900));
        assert_eq!(pane.body(40, 1, Theme::default()).1, 0);
        let text: String = (1..=100).map(|n| format!("line {n}\n")).collect();
        let mut pane = shown("a.txt", &text, Some(900));
        assert_eq!(pane.body(40, 10, Theme::default()).1, 90);
    }

    #[test]
    fn prose_is_a_page_until_asked_for_its_source_or_a_line_of_it() {
        let mut pane = shown("a.md", "# Title", None);
        let drawn = |pane: &mut FilePane| words(&pane.body(40, 10, Theme::default()).0).join("\n");
        assert!(!drawn(&mut pane).contains('#'));
        press(&mut pane, 'm');
        assert_eq!(drawn(&mut pane), "1  # Title");
        assert_eq!(
            drawn(&mut shown("a.md", "# Title", Some(1))).trim_end(),
            "1  # Title"
        );
    }

    #[test]
    fn a_failed_read_says_why_and_a_failed_second_one_keeps_the_page() {
        let (link, page) = page("a.txt", "words", None);
        let mut pane = FilePane::open(link.clone());
        pane.read(&link, Err("there is no file at a.txt".into()));
        let (body, _) = pane.body(80, 10, Theme::default());
        assert_eq!(words(&body), ["there is no file at a.txt"]);
        assert_eq!(press(&mut pane, 'r'), FileAction::Read(link.clone()));
        pane.read(&link, Ok(page));
        pane.read(&link, Err("gone".into()));
        assert_eq!(words(&pane.body(80, 10, Theme::default()).0), ["1  words"]);
        let [_, under] = pane.heading(80, Theme::default());
        assert!(under.to_string().contains("could not be read again"));
    }

    #[test]
    fn an_answer_for_a_file_since_replaced_is_dropped() {
        let (other, page) = page("b.txt", "words", None);
        let mut pane = FilePane::open(FileLink::whole("a.txt"));
        pane.read(&other, Ok(page));
        assert!(pane.page.is_none() && pane.reading);
    }
}

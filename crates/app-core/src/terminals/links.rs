//! Web addresses and file paths in a terminal's text, found on each line
//! as it reads (soft-wrapped rows joined), so one cut by the terminal's
//! edge is still one link.

use ui_format::terminal::{CellKind, Row};

use super::screen::Screen;
use super::{TerminalLink, TerminalLinkKind};

/// The links on each line of the screen, found again only on the lines
/// joined by soft wraps to a line that `changed`.
pub(super) fn of_screen(screen: &Screen, changed: &[bool]) -> Vec<Vec<TerminalLink>> {
    let cwd = if screen.cwd.is_empty() {
        &screen.summary.cwd
    } else {
        &screen.cwd
    };
    let cells = &screen.cells;
    let mut links = Vec::with_capacity(cells.len());
    let mut first = 0;
    while first < cells.len() {
        let mut last = first;
        while last + 1 < cells.len() && cells[last].wrapped {
            last += 1;
        }
        if changed[first..=last].contains(&true) {
            let rows: Vec<(u64, &Row)> = (first..=last).map(|at| (at as u64, &cells[at])).collect();
            links.extend(of_rows(&rows, cwd));
        } else {
            links.extend_from_slice(&screen.links[first..=last]);
        }
        first = last + 1;
    }
    links
}

/// The links on each of `rows`, which are in order: a row joins the next
/// when it is soft-wrapped and the next follows it.
pub(super) fn of_rows(rows: &[(u64, &Row)], cwd: &str) -> Vec<Vec<TerminalLink>> {
    let mut links = vec![Vec::new(); rows.len()];
    let mut first = 0;
    while first < rows.len() {
        let mut last = first;
        while last + 1 < rows.len() && rows[last].1.wrapped && rows[last + 1].0 == rows[last].0 + 1
        {
            last += 1;
        }
        // Every link holds a slash, after an address's scheme or between a
        // path's parts, and most lines of output hold none.
        let line = &rows[first..=last];
        if !line
            .iter()
            .any(|(_, row)| row.cells.iter().any(|cell| cell.text.contains('/')))
        {
            first = last + 1;
            continue;
        }
        // Each character of the line: its row (by index into `rows`), its
        // column and its width.
        let mut chars: Vec<(usize, u32, u32)> = Vec::new();
        let mut text = String::new();
        let mut starts: Vec<usize> = Vec::new();
        for (index, (_, row)) in rows.iter().enumerate().take(last + 1).skip(first) {
            for (column, cell) in row.cells.iter().enumerate() {
                if !cell.holds() {
                    continue;
                }
                starts.push(text.len());
                text.push_str(&cell.text);
                let width = if cell.kind == CellKind::Wide { 2 } else { 1 };
                chars.push((index, column as u32, width));
            }
            if !row.wrapped || index == last {
                // An unwrapped end is a break between words.
                starts.push(text.len());
                text.push(' ');
                chars.push((index, row.cells.len() as u32, 1));
            }
        }
        for found in find(&text, cwd) {
            let from = starts.partition_point(|start| *start < found.start);
            let to = starts.partition_point(|start| *start < found.end);
            let mut index = from;
            while index < to {
                let (row, column, _) = chars[index];
                let mut end = index;
                while end + 1 < to && chars[end + 1].0 == row {
                    end += 1;
                }
                let (_, last_column, width) = chars[end];
                links[row].push(TerminalLink {
                    column,
                    cells: last_column + width - column,
                    target: found.target.clone(),
                    kind: found.kind,
                    line: found.line,
                });
                index = end + 1;
            }
        }
        first = last + 1;
    }
    links
}

#[derive(Debug, PartialEq)]
pub(super) struct Found {
    /// Byte range in the text.
    pub start: usize,
    pub end: usize,
    pub target: String,
    pub kind: TerminalLinkKind,
    pub line: Option<u32>,
}

/// The addresses and paths in `text`; relative paths are made absolute
/// against `cwd` when it is known.
pub(super) fn find(text: &str, cwd: &str) -> Vec<Found> {
    let mut found = Vec::new();
    let mut at = 0;
    for word in text
        .split_inclusive(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '`' | '<' | '>'))
    {
        let start = at;
        at += word.len();
        if !word.contains('/') {
            continue;
        }
        let word = word.trim_end_matches(|c: char| {
            c.is_whitespace() || matches!(c, '"' | '\'' | '`' | '<' | '>')
        });
        let lead = word.len() - word.trim_start_matches(['(', '[', '{']).len();
        let mut token = &word[lead..];
        // Punctuation that ends a sentence or closes a bracket the token
        // did not open.
        loop {
            let trimmed = token.trim_end_matches(['.', ',', ';', ':', '!', '?']);
            let trimmed = match trimmed.chars().last() {
                Some(close @ (')' | ']' | '}')) => {
                    let open = match close {
                        ')' => '(',
                        ']' => '[',
                        _ => '{',
                    };
                    if trimmed.matches(open).count() < trimmed.matches(close).count() {
                        &trimmed[..trimmed.len() - 1]
                    } else {
                        trimmed
                    }
                }
                _ => trimmed,
            };
            if trimmed.len() == token.len() {
                break;
            }
            token = trimmed;
        }
        let begin = start + lead;
        if let Some(link) = classify(token, cwd) {
            found.push(Found {
                start: begin,
                end: begin + link.0,
                target: link.1,
                kind: link.2,
                line: link.3,
            });
        }
    }
    found
}

/// A token's link: the bytes of it that link, its target, its kind and the
/// line a path names.
fn classify(token: &str, cwd: &str) -> Option<(usize, String, TerminalLinkKind, Option<u32>)> {
    for scheme in ["https://", "http://", "file://"] {
        if token.starts_with(scheme) && token.len() > scheme.len() {
            return Some((token.len(), token.to_owned(), TerminalLinkKind::Url, None));
        }
    }
    if token.contains("://") {
        return None;
    }
    // `path:line` or `path:line:column`.
    let mut path = token;
    let mut line = None;
    let mut parts = token.splitn(3, ':');
    if let (Some(head), Some(number)) = (parts.next(), parts.next())
        && let Ok(number) = number.parse::<u32>()
        && parts
            .next()
            .is_none_or(|column| column.parse::<u32>().is_ok())
    {
        path = head;
        line = Some(number);
    }
    let anchored = ["/", "./", "../", "~/"]
        .iter()
        .any(|start| path.starts_with(start));
    let plain = path
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '-' | '/' | '@' | '+' | '~'));
    if !plain || !path.contains('/') || !path.chars().any(char::is_alphabetic) {
        return None;
    }
    // A relative path must look like one: a folder and a name, the name
    // with an extension, or a line number named.
    let named = path
        .rsplit('/')
        .next()
        .is_some_and(|name| name.contains('.'));
    if !anchored && !named && line.is_none() {
        return None;
    }
    if path.ends_with("/.") || path == "/" {
        return None;
    }
    Some((
        token.len(),
        absolute(path, cwd),
        TerminalLinkKind::Path,
        line,
    ))
}

/// `path` made absolute against `cwd`, its `.` and `..` folded.
fn absolute(path: &str, cwd: &str) -> String {
    if path.starts_with('/') || path.starts_with("~/") || cwd.is_empty() {
        return path.to_owned();
    }
    let mut parts: Vec<&str> = cwd.split('/').filter(|part| !part.is_empty()).collect();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    format!("/{}", parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn targets(text: &str) -> Vec<(String, TerminalLinkKind, Option<u32>, &str)> {
        find(text, "/work/app")
            .into_iter()
            .map(|found| {
                (
                    found.target,
                    found.kind,
                    found.line,
                    &text[found.start..found.end],
                )
            })
            .collect()
    }

    /// Addresses and paths are found with the punctuation around them left
    /// out, relative paths made absolute and a named line kept apart.
    #[test]
    fn addresses_and_paths_are_found() {
        use TerminalLinkKind::{Path, Url};
        assert_eq!(
            targets("see https://example.com/a_(b), then"),
            [(
                "https://example.com/a_(b)".into(),
                Url,
                None,
                "https://example.com/a_(b)"
            )]
        );
        assert_eq!(
            targets("(at http://localhost:3000/)."),
            [(
                "http://localhost:3000/".into(),
                Url,
                None,
                "http://localhost:3000/"
            )]
        );
        assert_eq!(
            targets("  --> src/main.rs:3:5"),
            [(
                "/work/app/src/main.rs".into(),
                Path,
                Some(3),
                "src/main.rs:3:5"
            )]
        );
        assert_eq!(
            targets("cat ../lib/x.txt ./run ~/notes /etc/hosts"),
            [
                ("/work/lib/x.txt".into(), Path, None, "../lib/x.txt"),
                ("/work/app/run".into(), Path, None, "./run"),
                ("~/notes".into(), Path, None, "~/notes"),
                ("/etc/hosts".into(), Path, None, "/etc/hosts"),
            ]
        );
        assert!(targets("1/2 and a/b, 12/10/2026, and/or").is_empty());
    }
}

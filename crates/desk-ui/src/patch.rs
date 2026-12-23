//! What an edit the agent asks to make would change, line by line.

use std::sync::Arc;

use app_core::{AskBody, FilePatch};
use app_desk::DeskScreen;
use gui::el::{Align, El, column, rich, row, scroll, words};
use gui::list::{RowId, list};
use gui::text::span;
use ui_format::{HighlightedCode, LineKind, TokenKind};

use crate::theme::*;
use crate::{Do, open_chat};

/// The tallest it is before it scrolls.
const TALLEST: f32 = 220.0;
/// So many lines are taller than that, however short each of them is.
const SCROLLS: usize = 14;

/// The patch of the ask on screen.
#[derive(Default)]
pub struct Patches(Option<Patch>);

struct Patch {
    ask: String,
    rows: Arc<Vec<Row>>,
}

/// Its lines, to be coloured.
pub struct Work {
    ask: String,
    path: String,
    patch: Vec<FilePatch>,
}

pub struct Made {
    ask: String,
    rows: Vec<Row>,
}

#[derive(Clone, Debug, PartialEq)]
struct Row {
    at: usize,
    what: What,
}

#[derive(Clone, Debug, PartialEq)]
enum What {
    File(String),
    /// The lines under it are not neighbours of those over it.
    Apart,
    Line {
        kind: LineKind,
        indent: usize,
        runs: Vec<(String, TokenKind)>,
    },
}

impl Work {
    pub fn run(self) -> Made {
        let rows = rows(&self.patch, |file| {
            let path = file.file.as_ref().map_or(&self.path, |file| &file.path);
            ui_code::highlight_patch(path, &file.hunks)
        });
        Made {
            ask: self.ask,
            rows,
        }
    }
}

impl Patches {
    /// A patch is shown plain until its colours come.
    pub(crate) fn work(&mut self, desk: &DeskScreen) -> Option<Work> {
        let asks = open_chat(desk).and_then(|(_, chat)| chat.asks.as_ref());
        let edit = asks.and_then(|asks| match &asks.card.body {
            AskBody::Edit { path, patch, .. } => Some((&asks.card.key, path, patch)),
            _ => None,
        });
        let Some((ask, path, patch)) = edit else {
            self.0 = None;
            return None;
        };
        if self.0.as_ref().is_some_and(|held| held.ask == *ask) {
            return None;
        }
        self.0 = Some(Patch {
            ask: ask.clone(),
            rows: Arc::new(rows(patch, |_| HighlightedCode::default())),
        });
        Some(Work {
            ask: ask.clone(),
            path: path.clone(),
            patch: patch.clone(),
        })
    }

    pub(crate) fn take(&mut self, made: Made) {
        if let Some(held) = self.0.as_mut().filter(|held| held.ask == made.ask) {
            held.rows = Arc::new(made.rows);
        }
    }

    pub fn shown(&self) -> El<Do> {
        let Some(Patch { ask, rows }) = &self.0 else {
            return column([]);
        };
        let shown = match rows.len() < SCROLLS {
            true => scroll(("patch", ask), column(rows.iter().map(drawn))).most_height(TALLEST),
            false => list(("patch", ask), rows.clone(), |row| RowId::of(row.at), drawn)
                .el()
                .height(TALLEST),
        };
        shown.fill(INSET).round(CONTROL).clip().selects()
    }
}

fn rows(patch: &[FilePatch], colours: impl Fn(&FilePatch) -> HighlightedCode) -> Vec<Row> {
    let mut all = Vec::new();
    for file in patch {
        all.extend(file.file.as_ref().map(|it| What::File(it.path.clone())));
        let lines = file.hunks.iter().flat_map(|hunk| &hunk.lines);
        let texts: Vec<&str> = lines.map(|line| &*line.text).collect();
        let mut runs = colours(file).runs(&texts).into_iter();
        for (at, hunk) in file.hunks.iter().enumerate() {
            all.extend((at > 0).then_some(What::Apart));
            all.extend(hunk.lines.iter().map(|line| {
                let code = line.text.trim_start_matches([' ', '\t']);
                let before = &line.text[..line.text.len() - code.len()];
                let mut left = before.len();
                let runs = runs.next().into_iter().flatten().filter_map(|run| {
                    let cut = left.min(run.text.len());
                    left -= cut;
                    Some((run.text[cut..].to_owned(), run.kind))
                        .filter(|(text, _)| !text.is_empty())
                });
                What::Line {
                    kind: line.kind,
                    indent: before
                        .chars()
                        .map(|it| if it == '\t' { 4 } else { 1 })
                        .sum(),
                    runs: runs.collect(),
                }
            }));
        }
    }
    let all = all.into_iter().enumerate();
    all.map(|(at, what)| Row { at, what }).collect()
}

fn drawn(row_: &Row) -> El<Do> {
    match &row_.what {
        What::File(path) => {
            let path = span(path.clone(), CAPTION.weight(SEMIBOLD), TEXT);
            words(path).cut_start().pad_xy(6.0, 4.0)
        }
        What::Apart => column([column([]).height(1.0).fill(LINE)]).pad_xy(0.0, 4.0),
        What::Line { kind, indent, runs } => {
            let (sign, ink, wash) = match kind {
                LineKind::Added => ("+", ADDED, Some(ADDED.alpha(26, 26))),
                LineKind::Removed => ("−", REMOVED, Some(REMOVED.alpha(26, 26))),
                LineKind::Context => (" ", SECONDARY, None),
            };
            let sign = words(span(sign, SMALL_CODE, ink))
                .lines(1)
                .side(Align::Middle);
            let runs = runs
                .iter()
                .map(|(text, kind)| span(text.clone(), SMALL_CODE, crate::code::shade(*kind)));
            // What goes on under the line keeps to where its code starts.
            let indent = "\u{a0}".repeat(*indent);
            let line = row([
                column([sign]).width(16.0).stiff(),
                words(span(indent, SMALL_CODE, PROSE))
                    .lines(1)
                    .stiff()
                    .joined(""),
                rich(runs).grow().joined(""),
            ])
            .cross(Align::Start)
            .pad_xy(0.0, 1.0);
            match wash {
                Some(wash) => line.fill(wash),
                None => line,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use ui_format::{PatchHunk, PatchLine};

    use super::*;

    fn hunk(lines: &[(LineKind, &str)]) -> PatchHunk {
        let line = |(kind, text): &(LineKind, &str)| PatchLine {
            number: None,
            kind: *kind,
            text: (*text).to_owned(),
        };
        PatchHunk {
            start: None,
            lines: lines.iter().map(line).collect(),
        }
    }

    #[test]
    fn a_patchs_parts_are_told_apart_and_coloured_each_by_itself() {
        let work = Work {
            ask: "one".to_owned(),
            path: "/app/main.rs".to_owned(),
            patch: vec![FilePatch {
                file: None,
                hunks: vec![
                    hunk(&[(LineKind::Added, "\t  /* never closed")]),
                    hunk(&[(LineKind::Removed, "    let far = 1;")]),
                ],
            }],
        };
        let rows = work.run().rows;
        let [first, apart, second] = &rows[..] else {
            panic!("{rows:?}");
        };
        assert_eq!(apart.what, What::Apart);
        let line = |row: &Row| match &row.what {
            What::Line { indent, runs, .. } => (*indent, runs[0].clone()),
            other => panic!("{other:?}"),
        };
        let comment = ("/* never closed".to_owned(), TokenKind::Comment);
        assert_eq!(line(first), (6, comment));
        let keyword = ("let ".to_owned(), TokenKind::Keyword);
        assert_eq!(line(second), (4, keyword), "the comment ends with its part");
    }
}

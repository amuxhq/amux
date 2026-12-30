//! What an edit the agent asks to make would change, line by line, or how it
//! would have its repository set up.

use std::rc::Rc;
use std::sync::Arc;

use app_core::kit::{ChatId, Shared};
use app_core::{AskBody, AskCard, FilePatch};
use gui::el::{Align, El, column, rich, row, scroll, sideways, words};
use gui::list::{RowId, list_of};
use gui::text::span;
use gui::window::accesskit::Role;
use ui_format::{HighlightedCode, LineKind, TokenKind};

use crate::does::Does;
use crate::look::{Look, SEMIBOLD};

/// The tallest it is before it scrolls.
const TALLEST: f32 = 220.0;
/// So many lines are taller than that, however short each of them is.
const SCROLLS: usize = 14;

/// The patch of the ask on screen.
#[derive(Default)]
pub struct Patches {
    now: Option<Patch>,
    /// How many there have been.
    made: u64,
}

struct Patch {
    /// Which of them all it is: agents number what they ask each for
    /// themselves, so two chats have asks of one name.
    number: u64,
    chat: ChatId,
    card: Shared<AskCard>,
    rows: Arc<Vec<Row>>,
}

/// Its lines, to be coloured.
pub struct Work {
    number: u64,
    path: String,
    patch: Vec<FilePatch>,
}

pub struct Made {
    number: u64,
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
            number: self.number,
            rows,
        }
    }
}

impl Patches {
    /// A patch is shown plain until its colours come.
    pub fn work(&mut self, asks: Option<(&ChatId, &Shared<AskCard>)>) -> Option<Work> {
        let edit = asks.and_then(|(chat, card)| match &card.body {
            AskBody::Edit { path, patch, .. } | AskBody::SetUp { path, patch, .. } => {
                Some((chat, card, path, patch))
            }
            _ => None,
        });
        let Some((chat, card, path, patch)) = edit else {
            self.now = None;
            return None;
        };
        let is = |held: &Patch| {
            held.chat == *chat && held.card.key == card.key && held.card.body == card.body
        };
        if self.now.as_ref().is_some_and(is) {
            return None;
        }
        self.made += 1;
        self.now = Some(Patch {
            number: self.made,
            chat: chat.clone(),
            card: card.clone(),
            rows: Arc::new(rows(patch, |_| HighlightedCode::default())),
        });
        Some(Work {
            number: self.made,
            path: path.clone(),
            patch: patch.clone(),
        })
    }

    pub fn take(&mut self, made: Made) {
        let now = self.now.as_mut();
        if let Some(held) = now.filter(|held| held.number == made.number) {
            held.rows = Arc::new(made.rows);
        }
    }

    /// Its first lines, which go on sideways and scroll down with what is
    /// around them, and whether there are more.
    pub fn start<A: Does>(&self, look: &Look, most: usize) -> (El<A>, bool) {
        let Some(Patch { number, rows, .. }) = &self.now else {
            return (column([]), false);
        };
        let first = rows.iter().take(most).map(|row| drawn(look, row, false));
        let shown = sideways(("patch", number), column(first));
        (boxed(look, shown.read_by_key()), rows.len() > most)
    }

    pub fn shown<A: Does>(&self, look: &Rc<Look>) -> El<A> {
        let Some(Patch { number, rows, .. }) = &self.now else {
            return column([]);
        };
        let shown = match rows.len() < SCROLLS {
            true => {
                let rows = rows.iter().map(|row| drawn(look, row, true));
                scroll(("patch", number), column(rows)).most_height(TALLEST)
            }
            false => {
                let look = look.clone();
                let value = move |rows: &[Row], at: usize| (look.clone(), rows[at].clone());
                let id = |row: &Row| RowId::of(row.at);
                list_of(("patch", number), rows.clone(), id, value, |(look, row)| {
                    drawn(look, row, true)
                })
                .el()
                .height(TALLEST)
            }
        };
        boxed(look, shown.read_by_key())
    }
}

/// With room over its first line and under its last, however far it is
/// scrolled.
fn boxed<A: Does>(look: &Look, lines: El<A>) -> El<A> {
    let shown = column([lines]).pad_xy(0.0, 8.0);
    shown
        .fill(look.inset)
        .border(1.0, look.line)
        .round(look.round)
        .clip()
        .selects()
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

/// A line that `wraps` is as wide as its room, and any other as it is long.
fn drawn<A: Does>(look: &Look, row_: &Row, wraps: bool) -> El<A> {
    match &row_.what {
        What::File(path) => {
            let path = span(path.clone(), look.caption.weight(SEMIBOLD), look.text);
            words(path).cut_start().pad_xy(6.0, 4.0)
        }
        What::Apart => column([column([]).height(1.0).fill(look.line)]).pad_xy(0.0, 4.0),
        What::Line { kind, indent, runs } => {
            let (sign, ink, wash) = match kind {
                LineKind::Added => ("+", look.added, Some(look.added.alpha(26, 26))),
                LineKind::Removed => ("−", look.removed, Some(look.removed.alpha(26, 26))),
                LineKind::Context => (" ", look.secondary, None),
            };
            let sign = words(span(sign, look.small_code, ink))
                .lines(1)
                .side(Align::Middle);
            let text = runs.iter().map(|(text, _)| text.as_str());
            let runs = runs.iter().map(|(text, kind)| {
                span(
                    text.clone(),
                    look.small_code,
                    crate::code::shade(look, *kind),
                )
            });
            let code = match wraps {
                true => rich(runs).grow(),
                false => rich(runs).lines(1).stiff(),
            };
            // A screen reader reads it as one line, and says whose it is.
            let text: String = text.collect();
            let spoken = match kind {
                LineKind::Added => format!("added: {text}"),
                LineKind::Removed => format!("removed: {text}"),
                LineKind::Context if text.is_empty() => "blank line".to_owned(),
                LineKind::Context => text,
            };
            // What goes on under the line keeps to where its code starts.
            let indent = "\u{a0}".repeat(*indent);
            let line = row([
                column([sign]).least(16.0, 0.0).stiff(),
                words(span(indent, look.small_code, look.prose))
                    .lines(1)
                    .stiff()
                    .joined(""),
                code.joined(""),
            ])
            .cross(Align::Start)
            .pad_xy(0.0, 1.0)
            .role(Role::Label)
            .name(spoken);
            match wash {
                Some(wash) => line.fill(wash),
                None => line,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use app_core::CardState;
    use ui_format::{PatchHunk, PatchLine};
    use ui_state::AgentKey;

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
            number: 1,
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

    #[test]
    fn a_patch_is_the_one_asked_about_though_two_asks_have_one_name() {
        let chat = |agent: u8| ChatId {
            profile: vec![1],
            agent: AgentKey {
                host: vec![2],
                agent: vec![agent],
            },
        };
        let edit = |path: &str| {
            Shared::new(AskCard {
                kind: wire::Kind::Acp,
                key: "ask-1".to_owned(),
                item_key: "call-1".to_owned(),
                position: 1,
                count: 1,
                body: AskBody::Edit {
                    path: path.to_owned(),
                    files: 1,
                    added: 1,
                    removed: 0,
                    patch: vec![FilePatch {
                        file: None,
                        hunks: vec![hunk(&[(LineKind::Added, &format!("// {path}"))])],
                    }],
                    line: None,
                    reason: String::new(),
                    created: None,
                },
                choices: Vec::new(),
                reply_instead: true,
                stops_turn: true,
                default_to_no: false,
                state: CardState::Open,
            })
        };
        let mut patches = Patches::default();
        let shows = |patches: &Patches, path: &str| {
            let now = patches.now.as_ref().expect("one is shown");
            format!("{:?}", now.rows).contains(path)
        };
        let first = patches.work(Some((&chat(1), &edit("a.rs"))));
        assert!(shows(&patches, "a.rs"));
        let second = patches.work(Some((&chat(2), &edit("b.rs"))));
        assert!(shows(&patches, "b.rs"));
        // Its colours come late, when it is no longer the one on screen.
        patches.take(first.expect("to be coloured").run());
        assert!(shows(&patches, "b.rs") && !shows(&patches, "a.rs"));
        patches.take(second.expect("this too").run());
        assert!(shows(&patches, "b.rs"));
        // An agent that starts again counts from one again, in the same chat.
        assert!(patches.work(Some((&chat(2), &edit("c.rs")))).is_some());
        assert!(shows(&patches, "c.rs"));
        assert!(patches.work(Some((&chat(2), &edit("c.rs")))).is_none());
    }
}

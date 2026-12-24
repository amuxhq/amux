//! An open file's text: its lines numbered and coloured, or its prose a block
//! to a row, so that a long one costs no more than what is in sight.

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use app_core::files::{FileAct, FileAt, FileView, FilesAct, FilesOf, LineRange};
use app_core::{Act, ByteKey, MarkedLines};
use gui::code::Inks;
use gui::color::Shade;
use gui::el::{El, column, layers};
use gui::list::{Go, List, Reading, RowId, Spot, To, list_of};
use ui_format::ProseBlock;

use crate::Does;
use crate::contents::{Code, Contents, Found, Line, Lines, Prose};
use crate::lines::{Set, line, picked};
use crate::look::Look;
use crate::prose::{Leads, part};

/// Behind what a search found, and behind the one gone to.
const FOUND: Shade = Shade::hex(0xF5B83D, 0xE0A20B).alpha(80, 90);
const GONE_TO: Shade = Shade::hex(0xF5B83D, 0xE0A20B).alpha(220, 200);

/// An open file, and whose it is.
#[derive(Clone, Copy)]
pub struct Open<'a> {
    pub of: &'a FilesOf,
    pub file: &'a FileView,
    pub contents: &'a Contents,
}

/// What was found, and which of it is gone to.
pub type Matches = (Arc<Found>, Option<usize>);

/// A line with all it shows.
struct Row {
    look: Rc<Look>,
    lines: Arc<Lines>,
    code: Option<Arc<Code>>,
    line: Line,
    set: Set,
    picked: bool,
    change: Change,
    found: Vec<(Range<usize>, bool)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Change {
    Not,
    Changed,
    /// Lines were taken out before it.
    RemovedBefore,
}

impl PartialEq for Row {
    fn eq(&self, other: &Self) -> bool {
        let same = |a: &Option<Arc<Code>>, b: &Option<Arc<Code>>| match (a, b) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        Arc::ptr_eq(&self.lines, &other.lines)
            && same(&self.code, &other.code)
            && self.look == other.look
            && (self.line, self.set, self.picked) == (other.line, other.set, other.picked)
            && (self.change, &self.found) == (other.change, &other.found)
    }
}

fn change(marks: &[MarkedLines], line: u32) -> Change {
    let next = marks.partition_point(|it| it.start <= line);
    match next.checked_sub(1).map(|at| marks[at]) {
        Some(it) if it.count == 0 && it.start == line => Change::RemovedBefore,
        Some(it) if line < it.start + it.count => Change::Changed,
        _ => Change::Not,
    }
}

impl Open<'_> {
    fn does<A: Does>(&self) -> impl Fn(FileAct) -> A + Clone + 'static {
        let (of, id) = (self.of.clone(), self.file.id);
        move |act| A::from(Act::Files(of.clone(), FilesAct::File(id, act)))
    }

    /// Its lines, with code this large. A press on a number picks its line;
    /// `goes_on` where there is no key to hold, and another press picks up to
    /// there.
    pub fn lines<A: Does>(
        &self,
        look: Rc<Look>,
        size: f32,
        key: &ByteKey,
        lines: &Arc<Lines>,
        goes_on: bool,
    ) -> List<A, Line> {
        let last = lines.all.last().map_or(0, |line| line.number);
        let set = Set::of(look.numbers, size, last);
        let file = self.file;
        let searched = self.matches(key);
        let goes = goes(key, searched.as_ref());
        let code = self.contents.code(key).cloned();
        let value = {
            let (lines, marks, picks) = (lines.clone(), file.marks.clone(), file.picked);
            move |rows: &[Line], at: usize| {
                let line = rows[at];
                let found = searched.iter().flat_map(|(found, gone_to)| {
                    let here = found.on(line.number);
                    here.map(|(place, number)| (place, Some(number) == *gone_to))
                });
                Row {
                    look: look.clone(),
                    lines: lines.clone(),
                    code: code.clone(),
                    line,
                    set,
                    picked: picks.is_some_and(|it| (it.first..=it.last).contains(&line.number)),
                    change: change(&marks, line.number),
                    found: found.collect(),
                }
            }
        };
        let (does, tells, only) = (self.does(), self.does(), file.picked);
        let list = list_of(
            ("lines", self.of, file.id),
            lines.all.clone(),
            |line: &Line| RowId::of(line.number),
            value,
            one,
        )
        .about(set.tall())
        .pages()
        .go(goes)
        .tells(move |reading| {
            let row = |line: &Line| line.number;
            at(&reading, row).map(&tells).into_iter().collect()
        })
        .picks(move |pick| {
            let line = pick.to.number;
            let begins = pick.dragged && pick.from == pick.to;
            // A drag from the one line picked goes on from it; pressed by
            // itself that is let go.
            let has = only
                == Some(LineRange {
                    first: line,
                    last: line,
                });
            let goes_on = goes_on && !pick.dragged && only.is_some() && !has;
            (!(begins && has)).then(|| {
                does(FileAct::Pick {
                    line,
                    stretch: pick.modifiers.shift || pick.dragged && !begins || goes_on,
                })
            })
        });
        self.opened(list)
    }

    /// Its prose, so much larger than in a chat. `view` stands a block on the
    /// page.
    pub fn prose<A: Does>(
        &self,
        look: Rc<Look>,
        prose: &Prose,
        leads: Leads,
        scale: f32,
        view: fn(&Block) -> El<A>,
    ) -> List<A, u32> {
        let (blocks, leads) = (prose.blocks.clone(), Rc::new(leads));
        let value = move |rows: &[u32], at: usize| Block {
            look: look.clone(),
            blocks: blocks.clone(),
            leads: leads.clone(),
            scale,
            at: rows[at] as usize - 1,
        };
        let tells = self.does();
        let list = list_of(
            ("prose", self.of, self.file.id),
            prose.numbers.clone(),
            |at| RowId::of(at),
            value,
            view,
        )
        .pages()
        .tells(move |reading| at(&reading, |at| *at).map(&tells).into_iter().collect());
        self.opened(list)
    }

    /// It opens as its reader left it, or with what leads up to the line it
    /// was opened for in sight.
    fn opened<A: Does, T: PartialEq + 'static>(&self, list: List<A, T>) -> List<A, T> {
        let to = |row: u32, at| To::Row {
            row: RowId::of(row),
            at,
            glides: false,
        };
        let to = match (&self.file.left_at, &self.file.opens_at) {
            (Some(left), _) => Some(to(left.row, Spot::Line(left.below as f32))),
            (None, lines) => lines.as_ref().map(|lines| to(lines.first, Spot::Third)),
        };
        match to {
            Some(to) => list.starts(move |_| to),
            None => list,
        }
    }

    /// What was found, and which of it is gone to. What was found for the
    /// words before stays in sight until the new ones are answered, with none
    /// of it gone to.
    pub fn matches(&self, key: &ByteKey) -> Option<Matches> {
        let search = self.file.search.as_ref()?;
        if search.words.words.text.is_empty() {
            return None;
        }
        let found = self.contents.found(key)?.clone();
        let at = found.at(search.at);
        let at = at.filter(|_| found.answers(&search.words.words.text));
        Some((found, at))
    }
}

fn one<A: Does>(row: &Row) -> El<A> {
    let look = &*row.look;
    let text = row.lines.text(row.line);
    let inks = row.code.as_ref().map(|code| code.inks(look, row.line));
    let marks = row.found.iter().map(|(place, gone_to)| {
        let shade = if *gone_to { GONE_TO } else { FOUND };
        (place.clone(), shade)
    });
    let marks: Inks = Arc::new(marks.collect());
    let ink = match row.picked {
        true => look.accent,
        false => look.tertiary,
    };
    let number = Some((row.line.number, ink));
    let inks = inks.unwrap_or_default();
    let shown = line(look, row.set, number, None, text, inks, marks);
    let shown = match row.picked {
        true => picked(look, shown),
        false => shown,
    };
    let edge = |height: Option<f32>, shade| {
        let mark = column([]).width(3.0).fill(shade);
        let mark = match height {
            Some(height) => mark.height(height),
            None => mark.grow_down(),
        };
        column([mark])
            .pads([0.0, 0.0, 0.0, row.set.gutter - 8.0])
            .aside()
    };
    match row.change {
        Change::Not => shown,
        Change::Changed => layers([shown, edge(None, look.added)]),
        Change::RemovedBefore => layers([shown, edge(Some(4.0), look.removed)]),
    }
}

/// Where the reader is, for the core.
fn at<T>(reading: &Reading<'_, T>, row: impl Fn(&T) -> u32) -> Option<FileAct> {
    let row = row(reading.row?);
    let below = reading.below.round() as i32;
    Some(FileAct::At(FileAt { row, below }))
}

fn goes(key: &ByteKey, found: Option<&Matches>) -> Option<Go> {
    let (found, at) = found?;
    let place = found.places.get((*at)?)?;
    let to = To::Row {
        row: RowId::of(place.0),
        at: Spot::Near,
        glides: false,
    };
    Some(Go::once(("found", key, &found.words, at), to))
}

/// A block of prose, by its place.
#[derive(PartialEq)]
pub struct Block {
    look: Rc<Look>,
    blocks: Arc<Vec<ProseBlock>>,
    leads: Rc<Leads>,
    pub scale: f32,
    at: usize,
}

impl Block {
    pub fn el<A: Does>(&self) -> El<A> {
        part(&self.look, &self.blocks, self.at, &self.leads)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_marked_by_the_change_it_is_in_and_the_one_after_what_was_removed() {
        let marks = [(3, 2, 1), (8, 0, 4)].map(|(start, count, removed)| MarkedLines {
            start,
            count,
            removed,
        });
        let changes = [2, 3, 4, 5, 8, 9].map(|line| change(&marks, line));
        use Change::*;
        assert_eq!(changes, [Not, Changed, Changed, Not, RemovedBefore, Not]);
    }
}

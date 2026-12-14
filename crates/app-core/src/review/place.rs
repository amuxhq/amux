//! A place in the code, found again after the code changed.

use std::sync::Arc;

use ui_view::{LineKind, ReviewCodeLine, ReviewRow, ReviewRowOf};

/// How far either side of a place is looked at to tell it from others that
/// read the same.
const NEAR: i64 = 3;

/// Some lines of one side of a file's change, with what stands around them.
#[derive(Clone, Debug)]
pub(super) struct Stretch {
    removed: bool,
    start: u32,
    /// Each line by how far it is below the first.
    lines: Vec<(i64, String)>,
    near: Vec<(i64, String)>,
}

/// The number of a line on one side; none on the other.
fn number(line: &ReviewCodeLine, removed: bool) -> Option<u32> {
    match (removed, line.kind) {
        (true, LineKind::Removed) => line.old_line,
        (true, _) | (false, LineKind::Removed) => None,
        (false, _) => line.new_line,
    }
}

/// The lines of one side among `rows`, each with its number and its row.
fn side<'a>(
    rows: &'a [Arc<ReviewRow>],
    removed: bool,
) -> impl DoubleEndedIterator<Item = (u32, &'a str, &'a ReviewRow)> + Clone {
    rows.iter().filter_map(move |row| match &row.of {
        ReviewRowOf::Line(line) => Some((number(line, removed)?, line.text.as_str(), &**row)),
        _ => None,
    })
}

/// The row of the line nearest below this one of a file as it is now, or of
/// its last.
pub(super) fn nearest(rows: &[Arc<ReviewRow>], at: u32) -> Option<&ReviewRow> {
    let mut lines = side(rows, false);
    let below = lines.clone().find(|(number, ..)| *number >= at);
    below.or_else(|| lines.next_back()).map(|(.., row)| row)
}

/// The row of the line with this number on one side of a file.
pub(super) fn line<'a>(
    rows: &'a [Arc<ReviewRow>],
    removed: bool,
    at: u32,
) -> Option<&'a ReviewRow> {
    let mut lines = side(rows, removed);
    lines
        .find(|(number, ..)| *number == at)
        .map(|(.., row)| row)
}

impl Stretch {
    /// Lines `start` to `end` of one side of a file as `code` has them, with
    /// those around them.
    pub fn of<'a>(
        code: impl Iterator<Item = &'a ReviewCodeLine>,
        removed: bool,
        start: u32,
        end: u32,
    ) -> Option<Self> {
        let (mut lines, mut near) = (Vec::new(), Vec::new());
        for line in code {
            let Some(at) = number(line, removed) else {
                continue;
            };
            let down = i64::from(at) - i64::from(start);
            let past = i64::from(at) - i64::from(end);
            if (start..=end).contains(&at) {
                lines.push((down, line.text.clone()));
            } else if (-NEAR..0).contains(&down) || (1..=NEAR).contains(&past) {
                near.push((down, line.text.clone()));
            }
        }
        (!lines.is_empty()).then_some(Self {
            removed,
            start,
            lines,
            near,
        })
    }

    /// Where these lines begin in a file as it is now: where all of them
    /// read the same, what stands around them does the most, and it is the
    /// least far from where they were.
    pub fn find(&self, rows: &[Arc<ReviewRow>]) -> Option<u32> {
        let now: std::collections::HashMap<i64, &str> = side(rows, self.removed)
            .map(|(number, text, _)| (i64::from(number), text))
            .collect();
        let (first, words) = self.lines.first()?;
        let starts = now.iter().filter(|(_, text)| **text == *words);
        let starts = starts.map(|(number, _)| number - first);
        let holds = |start: i64, (down, text): &(i64, String)| {
            now.get(&(start + down)).is_some_and(|now| *now == *text)
        };
        let starts =
            starts.filter(|start| self.lines.iter().all(|one| holds(*start, one)) && *start > 0);
        let best = starts.max_by_key(|start| {
            let alike = self.near.iter().filter(|one| holds(*start, one)).count();
            let far = (start - i64::from(self.start)).abs();
            (alike, -far, *start)
        });
        best.and_then(|start| u32::try_from(start).ok())
    }

    /// Where it began, in the code it was taken from.
    pub fn start(&self) -> u32 {
        self.start
    }

    /// The row its first line is on now.
    pub fn row<'a>(&self, rows: &'a [Arc<ReviewRow>]) -> Option<&'a ReviewRow> {
        line(rows, self.removed, self.find(rows)?)
    }
}

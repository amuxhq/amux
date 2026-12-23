//! A review's rows, held file by file: what moves on a review of thousands
//! of lines is nearly always in one file, and only that one is compared.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use crate::kit::{Keyed, RowsMoved, Shared, move_rows, rows_moved};
use crate::{ReviewFileRows, ReviewPageComposer, ReviewRow, ReviewRowOf};

/// The rows of a review in reading order.
#[derive(Clone, Debug, Default)]
pub struct ReviewRows(Arc<Files>);

#[derive(Debug, Default)]
struct Files {
    files: Vec<FileRows>,
    /// One after another, once a list has asked for them.
    all: OnceLock<Arc<Vec<Arc<ReviewRow>>>>,
    last_line: OnceLock<u32>,
}

/// How they moved.
pub type ReviewMoved = RowsMoved<ReviewRow>;

#[derive(Clone, Debug)]
struct FileRows {
    path: String,
    rows: ReviewFileRows,
}

impl Keyed for ReviewRow {
    type Id = String;
    fn id(&self) -> String {
        self.key.clone()
    }
}

impl PartialEq for ReviewRows {
    fn eq(&self, other: &Self) -> bool {
        self.is(other) || self.iter().eq(other.iter())
    }
}

impl ReviewRows {
    /// The files of a page as it was just composed: the same rows as before
    /// when nothing of any file moved.
    pub(super) fn level(&mut self, page: &ReviewPageComposer) -> bool {
        let mut now = page.files();
        let mut were = self.0.files.iter();
        let same = loop {
            match (were.next(), now.next()) {
                (None, None) => break true,
                (Some(was), Some((path, rows)))
                    if was.path == path && Arc::ptr_eq(&was.rows, rows) => {}
                _ => break false,
            }
        };
        if !same {
            let files = page.files().map(|(path, rows)| FileRows {
                path: path.to_owned(),
                rows: rows.clone(),
            });
            self.0 = Arc::new(Files {
                files: files.collect(),
                all: OnceLock::new(),
                last_line: OnceLock::new(),
            });
        }
        !same
    }

    pub fn iter(&self) -> impl Iterator<Item = &ReviewRow> {
        self.shared().map(|row| &**row)
    }

    /// The rows as shared: a row that did not change between two hand-overs
    /// is the same one in both.
    pub fn shared(&self) -> impl Iterator<Item = &Arc<ReviewRow>> {
        self.0.files.iter().flat_map(|file| &*file.rows)
    }

    /// All of them, the very same until one moves.
    pub fn all(&self) -> Arc<Vec<Arc<ReviewRow>>> {
        let all = || Arc::new(self.shared().cloned().collect());
        self.0.all.get_or_init(all).clone()
    }

    /// The largest number any of its lines has, which says how much room the
    /// numbers take.
    pub fn last_line(&self) -> u32 {
        let number = |row: &ReviewRow| match &row.of {
            ReviewRowOf::Line(line) => line.new_line.max(line.old_line),
            _ => None,
        };
        let largest = || self.iter().filter_map(number).max().unwrap_or(0);
        *self.0.last_line.get_or_init(largest)
    }

    /// The files in page order, each with its path.
    pub(super) fn files(&self) -> impl DoubleEndedIterator<Item = (&str, &[Arc<ReviewRow>])> {
        self.0.files.iter().map(|file| (&*file.path, &*file.rows))
    }

    pub(super) fn file(&self, path: &str) -> Option<&[Arc<ReviewRow>]> {
        let mut files = self.files();
        files.find(|(at, _)| *at == path).map(|(_, rows)| rows)
    }

    /// How many rows the files before this one have.
    pub(super) fn before(&self, path: &str) -> usize {
        let before = self.files().take_while(|(at, _)| *at != path);
        before.map(|(_, rows)| rows.len()).sum()
    }

    /// The file a row is in, and its place there.
    pub(super) fn find(&self, key: &str) -> Option<(&str, &[Arc<ReviewRow>], usize)> {
        self.files().find_map(|(path, rows)| {
            let at = rows.iter().position(|row| row.key == key)?;
            Some((path, rows, at))
        })
    }

    pub fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// What takes `was` to these.
    pub(crate) fn since(&self, was: &Self) -> ReviewMoved {
        let places: HashMap<&str, usize> = self
            .files()
            .enumerate()
            .map(|(at, (path, _))| (path, at))
            .collect();
        // The files both have, in an order both have.
        let mut stays: HashMap<&str, ReviewMoved> = HashMap::new();
        let mut past = None;
        for (path, rows) in was.files() {
            if let Some(&at) = places.get(path)
                && past.is_none_or(|past| at > past)
            {
                past = Some(at);
                stays.insert(path, in_file(rows, &self.0.files[at].rows));
            }
        }
        let mut moved = ReviewMoved {
            removed: Vec::new(),
            inserted: Vec::new(),
            changed: Vec::new(),
        };
        let mut end = was.files().map(|(_, rows)| rows.len()).sum::<usize>();
        for (path, rows) in was.files().rev() {
            let start = end - rows.len();
            match stays.get(path) {
                Some(inside) => {
                    let removed = inside.removed.iter().map(|at| start + at);
                    moved.removed.extend(removed);
                }
                None => moved.removed.extend((start..end).rev()),
            }
            end = start;
        }
        let mut start = 0;
        for (path, rows) in self.files() {
            match stays.remove(path) {
                Some(inside) => {
                    let placed = |(at, row)| (start + at, row);
                    moved
                        .inserted
                        .extend(inside.inserted.into_iter().map(placed));
                    moved.changed.extend(inside.changed.into_iter().map(placed));
                }
                None => {
                    let rows = rows.iter().cloned().map(Shared::from);
                    moved.inserted.extend((start..).zip(rows));
                }
            }
            start += rows.len();
        }
        moved
    }

    /// These as `moved` leaves them, for a copy that is drawn and no more.
    pub(crate) fn moved(&self, moved: ReviewMoved) -> Self {
        let rows = self
            .0
            .files
            .iter()
            .flat_map(|file| file.rows.iter().cloned());
        let mut rows: Vec<Shared<ReviewRow>> = rows.map(Shared::from).collect();
        move_rows(&mut rows, moved);
        // A row nothing happened to stays the same one, so a client that
        // keeps what it drew of each row draws only those that moved.
        let rows = rows.into_iter().map(Arc::from);
        Self(Arc::new(Files {
            files: vec![FileRows {
                path: String::new(),
                rows: rows.collect(),
            }],
            all: OnceLock::new(),
            last_line: OnceLock::new(),
        }))
    }
}

/// How one file's rows moved. A row nothing happened to is the same one, so
/// those before the first change and after the last are only passed over.
fn in_file(was: &[Arc<ReviewRow>], now: &[Arc<ReviewRow>]) -> ReviewMoved {
    let same = |(was, now): &(&Arc<ReviewRow>, &Arc<ReviewRow>)| Arc::ptr_eq(was, now);
    let head = was.iter().zip(now).take_while(same).count();
    let (was, now) = (&was[head..], &now[head..]);
    let tail = was.iter().rev().zip(now.iter().rev());
    let tail = tail.take_while(same).count();
    let shared = |rows: &[Arc<ReviewRow>]| -> Vec<Shared<ReviewRow>> {
        let rows = rows[..rows.len() - tail].iter();
        rows.cloned().map(Shared::from).collect()
    };
    let moved = rows_moved(&shared(was), &shared(now));
    let placed = |(at, row)| (head + at, row);
    ReviewMoved {
        removed: moved.removed.into_iter().map(|at| head + at).collect(),
        inserted: moved.inserted.into_iter().map(placed).collect(),
        changed: moved.changed.into_iter().map(placed).collect(),
    }
}

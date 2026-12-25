//! A review's rows, held file by file: what moves on a review of thousands
//! of lines is nearly always in one file, and the others stay as they are.

use std::sync::{Arc, OnceLock};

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

#[derive(Clone, Debug)]
struct FileRows {
    path: String,
    rows: ReviewFileRows,
}

/// The rows of a file nothing moved in are shared, and not gone through.
impl PartialEq for FileRows {
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path && (Arc::ptr_eq(&self.rows, &other.rows) || self.rows == other.rows)
    }
}

impl PartialEq for ReviewRows {
    fn eq(&self, other: &Self) -> bool {
        self.is(other) || self.0.files == other.0.files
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
}

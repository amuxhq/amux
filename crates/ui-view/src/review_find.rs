//! Searching a change: its files by name, the functions and types it
//! touches, and its changed lines.

use std::collections::HashMap;

use serde::Serialize;
use wire::{ReviewFileDiff, ReviewLineKind};

use crate::find::{FoundRun, Names, found_line, name_found};
use crate::review_page::{ReviewFileHead, ReviewPageComposer};
use crate::review_rows::key;

const MOST_FILES: usize = 5;
const MOST_DEFINITIONS: usize = 6;
const MOST_LINES: usize = 100;

/// What a search of a change found, each kind nearest first and the lines in
/// page order.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ReviewFound {
    pub files: Vec<ReviewFoundFile>,
    pub definitions: Vec<ReviewFoundDefinition>,
    /// The first of the changed lines holding the words.
    pub lines: Vec<ReviewFoundLine>,
    /// How many changed lines hold them.
    pub count: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ReviewFoundFile {
    pub path: String,
    pub name: Vec<FoundRun>,
    pub folder: Vec<FoundRun>,
    pub added: u32,
    pub removed: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ReviewFoundDefinition {
    pub path: String,
    /// As [`crate::ReviewOutlineEntry::word`] says it.
    pub word: String,
    pub name: Vec<FoundRun>,
    pub gone: bool,
    pub added: u32,
    pub removed: u32,
    /// The key of the row its change starts at, once its file is open.
    pub target: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ReviewFoundLine {
    pub path: String,
    /// Added, or else removed.
    pub added: bool,
    pub text: Vec<FoundRun>,
    /// The key of its row, once its file is open.
    pub target: String,
}

impl ReviewPageComposer {
    /// Searches the page handed over last, whose bodies `files` holds those
    /// fetched of, for `words`.
    pub fn find<'a>(
        &self,
        words: &str,
        files: impl IntoIterator<Item = &'a ReviewFileDiff>,
    ) -> ReviewFound {
        find_in_change(words, self.heads(), files)
    }
}

/// Searches the files a page lists, by their heads, and the bodies of those
/// that were fetched, for `words`.
pub fn find_in_change<'a, 'b>(
    words: &str,
    heads: impl Iterator<Item = &'b ReviewFileHead>,
    files: impl IntoIterator<Item = &'a ReviewFileDiff>,
) -> ReviewFound {
    let words = words.trim();
    if words.is_empty() {
        return ReviewFound::default();
    }
    let heads: Vec<&ReviewFileHead> = heads.filter(|head| head.in_change).collect();
    let of: HashMap<&str, &ReviewFileHead> = heads
        .iter()
        .map(|head| (head.path.as_str(), *head))
        .collect();
    let names = Names::new(heads.iter().map(|head| head.path.clone()).collect());
    let mut found = ReviewFound {
        files: names
            .find(words, |_| false, MOST_FILES)
            .into_iter()
            .filter_map(|name| {
                let head = of.get(name.path.as_str())?;
                Some(ReviewFoundFile {
                    path: name.path,
                    name: name.name,
                    folder: name.folder,
                    added: head.added,
                    removed: head.removed,
                })
            })
            .collect(),
        ..ReviewFound::default()
    };
    let mut definitions: Vec<(u32, ReviewFoundDefinition)> = heads
        .iter()
        .flat_map(|head| head.outline.iter().map(move |entry| (head, entry)))
        .filter_map(|(head, entry)| {
            let (distance, name) = name_found(&entry.name, words)?;
            Some((
                distance,
                ReviewFoundDefinition {
                    path: head.path.clone(),
                    word: entry.word.clone(),
                    name,
                    gone: entry.gone,
                    added: entry.added,
                    removed: entry.removed,
                    target: entry.target.clone(),
                },
            ))
        })
        .collect();
    definitions.sort_by_key(|(distance, _)| *distance);
    definitions.truncate(MOST_DEFINITIONS);
    found.definitions = definitions.into_iter().map(|(_, entry)| entry).collect();

    // One letter is in every line.
    if words.chars().nth(1).is_none() {
        return found;
    }
    let bodies: HashMap<&str, &ReviewFileDiff> = files
        .into_iter()
        .map(|file| (file.path.as_str(), file))
        .collect();
    let bodies = heads
        .iter()
        .filter_map(|head| bodies.get(head.path.as_str()));
    for file in bodies {
        for line in file.hunks.iter().flat_map(|hunk| &hunk.lines) {
            let added = match line.kind() {
                ReviewLineKind::Added => true,
                ReviewLineKind::Removed => false,
                _ => continue,
            };
            let Some(at) = held_at(&line.text, words) else {
                continue;
            };
            found.count += 1;
            if found.lines.len() < MOST_LINES {
                found.lines.push(ReviewFoundLine {
                    path: file.path.clone(),
                    added,
                    text: found_line(&line.text, at),
                    target: key(&file.path, line.old_line, line.new_line),
                });
            }
        }
    }
    found
}

/// Where `line` holds `words`, in either case while they are typed in small
/// letters, as a search of a repository's text finds them.
fn held_at(line: &str, words: &str) -> Option<std::ops::Range<usize>> {
    let at = match words.bytes().any(|byte| byte.is_ascii_uppercase()) {
        true => line.find(words)?,
        false => line
            .as_bytes()
            .windows(words.len())
            .position(|part| part.eq_ignore_ascii_case(words.as_bytes()))?,
    };
    Some(at..at + words.len())
}

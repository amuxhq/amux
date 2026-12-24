//! What the map of a review lists, row by row: its files under their
//! folders, with what changed in them, and what a search of it finds.

use app_core::review::{ReviewMapFile, SharedFound};
use gui::list::RowId;

/// A row by what it is of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct At(pub RowId, pub Is);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Is {
    /// The folder of this file.
    Folder(usize),
    File(usize),
    /// What changed in a file, by the two of them.
    Entry(usize, usize),
    /// How many there are, where that may be more than are listed.
    Heading(&'static str, Option<u32>),
    FoundFile(usize),
    FoundDefinition(usize),
    /// The file of this line.
    FoundIn(usize),
    FoundLine(usize),
    Nothing,
}

/// A path's folder, and its name there.
pub fn parts(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

pub fn file_row(path: &str) -> RowId {
    RowId::of(("file", path))
}

/// The files under their folders, with what changed in those `opened`.
pub fn files(map: &[ReviewMapFile], opened: &[String]) -> Vec<At> {
    let mut rows = Vec::new();
    let mut here = "";
    for (at, file) in map.iter().enumerate() {
        let (folder, _) = parts(&file.path);
        if folder != here {
            here = folder;
            // After a folder's files those in none have a heading too, or
            // they would stand under that folder's.
            rows.push(At(RowId::of(("folder", folder, at)), Is::Folder(at)));
        }
        rows.push(At(file_row(&file.path), Is::File(at)));
        if opened.contains(&file.path) {
            rows.extend(file.outline.iter().enumerate().map(|(entry, it)| {
                let id = RowId::of(("entry", &file.path, &it.target, &it.scope));
                At(id, Is::Entry(at, entry))
            }));
        }
    }
    rows
}

/// What was found, and which rows of it are places to go to, in the order
/// the core counts them.
pub fn found(found: &SharedFound) -> (Vec<At>, Vec<RowId>) {
    let mut rows = Vec::new();
    let mut stops = Vec::new();
    let heading = |said, count| At(RowId::of(said), Is::Heading(said, count));
    if !found.files.is_empty() {
        rows.push(heading("Files", None));
    }
    for (at, file) in found.files.iter().enumerate() {
        let id = RowId::of(("found file", &file.path));
        stops.push(id);
        rows.push(At(id, Is::FoundFile(at)));
    }
    if !found.definitions.is_empty() {
        rows.push(heading("Functions and types", None));
    }
    for (at, it) in found.definitions.iter().enumerate() {
        let id = RowId::of(("found definition", at, &it.target));
        stops.push(id);
        rows.push(At(id, Is::FoundDefinition(at)));
    }
    if !found.lines.is_empty() {
        rows.push(heading("In the changes", Some(found.count)));
    }
    for (at, line) in found.lines.iter().enumerate() {
        if at == 0 || found.lines[at - 1].path != line.path {
            rows.push(At(RowId::of(("found in", at)), Is::FoundIn(at)));
        }
        let id = RowId::of(("found line", &line.target));
        stops.push(id);
        rows.push(At(id, Is::FoundLine(at)));
    }
    if rows.is_empty() {
        rows.push(At(RowId::of("nothing"), Is::Nothing));
    }
    (rows, stops)
}

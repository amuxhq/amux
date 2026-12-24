//! What a folder and a search of files list, row by row.

use app_core::kit::Shared;
use app_core::{FilesFound, FilesProblem, FolderRow, FolderRowOf, FoundFile, LinesChanged};
use gui::list::RowId;
use ui_format::{FileLink, FoundRun};

use crate::files as say;

/// A row by what it is of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct At(pub RowId, pub Is);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Is {
    Heading(&'static str, Count),
    File(usize),
    Lately(usize),
    /// The file of these lines.
    In(usize),
    Line(usize, usize),
    More(usize),
    Problem,
    Loading,
    Nothing,
}

/// How many there are, where that is more than are listed.
pub type Count = Option<(u32, bool)>;

/// The rows, and which of them are places to go to.
pub fn listing(found: &FilesFound, typed: bool) -> (Vec<At>, Vec<RowId>) {
    let mut rows = Vec::new();
    let heading = |said, count| At(RowId::of(said), Is::Heading(said, count));
    let files = |found: &[FoundFile], is: fn(usize) -> Is, of: &str| -> Vec<At> {
        let ids = found.iter().map(|file| RowId::of((of, &file.path)));
        ids.enumerate().map(|(at, id)| At(id, is(at))).collect()
    };
    if !found.files.is_empty() {
        let more = typed && found.files_total > found.files.len() as u32;
        let count = more.then_some((found.files_total, found.files_more));
        let title = if typed { "Files" } else { say::CHANGED };
        rows.push(heading(title, count));
        rows.extend(files(&found.files, Is::File, "found"));
    }
    if !found.lately.is_empty() {
        rows.push(heading(say::LATELY, None));
        rows.extend(files(&found.lately, Is::Lately, "lately"));
    }
    if !found.text.is_empty() {
        let count = Some((found.lines_total, found.lines_more));
        rows.push(heading(say::IN_FILES, count));
    }
    for (at, file) in found.text.iter().enumerate() {
        rows.push(At(RowId::of(("in", &file.path)), Is::In(at)));
        let lines = file.lines.iter().enumerate();
        rows.extend(lines.map(|(line, it)| {
            let id = RowId::of(("line", &file.path, it.line));
            At(id, Is::Line(at, line))
        }));
        if file.more > 0 {
            rows.push(At(RowId::of(("more", &file.path)), Is::More(at)));
        }
    }
    if found.problem.is_some() {
        rows.push(At(RowId::of("problem"), Is::Problem));
    } else if found.searching {
        rows.push(At(RowId::of("loading"), Is::Loading));
    } else if rows.is_empty() && typed {
        rows.push(At(RowId::of("nothing"), Is::Nothing));
    }
    let goes = |is: &Is| matches!(is, Is::File(_) | Is::Lately(_) | Is::Line(..));
    let stops = rows.iter().filter(|row| goes(&row.1)).map(|row| row.0);
    let stops = stops.collect();
    (rows, stops)
}

/// Why there is nothing in the list but the reason.
pub fn whole(rows: &[Shared<FolderRow>]) -> Option<&FilesProblem> {
    match rows {
        [only] => match &only.of {
            FolderRowOf::Problem { problem } => Some(problem),
            _ => None,
        },
        _ => None,
    }
}

pub fn counted(changed: Option<LinesChanged>) -> (u32, u32) {
    changed.map_or((0, 0), |it| (it.added, it.removed))
}

/// A file or folder aloud: its name, the folder it is in where that is
/// written beside it, and what changed.
pub fn said(name: &str, place: &str, changed: Option<LinesChanged>) -> String {
    let mut said = name.to_owned();
    if !place.is_empty() {
        said += &format!(", in {place}");
    }
    let (added, removed) = counted(changed);
    if added + removed > 0 {
        said += &format!(", {added} added, {removed} removed");
    }
    said
}

pub fn text(runs: &[FoundRun]) -> String {
    runs.iter().map(|run| run.text.as_str()).collect()
}

pub fn link(path: &str, line: Option<u32>) -> FileLink {
    FileLink {
        line,
        ..FileLink::whole(path)
    }
}

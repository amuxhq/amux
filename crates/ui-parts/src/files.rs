//! What files and folders say of themselves.

use app_core::files::LineRange;
use app_core::{FilesProblem, FolderRowOf};

use crate::said::bytes;

pub const SEARCH: &str = "Search files and text";
pub const FILTER: &str = "Filter these folders";
pub const CHANGED: &str = "Changed by this agent";
pub const LATELY: &str = "Opened lately";
pub const IN_FILES: &str = "In files";
pub const NOTHING: &str = "Nothing matches.";
pub const LOADING: &str = "Loading…";
pub const NEW_AGENT: &str = "New Agent Here";
pub const FIND: &str = "Find in file";
pub const EMPTY: &str = "This file is empty.";

pub fn search(repository: bool) -> &'static str {
    if repository { SEARCH } else { FILTER }
}

/// "62", or "60+" where only so many are counted.
pub fn count(total: u32, more: bool) -> String {
    format!("{total}{}", if more { "+" } else { "" })
}

pub fn more_lines(count: u32) -> String {
    match count {
        1 => "1 more line".to_owned(),
        count => format!("{count} more lines"),
    }
}

pub fn picked(lines: LineRange) -> String {
    match lines.first == lines.last {
        true => format!("Line {}", lines.first),
        false => format!("Lines {}–{}", lines.first, lines.last),
    }
}

/// Why what was asked for cannot be shown, said where it would have been.
pub fn problem(problem: &FilesProblem, device: &str, folder: bool) -> String {
    let what = if folder { "folder" } else { "file" };
    match problem {
        FilesProblem::Offline => format!("{device} is offline."),
        FilesProblem::Gone => format!("This {what} is gone."),
        FilesProblem::NotAllowed => format!("amux can’t read this {what} on {device}."),
        FilesProblem::Ask => format!("Allow amux on {device}"),
        FilesProblem::NotAFile => "This is not a file.".to_owned(),
        FilesProblem::NotAFolder => "This is not a folder.".to_owned(),
        FilesProblem::Failed { reason } => reason.clone(),
    }
}

/// More about it, where there is something to do.
pub fn detail(problem: &FilesProblem) -> Option<&'static str> {
    let asks = *problem == FilesProblem::Ask;
    asks.then_some("macOS is asking on that Mac’s own screen.")
}

pub fn not_again(why: &FilesProblem, device: &str, folder: bool) -> String {
    format!("Couldn’t read it again. {}", problem(why, device, folder))
}

/// A line that says something of the folder above it.
pub fn about(row: &FolderRowOf, device: &str) -> Option<String> {
    match row {
        FolderRowOf::Loading => Some(LOADING.to_owned()),
        FolderRowOf::Empty => Some("Empty".to_owned()),
        FolderRowOf::Cut => Some("There is more here than is listed.".to_owned()),
        FolderRowOf::Problem { problem: why } => Some(problem(why, device, true)),
        FolderRowOf::File { .. } | FolderRowOf::Folder { .. } | FolderRowOf::Other => None,
    }
}

pub fn cut(size: u64) -> String {
    format!("Only the start of this {} file is shown.", bytes(size))
}

pub fn no_preview(size: u64) -> String {
    format!("There is no preview of this file ({}).", bytes(size))
}

/// "3 of 12", or that nothing holds the words.
pub fn matches(at: Option<usize>, count: u32) -> String {
    match at {
        Some(at) => format!("{} of {count}", at + 1),
        None => "No matches".to_owned(),
    }
}

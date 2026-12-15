//! Finding names by a few typed letters, the same on every client: files by
//! their path, and the definitions of a change. Matching is local, so it
//! answers every keystroke, over a whole repository's files too.

use std::cmp::Ordering;

use serde::Serialize;

/// The most files one search answers: more than anyone reads down a list.
pub const MOST_NAMES: usize = 60;

/// A stretch of found text: what matched is lit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct FoundRun {
    pub text: String,
    pub lit: bool,
}

/// A file whose path matches what was typed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct FoundName {
    pub path: String,
    /// The last part of `path`.
    pub name: Vec<FoundRun>,
    /// The folders before it, without the last "/"; empty at the top.
    pub folder: Vec<FoundRun>,
}

/// Paths made ready to be searched by name as letters are typed.
#[derive(Clone, Debug, Default)]
pub struct Names {
    paths: Vec<String>,
    /// Each path in small letters, byte for byte as long as it is.
    lower: Vec<String>,
}

impl Names {
    pub fn new(paths: Vec<String>) -> Names {
        let lower = paths.iter().map(|path| lowered(path)).collect();
        Names { paths, lower }
    }

    pub fn paths(&self) -> &[String] {
        &self.paths
    }

    /// The paths matching `words`, nearest first, at most `most`: a name
    /// holding them as typed, then a path holding them, then a name with
    /// their letters in order, then every word anywhere in the path. With a
    /// "/", what stands before the last one narrows by folder ("view/fp").
    /// Those `first` answers for come before others as near.
    pub fn find(&self, words: &str, first: impl Fn(&str) -> bool, most: usize) -> Vec<FoundName> {
        let words = lowered(words.trim());
        if words.is_empty() {
            return Vec::new();
        }
        let mut hits = Vec::new();
        let mut found: Vec<(u32, usize)> = self
            .lower
            .iter()
            .enumerate()
            .filter_map(|(at, path)| {
                let distance = distance(path, &words, &mut hits)?;
                let nearer = if first(&self.paths[at]) { CHANGED } else { 0 };
                Some((distance.saturating_sub(nearer), at))
            })
            .collect();
        let nearest = |a: &(u32, usize), b: &(u32, usize)| -> Ordering {
            (a.0, self.paths[a.1].as_str()).cmp(&(b.0, self.paths[b.1].as_str()))
        };
        if found.len() > most {
            found.select_nth_unstable_by(most, nearest);
            found.truncate(most);
        }
        found.sort_unstable_by(nearest);
        found
            .into_iter()
            .map(|(_, at)| {
                let path = &self.paths[at];
                distance(&self.lower[at], &words, &mut hits);
                let name = path.rfind('/').map_or(0, |slash| slash + 1);
                FoundName {
                    path: path.clone(),
                    name: lit(path, name..path.len(), &hits),
                    folder: lit(path, 0..name.saturating_sub(1), &hits),
                }
            })
            .collect()
    }
}

/// `name` matched against `words` as a definition's name is: how far it is
/// from them, and its runs.
pub(crate) fn name_found(name: &str, words: &str) -> Option<(u32, Vec<FoundRun>)> {
    let (low, words) = (lowered(name), lowered(words.trim()));
    let mut hits = Vec::new();
    let distance = match low.find(&words) {
        Some(at) => {
            hits.extend(at..at + words.len());
            at as u32
        }
        None => 100 + letters(&low, &words, 0, &mut hits)?,
    };
    Some((distance, lit(name, 0..name.len(), &hits)))
}

/// The most places one search of a file names; it counts them all.
const MOST_IN_FILE: usize = 1_000;

/// Where the text of one file holds what was typed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct FoundInFile {
    /// The first of them, in the order they come.
    pub places: Vec<FoundPlace>,
    /// How many there are.
    pub count: u32,
}

/// One place words were found in a file: on a line, counted from 1, from
/// `start` to `end` in it, counted in UTF-16 units as native text views
/// count.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct FoundPlace {
    pub line: u32,
    pub start: u32,
    pub end: u32,
}

/// Every place `text` holds `words`, as [`held_in`] finds them.
pub fn find_in_text(text: &str, words: &str) -> FoundInFile {
    let mut found = FoundInFile::default();
    if words.is_empty() {
        return found;
    }
    for (number, line) in (1..).zip(text.split('\n')) {
        // Units are counted along the line, from one place to the next.
        let (mut units, mut from) = (0, 0);
        for at in held_in(line, words) {
            found.count += 1;
            if found.places.len() == MOST_IN_FILE {
                continue;
            }
            units += line[from..at.start].encode_utf16().count() as u32;
            let start = units;
            units += line[at.clone()].encode_utf16().count() as u32;
            from = at.end;
            found.places.push(FoundPlace {
                line: number,
                start,
                end: units,
            });
        }
    }
    found
}

/// Where `line` holds `words`, one after another: in either case while
/// they are typed in small letters, as a search of a repository's text
/// finds them.
pub(crate) fn held_in<'a>(
    line: &'a str,
    words: &'a str,
) -> impl Iterator<Item = std::ops::Range<usize>> + 'a {
    let (bytes, sought) = (line.as_bytes(), words.as_bytes());
    let exact = sought.iter().any(u8::is_ascii_uppercase);
    let mut at = 0;
    std::iter::from_fn(move || {
        while !sought.is_empty() && at + sought.len() <= bytes.len() {
            let part = &bytes[at..at + sought.len()];
            // A byte that begins a letter never equals one inside another,
            // and only ASCII letters change case: what matches starts and
            // ends on letters.
            let held = match exact {
                true => part == sought,
                false => part.eq_ignore_ascii_case(sought),
            };
            if held {
                at += sought.len();
                return Some(at - sought.len()..at);
            }
            at += 1;
        }
        None
    })
}

/// A line found by the text in `matched`, as a row of a list shows it: from
/// a little before the match, on one line, without its indentation.
pub fn found_line(line: &str, matched: std::ops::Range<usize>) -> Vec<FoundRun> {
    /// Characters of the line shown before the match, and after its start.
    const BEFORE: usize = 26;
    const AFTER: usize = 160;
    let start = floor(line, matched.start);
    let end = floor(line, matched.end).max(start);
    let indent = line.len() - line.trim_start().len();
    let back = line[..start]
        .char_indices()
        .rev()
        .nth(BEFORE - 1)
        .map_or(0, |(at, _)| at);
    let (from, cut) = match back > indent {
        true => (back, true),
        false => (indent.min(start), false),
    };
    let to = line[start..]
        .char_indices()
        .nth(AFTER)
        .map_or(line.len(), |(at, _)| start + at)
        .max(end);
    let before = format!("{}{}", if cut { "…" } else { "" }, &line[from..start]);
    let after = format!(
        "{}{}",
        &line[end..to],
        if to < line.len() { "…" } else { "" }
    );
    [
        (before, false),
        (line[start..end].to_owned(), true),
        (after, false),
    ]
    .into_iter()
    .filter(|(text, _)| !text.is_empty())
    .map(|(text, lit)| FoundRun { text, lit })
    .collect()
}

/// How much nearer a file that changed is than one that did not.
const CHANGED: u32 = 25;

/// How far `path` is from `words`, and in `hits` the bytes that matched;
/// None when it does not match. Both are in small letters.
fn distance(path: &str, words: &str, hits: &mut Vec<usize>) -> Option<u32> {
    hits.clear();
    let name = path.rfind('/').map_or(0, |slash| slash + 1);
    let length = (path.len() - name) as u32;
    if words.contains('/') {
        return Some(in_folders(path, words, name, hits)? + length + path.len() as u32 / 8);
    }
    if let Some(at) = path[name..].find(words) {
        hits.extend(name + at..name + at + words.len());
        return Some(length + if at == 0 { 30 } else { 60 });
    }
    if let Some(spread) = letters(path, words, name, hits) {
        return Some(200 + spread + length);
    }
    if let Some(at) = path.find(words) {
        hits.extend(at..at + words.len());
        return Some(110 + path.len() as u32 / 2);
    }
    if words.contains(' ') {
        for word in words.split_whitespace() {
            let at = path.rfind(word)?;
            hits.extend(at..at + word.len());
        }
        return Some(400 + path.len() as u32);
    }
    None
}

/// `words` with a "/" in them: each part before the last is found in a
/// folder's name, in order, and the last in the file's own name, from `name`.
fn in_folders(path: &str, words: &str, name: usize, hits: &mut Vec<usize>) -> Option<u32> {
    let (folders, last) = words.rsplit_once('/')?;
    let mut distance = 0;
    let mut from = 0;
    for part in folders.split('/').filter(|part| !part.is_empty()) {
        // The nearest of the folders still ahead, the first when alike.
        let mut best: Option<(u32, usize, Vec<usize>)> = None;
        let mut at = from;
        while at < name {
            let end = at + path[at..].find('/')?;
            let folder = &path[at..end];
            let mut lit = Vec::new();
            let near = match folder.find(part) {
                Some(_) if folder == part => Some((0, at)),
                Some(found) => Some((10 + (folder.len() - part.len()) as u32, at + found)),
                None => None,
            };
            let near = match near {
                Some((near, start)) => {
                    lit.extend(start..start + part.len());
                    Some(near)
                }
                None => letters(&path[..end], part, at, &mut lit).map(|spread| 60 + spread),
            };
            if let Some(near) = near
                && best.as_ref().is_none_or(|(held, ..)| near < *held)
            {
                best = Some((near, end + 1, lit));
            }
            at = end + 1;
        }
        let (near, next, lit) = best?;
        distance += near;
        from = next;
        hits.extend(lit);
    }
    if last.is_empty() {
        return Some(distance);
    }
    if let Some(at) = path[name..].find(last) {
        hits.extend(name + at..name + at + last.len());
        return Some(distance + if at == 0 { 0 } else { 30 });
    }
    let spread = letters(path, last, name, hits)?;
    Some(distance + 120 + spread)
}

/// The letters of `words` in `path` from the byte `from`, in order, pushed
/// to `hits`: how far the last is from the first. Spaces are passed over.
fn letters(path: &str, words: &str, from: usize, hits: &mut Vec<usize>) -> Option<u32> {
    let begun = hits.len();
    let mut at = from;
    for letter in words.chars().filter(|letter| *letter != ' ') {
        let Some(found) = path[at..].find(letter) else {
            hits.truncate(begun);
            return None;
        };
        let end = at + found + letter.len_utf8();
        hits.extend(at + found..end);
        at = end;
    }
    let first = *hits.get(begun)?;
    Some((at - 1 - first) as u32)
}

/// `text` in small letters, each character's bytes where they were: one
/// whose small letter is another length stays as it is.
fn lowered(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    text.chars()
        .map(|letter| {
            let mut small = letter.to_lowercase();
            match (small.next(), small.next()) {
                (Some(small), None) if small.len_utf8() == letter.len_utf8() => small,
                _ => letter,
            }
        })
        .collect()
}

/// The part `of` of `text` as runs, the bytes in `hits` lit.
fn lit(text: &str, of: std::ops::Range<usize>, hits: &[usize]) -> Vec<FoundRun> {
    let mut runs: Vec<FoundRun> = Vec::new();
    for (at, letter) in text[of.clone()].char_indices() {
        let lit = hits.contains(&(of.start + at));
        match runs.last_mut() {
            Some(run) if run.lit == lit => run.text.push(letter),
            _ => runs.push(FoundRun {
                text: letter.into(),
                lit,
            }),
        }
    }
    runs
}

fn floor(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(words: &str, paths: &[&str]) -> Vec<String> {
        let names = Names::new(paths.iter().map(|path| path.to_string()).collect());
        names
            .find(words, |path| path.starts_with("changed/"), MOST_NAMES)
            .into_iter()
            .map(|name| {
                let runs = |runs: &[FoundRun]| -> String {
                    runs.iter()
                        .map(|run| match run.lit {
                            true => format!("[{}]", run.text),
                            false => run.text.clone(),
                        })
                        .collect()
                };
                match name.folder.is_empty() {
                    true => runs(&name.name),
                    false => format!("{}/{}", runs(&name.folder), runs(&name.name)),
                }
            })
            .collect()
    }

    #[test]
    fn a_name_as_typed_comes_before_letters_and_a_shorter_one_first() {
        assert_eq!(
            found(
                "files",
                &[
                    "src/my_files.rs",
                    "src/files.rs",
                    "src/f/inlines_x.rs",
                    "src/files_and_more.rs",
                    "files/a.rs",
                    "src/find_lines.rs",
                ]
            ),
            [
                "src/[files].rs",
                "src/[files]_and_more.rs",
                "src/my_[files].rs",
                "[files]/a.rs",
                "src/[fi]nd_[l]in[es].rs",
            ]
        );
        assert_eq!(found("FP", &["ui/File_Page.rs"]), ["ui/[F]ile_[P]age.rs"]);
        assert!(found("xyz", &["a.rs"]).is_empty());
        assert!(found("  ", &["a.rs"]).is_empty());
    }

    #[test]
    fn a_slash_narrows_by_folder() {
        let paths = [
            "crates/node/src/files.rs",
            "crates/ui-view/src/file_page.rs",
            "crates/ui-view/src/files.rs",
            "docs/view.md",
        ];
        assert_eq!(
            found("view/fi", &paths),
            [
                "crates/ui-[view]/src/[fi]les.rs",
                "crates/ui-[view]/src/[fi]le_page.rs"
            ]
        );
        // Parts are found in order, and letters of a folder will do.
        assert_eq!(
            found("uv/src/fp", &paths),
            ["crates/[u]i-[v]iew/[src]/[f]ile_[p]age.rs"]
        );
        assert!(found("src/view/fi", &paths).is_empty());
        // Nothing after the slash lists what the folder holds.
        assert_eq!(found("docs/", &paths), ["[docs]/view.md"]);
        // An exact folder comes before one that only holds the word.
        assert_eq!(
            found("node/a", &["my-node/a.rs", "lib/node/a.rs"]),
            ["lib/[node]/[a].rs", "my-[node]/[a].rs"]
        );
    }

    #[test]
    fn words_are_found_in_any_order() {
        assert_eq!(
            found(
                "page view",
                &["crates/ui-view/src/file_page.rs", "a/page.rs"]
            ),
            ["crates/ui-[view]/src/file_[page].rs"]
        );
    }

    #[test]
    fn a_changed_file_comes_before_one_as_near() {
        assert_eq!(
            found("mod", &["a/mod.rs", "changed/mod.rs"]),
            ["changed/[mod].rs", "a/[mod].rs"]
        );
    }

    #[test]
    fn letters_of_any_script_match_in_either_case() {
        assert_eq!(found("über", &["docs/Über.md"]), ["docs/[Über].md"]);
        assert_eq!(found("i", &["İi.md"]), ["İ[i].md"]);
    }

    #[test]
    fn only_so_many_are_answered_the_nearest() {
        let names = Names::new((0..500).map(|n| format!("src/{n:03}a.rs")).collect());
        let found = names.find("a", |path| path == "src/499a.rs", 3);
        let paths: Vec<&str> = found.iter().map(|name| name.path.as_str()).collect();
        assert_eq!(paths, ["src/499a.rs", "src/000a.rs", "src/001a.rs"]);
    }

    #[test]
    fn a_file_is_searched_in_either_case_until_a_capital_is_typed() {
        let text = "Open é.open(OPEN)\nnothing\n  open";
        let places = |words| -> Vec<(u32, u32, u32)> {
            let found = find_in_text(text, words).places.into_iter();
            found.map(|at| (at.line, at.start, at.end)).collect()
        };
        assert_eq!(
            places("open"),
            [(1, 0, 4), (1, 7, 11), (1, 12, 16), (3, 2, 6)]
        );
        assert_eq!(places("OPEN"), [(1, 12, 16)]);
        assert_eq!(places("é.o"), [(1, 5, 8)]);
    }

    #[test]
    fn a_found_line_starts_a_little_before_its_match() {
        let text = |line: &str, matched| -> Vec<String> {
            found_line(line, matched)
                .into_iter()
                .map(|run| run.text)
                .collect()
        };
        assert_eq!(text("    let open = 1;", 8..12), ["let ", "open", " = 1;"]);
        let long = format!("{}open{}", "x".repeat(40), "y".repeat(300));
        let cut = text(&long, 40..44);
        assert_eq!(cut[0], format!("…{}", "x".repeat(26)));
        assert!(cut[2].ends_with('…'));
    }
}

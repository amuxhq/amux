//! The files an agent's text names, as links a person can open. Read from
//! the text alone, with no disk to ask: a path that names nothing says so
//! when it is opened, so the reading only has to be right about words that
//! were never paths.

use serde::{Deserialize, Serialize};

/// A file the text names, and the lines of it when it says.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, uniffi::Record)]
pub struct FileLink {
    /// As written: absolute, from the home (`~/…`), or from the agent's
    /// folder. [`file_path`] makes it one the agent's host reads.
    pub path: String,
    /// The line named, or the first of several. Counted from 1.
    #[uniffi(default = None)]
    pub line: Option<u32>,
    /// The last of several lines.
    #[uniffi(default = None)]
    pub last_line: Option<u32>,
}

impl FileLink {
    /// The file a markdown link leads to. None for an address, a place in
    /// the text, or a folder.
    pub(crate) fn target(target: &str) -> Option<FileLink> {
        let local = match target.strip_prefix("file://") {
            // `file:///C:/x` is `C:/x`; `file:///x` is `/x`.
            Some(rest) => match rest.strip_prefix('/') {
                Some(drive) if has_drive(drive) => drive,
                _ if rest.starts_with('/') => rest,
                _ => return None,
            },
            None => target,
        };
        let (path, lines) = split_lines(local);
        let path = percent_decoded(path);
        names_a_file(&path).then(|| FileLink::new(&path, lines))
    }

    /// The file inline code names. Code holds much else with a dot in
    /// it (`self.state`), so the name needs a folder or a line beside it.
    pub(crate) fn code(code: &str) -> Option<FileLink> {
        let (path, lines) = split_lines(code);
        let placed = path.contains(['/', '\\']) || lines.0.is_some();
        (placed && !path.contains(char::is_whitespace) && names_a_file(path))
            .then(|| FileLink::new(path, lines))
    }

    /// The file a step read, when what it names is one: a provider that
    /// reads through its shell names the command instead.
    pub(crate) fn read(subject: &str) -> Option<FileLink> {
        names_a_file(subject).then(|| FileLink::whole(subject))
    }

    /// The whole file at `path`.
    pub fn whole(path: &str) -> FileLink {
        FileLink::new(path, (None, None))
    }

    fn new(path: &str, (line, last_line): Lines) -> FileLink {
        FileLink {
            path: path.to_owned(),
            line,
            last_line,
        }
    }
}

/// `path`, as an agent started in `folder` wrote it, as its host reads it:
/// a relative path is from that folder. The host may run another OS than
/// the client, so the paths' own shape says how they join.
#[uniffi::export]
pub fn file_path(folder: &str, path: &str) -> String {
    if is_absolute(path) || folder.is_empty() {
        return path.to_owned();
    }
    let separator = if has_drive(folder) || folder.starts_with("\\\\") {
        '\\'
    } else {
        '/'
    };
    let mut rest = path;
    while let Some(after) = rest.strip_prefix("./").or_else(|| rest.strip_prefix(".\\")) {
        rest = after;
    }
    let folder = folder.trim_end_matches(['/', separator]);
    format!("{folder}{separator}{rest}")
}

/// `link` as the file at `path` means it: a relative path in a file is from
/// the file's own folder, not the agent's.
#[uniffi::export]
pub fn link_in_file(path: &str, link: &FileLink) -> FileLink {
    let folder = path.rfind(['/', '\\']).map_or("", |at| &path[..=at]);
    FileLink {
        path: file_path(folder, &link.path),
        ..link.clone()
    }
}

type Lines = (Option<u32>, Option<u32>);

/// `text` with its `%20`s as the characters they stand for; as it is when
/// they stand for no text.
fn percent_decoded(text: &str) -> String {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let [first, after @ ..] = rest {
        let hex = |byte: u8| char::from(byte).to_digit(16);
        if let [b'%', high, low, after @ ..] = rest
            && let (Some(high), Some(low)) = (hex(*high), hex(*low))
        {
            bytes.push((high * 16 + low) as u8);
            rest = after;
        } else {
            bytes.push(*first);
            rest = after;
        }
    }
    String::from_utf8(bytes).unwrap_or_else(|_| text.to_owned())
}

fn has_drive(path: &str) -> bool {
    matches!(path.as_bytes(), [drive, b':', b'/' | b'\\', ..] if drive.is_ascii_alphabetic())
}

fn is_absolute(path: &str) -> bool {
    path.starts_with('/')
        || path.starts_with("~/")
        || path.starts_with("~\\")
        || path.starts_with("\\\\")
        || has_drive(path)
}

/// `text` without the lines it ends in, and those lines: `:12`, `:12:5`
/// (a column, which no client goes to), `:12-20`, `#L12`, `#L12-L20`,
/// `#L12C5`.
fn split_lines(text: &str) -> (&str, Lines) {
    if let Some((path, lines)) = text.rsplit_once('#') {
        return match lines.strip_prefix('L').and_then(range) {
            Some(lines) => (path, lines),
            // A heading in the file.
            None => (path, (None, None)),
        };
    }
    let Some((before, last)) = text.rsplit_once(':') else {
        return (text, (None, None));
    };
    let Some(lines) = range(last) else {
        return (text, (None, None));
    };
    match before.rsplit_once(':') {
        Some((path, line)) if lines.1.is_none() => match number(line) {
            Some(line) => (path, (Some(line), None)),
            None => (before, lines),
        },
        _ => (before, lines),
    }
}

fn range(text: &str) -> Option<Lines> {
    let Some((first, last)) = text.split_once(['-', '–']) else {
        return Some((Some(number(without_column(text))?), None));
    };
    let first = number(without_column(first))?;
    let last = number(without_column(last.strip_prefix('L').unwrap_or(last)))?;
    Some((Some(first), (last > first).then_some(last)))
}

/// `12C5` as `12`.
fn without_column(text: &str) -> &str {
    text.split_once('C').map_or(text, |(line, _)| line)
}

fn number(text: &str) -> Option<u32> {
    let digits = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    digits
        .then(|| text.parse().ok())
        .flatten()
        .filter(|line| *line > 0)
}

/// Whether `path` reads as a file's: its last part has an extension or is a
/// name files go by without one, and nothing in it says address, pattern or
/// elision.
fn names_a_file(path: &str) -> bool {
    const NEVER: [char; 11] = ['*', '?', '<', '>', '|', '"', '`', '$', '{', '}', '…'];
    let after_drive = if has_drive(path) { &path[2..] } else { path };
    if after_drive.contains(':') || path.contains(NEVER) || path.contains(char::is_control) {
        return false;
    }
    // One slash starts a path and two an address without its scheme; one
    // backslash starts an escape (`\w+.rs`) and two a Windows share.
    if path.starts_with("//") || (path.starts_with('\\') && !path.starts_with("\\\\")) {
        return false;
    }
    let mut parts = path.split(['/', '\\']);
    if path.split(['/', '\\']).any(|part| part == "...") {
        return false;
    }
    let first = parts.next().unwrap_or_default();
    let name = parts.next_back().unwrap_or(first);
    let alone = name.len() == path.len();
    if !is_absolute(path) && is_a_domain(first, alone) {
        return false;
    }
    is_a_file_name(name)
}

/// Whether a relative path's first part is a web address's domain. `.sh`
/// and `.rs` are domains in front of a path and files on their own.
fn is_a_domain(part: &str, alone: bool) -> bool {
    const DOMAINS: [&str; 9] = [
        "com", "org", "net", "io", "dev", "ai", "gov", "edu", "example",
    ];
    part.rsplit_once('.').is_some_and(|(before, last)| {
        !before.is_empty()
            && before != "."
            && (DOMAINS.contains(&last) || (!alone && ["sh", "rs"].contains(&last)))
    })
}

fn is_a_file_name(name: &str) -> bool {
    const BARE: [&str; 24] = [
        "BUCK",
        "BUILD",
        "CODEOWNERS",
        "Containerfile",
        "Dockerfile",
        "Gemfile",
        "Justfile",
        "LICENSE",
        "Makefile",
        "PACKAGE",
        "Podfile",
        "Procfile",
        "README",
        "Rakefile",
        "justfile",
        ".bashrc",
        ".dockerignore",
        ".editorconfig",
        ".env",
        ".gitattributes",
        ".gitignore",
        ".npmrc",
        ".profile",
        ".zshrc",
    ];
    if BARE.contains(&name) {
        return true;
    }
    // A version's last part (`2.1.312`) has no letter.
    name.rsplit_once('.').is_some_and(|(stem, extension)| {
        !stem.is_empty()
            && stem != "."
            && extension.len() <= 12
            && extension
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
            && extension.contains(|c: char| c.is_ascii_alphabetic())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(path: &str, line: Option<u32>, last_line: Option<u32>) -> Option<FileLink> {
        Some(FileLink::new(path, (line, last_line)))
    }

    #[test]
    fn code_names_a_file_with_a_folder_or_a_line() {
        for (code, path, line, last) in [
            ("src/main.rs", "src/main.rs", None, None),
            ("main.rs:12", "main.rs", Some(12), None),
            ("run.sh:3", "run.sh", Some(3), None),
            ("src/main.rs:12:5", "src/main.rs", Some(12), None),
            ("src/main.rs:12-20", "src/main.rs", Some(12), Some(20)),
            ("src/main.rs#L12-L20", "src/main.rs", Some(12), Some(20)),
            ("src/main.rs#L12C3", "src/main.rs", Some(12), None),
            ("./a/../b.ts", "./a/../b.ts", None, None),
            ("/etc/nginx/nginx.conf", "/etc/nginx/nginx.conf", None, None),
            ("~/src/app/justfile", "~/src/app/justfile", None, None),
            ("app/(shop)/[id].tsx", "app/(shop)/[id].tsx", None, None),
            ("C:\\app\\main.rs:7", "C:\\app\\main.rs", Some(7), None),
            ("src\\main.rs", "src\\main.rs", None, None),
            (
                ".github/workflows/ci.yml",
                ".github/workflows/ci.yml",
                None,
                None,
            ),
            ("web/.env.local", "web/.env.local", None, None),
        ] {
            assert_eq!(FileLink::code(code), link(path, line, last), "{code}");
        }
    }

    #[test]
    fn code_that_is_no_file_is_not_a_link() {
        for code in [
            "main.rs",
            "self.state",
            "and/or",
            "origin/main",
            "crates/node/",
            "amux/0.23.46",
            "2.1.312/4.5",
            "cat src/main.rs",
            "src/*.rs",
            "src/{a,b}.rs",
            "$HOME/x.rs",
            "src/.../main.rs",
            "…/main.rs",
            "github.com/amuxhq/amux/main.rs",
            "docs.rs/serde/index.html",
            "https://example.com/a.html",
            "//example.com/a.html",
            "example.com:443",
            "localhost:3000/a.html",
            "127.0.0.1:80",
            "host:/etc/a.conf",
            "\\w+/x.rs",
            "../..",
            "~/.claude",
            "/",
            "",
        ] {
            assert_eq!(FileLink::code(code), None, "{code}");
        }
    }

    #[test]
    fn a_links_target_is_a_file_unless_it_is_an_address() {
        for (target, path, line) in [
            ("README.md", "README.md", None),
            ("/app/src/calc.py:2", "/app/src/calc.py", Some(2)),
            ("docs/My%20notes.md#L4", "docs/My notes.md", Some(4)),
            ("docs/WIRE.md#changes", "docs/WIRE.md", None),
            ("file:///tmp/a.txt", "/tmp/a.txt", None),
            ("file:///C:/app/a.txt", "C:/app/a.txt", None),
        ] {
            assert_eq!(FileLink::target(target), link(path, line, None), "{target}");
        }
        for target in [
            "https://example.com/a.html",
            "mailto:ada@example.com",
            "amux://callback",
            "example.com",
            "#changes",
            "docs/",
            "file://server/a.txt",
        ] {
            assert_eq!(FileLink::target(target), None, "{target}");
        }
    }

    #[test]
    fn a_relative_link_in_a_file_is_from_the_files_folder() {
        for (file, link, whole) in [
            ("/app/docs/README.md", "WIRE.md", "/app/docs/WIRE.md"),
            ("/README.md", "docs/WIRE.md", "/docs/WIRE.md"),
            ("/app/README.md", "/etc/a.conf", "/etc/a.conf"),
            ("C:\\app\\README.md", "a.md", "C:\\app\\a.md"),
        ] {
            let link = link_in_file(file, &FileLink::whole(link));
            assert_eq!(link.path, whole, "{file}");
        }
    }

    #[test]
    fn a_relative_path_is_from_the_agents_folder() {
        for (folder, path, whole) in [
            ("/work/app", "src/main.rs", "/work/app/src/main.rs"),
            ("/work/app/", "./a.rs", "/work/app/a.rs"),
            ("/", "a.rs", "/a.rs"),
            ("/work/app", "../b/a.rs", "/work/app/../b/a.rs"),
            ("/work/app", "/etc/a.conf", "/etc/a.conf"),
            ("/work/app", "~/a.conf", "~/a.conf"),
            ("C:\\work", "src/main.rs", "C:\\work\\src/main.rs"),
            ("C:\\work", "D:\\a.rs", "D:\\a.rs"),
            ("C:\\", "a.rs", "C:\\a.rs"),
            ("\\\\wsl\\home", "a.rs", "\\\\wsl\\home\\a.rs"),
        ] {
            assert_eq!(file_path(folder, path), whole, "{folder} {path}");
        }
    }
}

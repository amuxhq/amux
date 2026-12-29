//! What a file such as `.env` says: which of it are keys, and which of it is
//! new. An agent's own script may hold its settings and never its keys, a
//! person sees a key only where they look at its line, and what an agent added
//! is offered for later sandboxes by its names.

use std::ops::Range;

/// Shorter ones are anywhere by chance.
pub const SHORTEST: usize = 8;

/// One variable such a file sets.
#[derive(Clone, PartialEq, Eq)]
pub struct Setting<'a> {
    pub name: &'a str,
    /// Without the quotes around it, or what is said after it.
    pub value: &'a str,
    /// The lines that set it, whole.
    pub lines: Range<usize>,
}

/// The variables such a file sets, and whether that is all there is in it. A
/// value in quotes may go over several lines.
pub fn settings(text: &str) -> (Vec<Setting<'_>>, bool) {
    let (mut found, mut is_all) = (Vec::new(), true);
    let mut at = 0;
    while at < text.len() {
        let from = at;
        let line = text[at..].split_inclusive('\n').next().unwrap_or_default();
        at += line.len();
        let line = line.trim();
        let line = line.strip_prefix("export ").unwrap_or(line);
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let setting = line.split_once('=').filter(|(name, value)| {
            let plain = |c: char| c.is_ascii_alphanumeric() || "_.-".contains(c);
            // A key in base64 may end in some of these.
            let is_key = value.trim_matches('=').is_empty() && is_random(name.trim());
            !name.trim().is_empty() && name.trim().chars().all(plain) && !is_key
        });
        let Some((name, value)) = setting else {
            is_all = false;
            continue;
        };
        let value = value.trim();
        let quote = value.chars().next().filter(|first| "\"'`".contains(*first));
        let value = match quote {
            None => value.split(" #").next().unwrap_or(value).trim(),
            Some(quote) => {
                let start = place(text, value).start + 1;
                let end = text[start..].find(quote);
                let end = end.map_or(text.len(), |end| start + end);
                let rest = text[end..].find('\n').map_or(text.len(), |it| end + it + 1);
                at = at.max(rest);
                &text[start..end]
            }
        };
        found.push(Setting {
            name: name.trim(),
            value,
            lines: from..at,
        });
    }
    (found, is_all)
}

/// Where in `text` its `part` is.
fn place(text: &str, part: &str) -> Range<usize> {
    let start = part.as_ptr() as usize - text.as_ptr() as usize;
    start..start + part.len()
}

/// Where the keys in `text` are, in order and each within one line: what is
/// dots until a person looks at that line.
pub fn keys(text: &str) -> Vec<Range<usize>> {
    let (settings, _) = settings(text);
    let of_settings = settings.iter();
    let of_settings = of_settings.flat_map(|it| telling(it.name, it.value));
    let mut keys: Vec<_> = (of_settings.chain(made(text)))
        .flat_map(str::lines)
        .map(|part| place(text, part))
        .filter(|part| !part.is_empty())
        .collect();
    keys.sort_by_key(|part| part.start);
    let mut apart: Vec<Range<usize>> = Vec::new();
    for part in keys {
        match apart.last_mut().filter(|last| part.start <= last.end) {
            Some(last) => last.end = last.end.max(part.end),
            None => apart.push(part),
        }
    }
    apart
}

/// A variable one text sets and another does not.
#[derive(Clone, PartialEq, Eq)]
pub struct Added {
    pub name: String,
    pub value: String,
    /// The lines that set it, which end one.
    pub lines: String,
}

/// What `now` sets that `was` does not: each name once, as its last lines there
/// have it, which is what a program goes by.
pub fn added(was: &str, now: &str) -> Vec<Added> {
    let (before, _) = settings(was);
    let (after, _) = settings(now);
    let mut added: Vec<Added> = Vec::new();
    for it in after {
        if before.iter().any(|old| old.name == it.name) {
            continue;
        }
        let mut lines = now[it.lines].to_owned();
        if !lines.ends_with('\n') {
            lines.push('\n');
        }
        added.retain(|one| one.name != it.name);
        added.push(Added {
            name: it.name.to_owned(),
            value: it.value.to_owned(),
            lines,
        });
    }
    added
}

/// Whether lines may be added to the file at `path`, which is shared already or
/// is not: what a sandbox says is no way to put any other file into later ones.
pub fn takes_lines(path: &str, is_shared: bool) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    is_shared || name.starts_with(".env")
}

/// `text` with those of `lines` that set what it doesn't, after what it has.
pub fn with_added(text: &str, lines: &str) -> String {
    let mut whole = text.to_owned();
    for one in added(text, lines) {
        if !whole.is_empty() && !whole.ends_with('\n') {
            whole.push('\n');
        }
        whole.push_str(&one.lines);
    }
    whole
}

/// The parts of a setting's value that would give something away wherever
/// they were found: the password in an address, each line of a key, a value
/// whose name says that it is secret or that nobody would pick by hand. One
/// that is secret by its name is so whole too: a password may be words none
/// of which says anything.
pub fn telling<'a>(name: &str, value: &'a str) -> Vec<&'a str> {
    const SAY_SO: [&str; 10] = [
        "KEY",
        "SECRET",
        "TOKEN",
        "PASS",
        "PWD",
        "CREDENTIAL",
        "PRIVATE",
        "AUTH",
        "SALT",
        "SIGNATURE",
    ];
    let name = name.to_uppercase();
    let says_so = SAY_SO.iter().any(|word| name.contains(word));
    let whole = [value].into_iter().filter(|_| says_so);
    let parts = value.split(['\n', '"', '\'', ' ', ',']);
    // A key's lines are often written as one, with `\n` between.
    let parts = parts.flat_map(|part| part.split("\\n"));
    parts
        .flat_map(|part| match part.split_once("://") {
            None => vec![(part, says_so)],
            Some((_, rest)) => {
                let (before, query) = rest.split_once('?').unwrap_or((rest, ""));
                let (user, place) = match before.rsplit_once('@') {
                    Some((user, place)) => (Some(user), place),
                    None => (None, before),
                };
                let password = user.and_then(|user| user.split_once(':'));
                let whole = says_so.then_some((part, true));
                password
                    .map(|(_, password)| (password, true))
                    .into_iter()
                    .chain(
                        user.filter(|_| password.is_none())
                            .map(|user| (user, false)),
                    )
                    .chain(query.split('&').filter_map(|pair| {
                        let (_, value) = pair.split_once('=')?;
                        Some((value, false))
                    }))
                    .chain(place.split('/').map(|part| (part, false)))
                    .chain(whole)
                    .collect()
            }
        })
        .filter(|(part, sure)| part.len() >= SHORTEST && (*sure || is_random(part)))
        .map(|(part, _)| part)
        .filter(|part| !says_so || *part != value)
        .chain(whole)
        .collect()
}

/// The parts of a file of any form that look made by a machine. Not its every
/// line: any script may say `adapter: postgresql`.
pub fn made(text: &str) -> Vec<&str> {
    let words = text.split(|c: char| c.is_whitespace() || "\"'`,;<>".contains(c));
    words
        .flat_map(|word| word.split("\\n"))
        .flat_map(|word| match word.contains("://") {
            true => telling("", word),
            false => {
                let parts = word.split([':', '=']);
                parts.filter(|part| is_random(part)).collect()
            }
        })
        .collect()
}

/// Whether `text` looks made by a machine: a long run of letters and digits
/// mixed, or the shape of a UUID.
fn is_random(text: &str) -> bool {
    let is_mixed = |run: &str| {
        run.bytes().any(|byte| byte.is_ascii_digit())
            && run.bytes().any(|byte| byte.is_ascii_alphabetic())
    };
    let hex = |run: &str| run.bytes().all(|byte| byte.is_ascii_hexdigit());
    let uuid = text.split('-').map(str::len).eq([8, 4, 4, 4, 12]) && text.split('-').all(hex);
    let runs = text.split(|c: char| !(c.is_ascii_alphanumeric() || "+/=".contains(c)));
    uuid || runs.into_iter().any(|run| run.len() >= 16 && is_mixed(run))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hidden(text: &str) -> String {
        let mut shown = text.to_owned();
        for key in keys(text).into_iter().rev() {
            shown.replace_range(key, "*");
        }
        shown
    }

    #[test]
    fn keys_are_told_from_what_anybody_may_read() {
        let text = "# Local\nDATABASE_URL=postgres://localhost/shop\nexport STRIPE_KEY=sk_1\n\
                    REDIS=redis://ada:hunter2hunter2@db:6379\nPEM=\"-----BEGIN KEY-----\n\
                    MIIEvQIBADANBgkqhkiG9w0BAQEF\n-----END KEY-----\" # ours\nPORT=3000";
        let shown = "# Local\nDATABASE_URL=postgres://localhost/shop\nexport STRIPE_KEY=*\n\
                     REDIS=redis://ada:*@db:6379\nPEM=\"-----BEGIN KEY-----\n*\n-----END KEY-----\" \
                     # ours\nPORT=3000";
        assert_eq!(hidden(text), shown);
        assert_eq!(hidden("0123456789abcdef0123456789abcdef\n"), "*\n");
        assert_eq!(
            hidden("{\"id\": \"0a1b2c3d4e5f60718293\"}"),
            "{\"id\": \"*\"}"
        );
    }

    #[test]
    fn what_was_added_goes_after_what_is_there() {
        let shared = "PORT=3000";
        let there = "PORT=4000\n# Ours\nKEY=\"a\nb\"\nMODE=1\nMODE=2\n";
        let new = added(shared, there);
        let names: Vec<_> = new.iter().map(|it| &*it.name).collect();
        assert_eq!(names, ["KEY", "MODE"]);
        let lines: String = new.iter().map(|it| &*it.lines).collect();
        assert_eq!(lines, "KEY=\"a\nb\"\nMODE=2\n");
        // Its person has written one of them since.
        let since = "PORT=3000\nMODE=9\n";
        assert_eq!(
            with_added(since, &lines),
            "PORT=3000\nMODE=9\nKEY=\"a\nb\"\n"
        );
        assert_eq!(with_added("", &lines), lines);
        assert_eq!(with_added(&lines, &lines), lines);
    }
}

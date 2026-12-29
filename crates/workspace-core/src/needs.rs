//! Which of the files Git ignores a project needs to run, so that a new
//! checkout of it works as the one it was made from does.
//!
//! A project says so in [`LIST`], in the form of a `.gitignore`. Without one
//! its `.env` files are what it needs: every tool reads those, and nearly no
//! project says that it does.

use glob::{MatchOptions, Pattern};

/// The file at a checkout's root that lists what a project needs.
pub const LIST: &str = ".worktreeinclude";

/// `*` stays inside one folder, as in a `.gitignore`, and matches a leading
/// dot.
const AS_GIT: MatchOptions = MatchOptions {
    case_sensitive: true,
    require_literal_separator: true,
    require_literal_leading_dot: false,
};

/// What a project needs of what Git ignores in its checkout.
#[derive(Clone, Debug, Default)]
pub struct Needs {
    lines: Option<Vec<Line>>,
}

/// What to do about something Git ignores.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    /// The project needs it: the file, or the folder with all that is in it.
    Whole,
    /// It names something inside this ignored folder, which has to be asked
    /// about by itself.
    Within,
    No,
}

#[derive(Clone, Debug)]
struct Line {
    pattern: Pattern,
    /// `!`: takes back what a line above it named.
    not: bool,
    folders_only: bool,
}

impl Needs {
    /// What a project needs by its `list`, the text of its [`LIST`] when it
    /// has one.
    pub fn new(list: Option<&str>) -> Self {
        Self {
            lines: list.map(|text| text.lines().filter_map(Line::read).collect()),
        }
    }

    /// Whether the project needs the ignored file or folder at `path`: from
    /// the checkout's root, with `/` between folders and at a folder's end.
    pub fn of(&self, path: &str) -> Need {
        let (named, is_folder) = match path.strip_suffix('/') {
            Some(folder) => (folder, true),
            None => (path, false),
        };
        let Some(lines) = &self.lines else {
            let name = named.rsplit('/').next().unwrap_or(named);
            return match !is_folder && name.starts_with(".env") {
                true => Need::Whole,
                false => Need::No,
            };
        };
        // A folder that is named takes all in it along.
        let ends = named.match_indices('/').map(|(at, _)| (at, true));
        let named_at = |(end, folder): (usize, bool)| {
            let last = lines.iter().rev().find(|line| {
                (folder || !line.folders_only) && line.pattern.matches_with(&named[..end], AS_GIT)
            });
            last.is_some_and(|line| !line.not)
        };
        if ends.chain([(named.len(), is_folder)]).any(named_at) {
            return Need::Whole;
        }
        let within = is_folder && lines.iter().any(|line| line.leads_into(named));
        if within { Need::Within } else { Need::No }
    }
}

impl Line {
    fn read(line: &str) -> Option<Self> {
        let line = line.trim_end();
        let (not, line) = match line.strip_prefix('!') {
            Some(line) => (true, line),
            None => (false, line),
        };
        if line.is_empty() || line.starts_with('#') {
            return None;
        }
        // `\#` and `\!` begin a name with what would else mean something.
        let line = line.strip_prefix('\\').unwrap_or(line);
        let (line, folders_only) = match line.strip_suffix('/') {
            Some(line) => (line, true),
            None => (line, false),
        };
        // One with a `/` in it is from the root, and any other is a name at
        // any depth.
        let from_root = match line.strip_prefix('/') {
            Some(line) => line.to_owned(),
            None if line.contains('/') => line.to_owned(),
            None => format!("**/{line}"),
        };
        Some(Self {
            pattern: Pattern::new(&from_root).ok()?,
            not,
            folders_only,
        })
    }

    /// Whether it names something by a path that goes through `folder`. A
    /// name at any depth does not: an ignored folder is mostly full of other
    /// people's packages, with `.env` files of their own.
    fn leads_into(&self, folder: &str) -> bool {
        let mut line = self.pattern.as_str().split('/');
        for (at, part) in folder.split('/').enumerate() {
            match line.next() {
                Some("**") => return !self.not && at > 0,
                Some(named) if Pattern::new(named).is_ok_and(|named| named.matches(part)) => {}
                _ => return false,
            }
        }
        !self.not && line.next().is_some()
    }
}

/// Why the file at `path` is not one to hand over unasked, however much the
/// project needs it; none for any other. An agent reads all it is given, and
/// a mistake with what opens production reaches real people.
pub fn held_back(path: &str) -> Option<&'static str> {
    if path == "config/master.key" || path.ends_with("/config/master.key") {
        return Some("Can open production credentials");
    }
    let mut words = path.split(|letter: char| !letter.is_alphanumeric());
    words
        .any(|word| ["production", "prod"].contains(&word.to_ascii_lowercase().as_str()))
        .then_some("Looks like production")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_a_list_a_project_needs_its_env_files_in_any_folder() {
        let needs = Needs::new(None);
        for path in [".env", ".env.local", "apps/web/.env", ".envrc"] {
            assert_eq!(needs.of(path), Need::Whole, "{path}");
        }
        for path in [
            "env",
            "config/master.key",
            "node_modules/",
            ".env/",
            "a.env",
        ] {
            assert_eq!(needs.of(path), Need::No, "{path}");
        }
    }

    #[test]
    fn a_list_says_it_all_in_the_form_of_a_gitignore() {
        let needs = Needs::new(Some(
            "# what the app reads\n\
             .env\n\
             *.local.json\n\
             !skip.local.json\n\
             \n\
             /certs/*.pem\n\
             config/secrets\n\
             data/seed/**/*.sql\n\
             node_modules/\n\
             \\#odd  \n",
        ));
        for path in [
            ".env",
            "apps/web/.env",
            "a/b/app.local.json",
            "certs/dev.pem",
            "config/secrets",
            "config/secrets/",
            "config/secrets/deep/key",
            "data/seed/one.sql",
            "data/seed/a/b/two.sql",
            "node_modules/",
            "packages/ui/node_modules/",
            "#odd",
        ] {
            assert_eq!(needs.of(path), Need::Whole, "{path}");
        }
        for path in [
            ".env.local",
            "skip.local.json",
            "a/skip.local.json",
            "certs/old/dev.pem",
            "apps/certs/dev.pem",
            "apps/config/secrets",
            // Only a folder of that name.
            "node_modules",
            "target/",
        ] {
            assert_eq!(needs.of(path), Need::No, "{path}");
        }
        // Something in them is named by its path.
        for path in ["certs/", "data/", "data/seed/", "data/seed/a/b/", "config/"] {
            assert_eq!(needs.of(path), Need::Within, "{path}");
        }
        assert_eq!(Needs::new(Some("")).of(".env"), Need::No, "an empty list");
    }

    #[test]
    fn what_looks_like_production_is_held_back_with_why() {
        for path in [
            ".env.production",
            "api/.env.prod.local",
            "config/credentials/production.key",
        ] {
            assert_eq!(held_back(path), Some("Looks like production"), "{path}");
        }
        for path in ["config/master.key", "shop/config/master.key"] {
            assert_eq!(held_back(path), Some("Can open production credentials"));
        }
        for path in [".env", "products/.env.local", "master.key", "reproduce.env"] {
            assert_eq!(held_back(path), None, "{path}");
        }
    }
}

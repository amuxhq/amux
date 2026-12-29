//! What the agents on this computer are told and their skills, found where
//! each looks for them and copied, once and when a person says so, into what
//! their sandboxes get. The files here are only read.
//!
//! MCP servers, plugins and hooks stay: they hold sign-ins and paths of this
//! one computer.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use sandbox_guest::files::{INSTRUCTIONS, SKILL};
use sandbox_guest::personal::{INSTRUCTIONS_AT, SKILLS_AT};
use wire::{ErrorCode, FindPersonalResponse, FoundSkill, FoundText, SharedFile};

use super::files::{MOST_TOGETHER, described, inside, too_large};
use crate::grpc::wire_error;
use crate::runtime::ProfileRuntime;

/// Where Codex kept skills before all agents shared a folder.
const CODEX_SKILLS: &str = ".codex/skills";
const SKILL_TEXT: &str = "SKILL.md";

/// A skill as it is on this computer: its files, by their paths inside it.
type Files = BTreeMap<String, SharedFile>;

/// The skill folders of the person whose home folder is `home`, by name. Where
/// two agents have one of the same name, the first is it.
fn skills(home: &Path) -> BTreeMap<String, PathBuf> {
    let mut found = BTreeMap::new();
    for folder in SKILLS_AT.into_iter().chain([CODEX_SKILLS]) {
        let Ok(entries) = std::fs::read_dir(home.join(folder)) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().into_string().unwrap_or_default();
            // An agent keeps its own, and those it deleted, behind a dot.
            if !name.starts_with('.') && entry.path().join(SKILL_TEXT).is_file() {
                found.entry(name).or_insert(entry.path());
            }
        }
    }
    found
}

/// Why a skill cannot be copied, naming the file it is because of.
fn is_too_large(path: &str) -> io::Error {
    io::Error::new(io::ErrorKind::FileTooLarge, too_large(path))
}

/// Everything in the skill at `folder`. Its files may be links, as whole
/// skills often are, but no folder in it: that could lead round in a circle.
fn files(folder: &Path) -> io::Result<Files> {
    let mut found = Files::new();
    let mut bytes = 0;
    let mut folders = vec![(folder.to_owned(), String::new())];
    while let Some((at, within)) = folders.pop() {
        for entry in std::fs::read_dir(at)? {
            let entry = entry?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let path = format!("{within}{name}");
            if entry.file_type()?.is_dir() {
                folders.push((entry.path(), format!("{path}/")));
                continue;
            }
            if name == ".DS_Store" || inside(&path).is_err() || !entry.path().is_file() {
                continue;
            }
            let about = entry.path().metadata()?;
            bytes += about.len() as usize;
            if about.len() as usize > shared_values::MAX_VALUE {
                return Err(is_too_large(&path));
            }
            if bytes > MOST_TOGETHER {
                let said = "it is more than 1 MB";
                return Err(io::Error::new(io::ErrorKind::FileTooLarge, said));
            }
            let contents = std::fs::read(entry.path())?;
            // Windows has no such bit, and a script there says what runs it.
            let runs = cfg!(windows) && contents.starts_with(b"#!");
            let file = SharedFile {
                executable: runs || os::fs::has_execute_bit(&about),
                contents,
                from_agent: false,
            };
            found.insert(path, file);
        }
        folders.retain(|(at, _)| !at.ends_with(".git"));
    }
    Ok(found)
}

/// What the agents of the person whose home folder is `home` are told, each
/// text once, and their skills.
fn find(home: &Path) -> FindPersonalResponse {
    let mut texts: Vec<FoundText> = Vec::new();
    for path in INSTRUCTIONS_AT {
        let Ok(contents) = std::fs::read(home.join(path)) else {
            continue;
        };
        let contents = String::from_utf8_lossy(&contents).into_owned();
        let is_new = texts
            .iter()
            .all(|known| known.contents.trim() != contents.trim());
        if is_new && !contents.trim().is_empty() {
            let is_large = contents.len() > shared_values::MAX_VALUE;
            texts.push(FoundText {
                refused_because: match is_large {
                    true => too_large(path),
                    false => String::new(),
                },
                path: path.to_owned(),
                contents,
            });
        }
    }
    let skills = skills(home).into_iter().map(|(name, folder)| {
        let text = std::fs::read(folder.join(SKILL_TEXT)).unwrap_or_default();
        let (bytes, refused_because) = match files(&folder) {
            Ok(files) => (
                files.values().map(|it| it.contents.len() as u64).sum(),
                String::new(),
            ),
            Err(error) => (0, error.to_string()),
        };
        FoundSkill {
            name,
            description: described(&String::from_utf8_lossy(&text)),
            bytes,
            refused_because,
        }
    });
    FindPersonalResponse {
        skills: skills.collect(),
        texts,
    }
}

/// What to keep of what is in `home`, by name on the list: the text at `text`,
/// where one is named, and all files of each of `picked`.
fn read(home: &Path, text: &str, picked: &[String]) -> Result<Files, wire::Error> {
    let refused = |said: String| wire_error(ErrorCode::InvalidArgument, said);
    let mut read = Files::new();
    if !text.is_empty() {
        if !INSTRUCTIONS_AT.contains(&text) {
            return Err(refused(format!("no agent looks for {text}")));
        }
        let contents = std::fs::read(home.join(text));
        let contents = contents.map_err(|error| refused(format!("{text}: {error}")))?;
        let file = SharedFile {
            contents,
            ..SharedFile::default()
        };
        read.insert(INSTRUCTIONS.to_owned(), file);
    }
    let known = skills(home);
    for skill in picked {
        let folder = known.get(skill);
        let folder = folder.ok_or_else(|| refused(format!("there is no skill {skill} here")))?;
        let files = files(folder).map_err(|error| refused(format!("{skill}: {error}")))?;
        let named = files.into_iter();
        read.extend(named.map(|(path, file)| (format!("{SKILL}{skill}//{path}"), file)));
    }
    Ok(read)
}

impl ProfileRuntime {
    /// What this computer has to copy; nothing where it has no home folder.
    pub(crate) async fn find_personal(&self) -> FindPersonalResponse {
        let Some(home) = self.own_roots().home.clone() else {
            return FindPersonalResponse::default();
        };
        let found = os::task::aside(move || find(&home)).await;
        found.unwrap_or_default()
    }

    /// Copies the instructions at `text`, where one is named, and `picked`
    /// skills into what sandboxes get: all of it, or none where that is too
    /// much. A skill of the same name there goes for it whole.
    pub(crate) async fn import_personal(
        &self,
        text: String,
        picked: Vec<String>,
    ) -> Result<(), wire::Error> {
        let home = self.own_roots().home.clone().ok_or_else(|| {
            let said = "this device has no home folder";
            wire_error(ErrorCode::FailedPrecondition, said)
        })?;
        let skills = picked.clone();
        let read = os::task::aside(move || read(&home, &text, &skills));
        let read = read
            .await
            .map_err(|error| wire_error(ErrorCode::Internal, error.to_string()))??;
        self.keep_personal(read, &picked)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_agents_here_are_told_is_found_once_and_what_is_too_large_is_named() {
        let home = tempfile::tempdir().unwrap();
        let write = |path: &str, contents: &str| {
            let at = home.path().join(path);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(&at, contents).unwrap();
            at
        };
        assert_eq!(find(home.path()), FindPersonalResponse::default());
        write(".claude/CLAUDE.md", "Be brief.\n");
        write(".codex/AGENTS.md", "Be brief.");
        write(".gemini/AGENTS.md", "Be kind.");
        write(
            ".claude/skills/ship/SKILL.md",
            "---\ndescription: Ship it\n---\n",
        );
        write(
            ".claude/skills/ship/scripts/check",
            "#!/bin/sh\necho checked\n",
        );
        write(".claude/skills/ship/.git/config", "[core]");
        write(".claude/skills/.trash/old/SKILL.md", "Old.");
        write(".agents/skills/ship/SKILL.md", "Another.");
        write(".agents/skills/huge/SKILL.md", "Huge.");
        write(".agents/skills/huge/model.bin", &"x".repeat(70 * 1024));
        write(".codex/skills/.system/own/SKILL.md", "Codex's own.");
        let found = find(home.path());
        let texts: Vec<_> = (found.texts.iter())
            .map(|it| (&*it.path, &*it.contents))
            .collect();
        let two = [
            (".claude/CLAUDE.md", "Be brief.\n"),
            (".gemini/AGENTS.md", "Be kind."),
        ];
        assert_eq!(texts, two);
        let skills: Vec<_> = (found.skills.iter())
            .map(|it| (&*it.name, &*it.description, &*it.refused_because))
            .collect();
        let large = "model.bin is too large to share: 64 KB is the most";
        assert_eq!(skills, [("huge", "", large), ("ship", "Ship it", "")]);

        let ship = ["ship".to_owned()];
        let kept = read(home.path(), ".gemini/AGENTS.md", &ship).unwrap();
        let names: Vec<_> = kept.keys().map(String::as_str).collect();
        let ship = ["skill/ship//SKILL.md", "skill/ship//scripts/check"];
        assert_eq!(names, [&["instructions"][..], &ship].concat());
        assert!(read(home.path(), "", &["huge".into()]).is_err());
        assert!(read(home.path(), ".ssh/config", &[]).is_err());
    }
}

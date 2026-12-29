//! What a person tells every agent, and their skills, where each agent looks
//! for them.
//!
//! Each place is one the agent's own documentation names. Grok and OpenCode
//! read Claude's instructions too, and would have the text twice from a file of
//! their own.

use std::io;
use std::path::Path;

use prost::Message as _;
use wire::{SharedFile, SharedValue};

use crate::files::{
    AllPut, INSTRUCTIONS, SKILL, goes_there, hash, hash_at, is_inside, keep, read, remove, write,
};
use crate::sign_ins::Places;

/// Claude's, Codex's and Antigravity's, in the home folder.
pub const INSTRUCTIONS_AT: [&str; 3] =
    [".claude/CLAUDE.md", ".codex/AGENTS.md", ".gemini/AGENTS.md"];
/// Claude's, and the one all the others share.
pub const SKILLS_AT: [&str; 2] = [".claude/skills", ".agents/skills"];

/// Puts what `values` holds of them in the home folder, where nobody here
/// changed what there is, and takes away what it no longer holds. After a
/// person's instructions stands `machine`, amux's own, which begins with the
/// line `heading`. `begun` is as for [`crate::files::apply`].
pub fn apply(
    places: &Places,
    values: &[SharedValue],
    (heading, machine): (&str, &str),
    begun: bool,
) -> io::Result<()> {
    let record = places.private.join("personal");
    let put = read(&record)?;
    let mut now = AllPut::new();
    let held = values.iter().filter_map(|value| {
        let file = SharedFile::decode(value.value.as_deref()?);
        Some((value.name.as_str(), file))
    });
    let mut instructions = None;
    for (name, file) in held {
        if name == INSTRUCTIONS {
            instructions = Some(file.map_err(io::Error::other)?);
            continue;
        }
        let Some((skill, path)) = name.strip_prefix(SKILL).and_then(|it| it.split_once("//"))
        else {
            continue;
        };
        if !is_inside(path) || !is_inside(skill) {
            continue;
        }
        let file = file.map_err(io::Error::other)?;
        let given = hash(&file.contents, file.executable);
        for folder in SKILLS_AT {
            let path = format!("{folder}/{skill}/{path}");
            let at = places.home.join(&path);
            let held = put.get(&path);
            if goes_there(held, hash_at(&at)?.as_deref(), &given, begun) {
                now.insert(path, write(&at, &file)?);
            } else if let Some(held) = held {
                now.insert(path, held.clone());
            }
        }
    }
    let text = instructions.map(|file| String::from_utf8_lossy(&file.contents).trim().to_owned());
    let text = text.filter(|text| !text.is_empty());
    for path in INSTRUCTIONS_AT {
        let at = places.home.join(path);
        let there = std::fs::read_to_string(&at).unwrap_or_default();
        let own = there.split(heading).next().unwrap_or_default().trim();
        let held = put.get(path);
        let stands = (!own.is_empty()).then(|| hash(own.as_bytes(), false));
        let own = match &text {
            Some(text) => {
                let given = hash(text.as_bytes(), false);
                match goes_there(held, stands.as_deref(), &given, begun) {
                    true => {
                        now.insert(path.to_owned(), (given.clone(), given));
                        text
                    }
                    false => {
                        now.extend(held.map(|held| (path.to_owned(), held.clone())));
                        own
                    }
                }
            }
            None if held.is_some() => "",
            None => own,
        };
        let written = match own {
            "" => machine.to_owned(),
            own => format!("{own}\n\n{machine}"),
        };
        if written != there {
            std::fs::create_dir_all(at.parent().unwrap_or(&places.home))?;
            std::fs::write(&at, written)?;
        }
    }
    let gone = put.keys().filter(|path| !now.contains_key(*path));
    for path in gone.filter(|path| !INSTRUCTIONS_AT.contains(&&***path)) {
        remove(&places.home.join(path))?;
        // A skill with no file left is none, and some agents would list it.
        let root = SKILLS_AT.into_iter().find(|root| path.starts_with(root));
        let folders = Path::new(path).ancestors().skip(1);
        for folder in folders.take_while(|at| Some(*at) != root.map(Path::new)) {
            if std::fs::remove_dir(places.home.join(folder)).is_err() {
                break;
            }
        }
    }
    keep(places, &record, &now)
}

#[cfg(all(test, unix))] // out of scope on Windows: holding sandboxes
mod tests {
    use super::*;

    const HEADING: &str = "# This machine";
    const MACHINE: &str = "# This machine\n\nIt is a sandbox.\n";

    struct Home(tempfile::TempDir);

    impl Home {
        fn applies(&self, given: &[(&str, &str, bool)], begun: bool) {
            let places = Places {
                home: self.0.path().join("home"),
                private: self.0.path().join("private"),
                git_settings: self.0.path().join("gitconfig"),
            };
            let given = given.iter().map(|(name, text, executable)| {
                let file = SharedFile {
                    contents: text.as_bytes().to_vec(),
                    executable: *executable,
                    from_agent: false,
                };
                SharedValue {
                    name: (*name).to_owned(),
                    stamp: None,
                    value: Some(file.encode_to_vec()),
                }
            });
            let given: Vec<_> = given.collect();
            apply(&places, &given, (HEADING, MACHINE), begun).unwrap();
        }

        fn at(&self, path: &str) -> std::path::PathBuf {
            self.0.path().join("home").join(path)
        }

        fn read(&self, path: &str) -> Option<String> {
            std::fs::read_to_string(self.at(path)).ok()
        }
    }

    #[test]
    fn every_agent_finds_what_its_person_says_before_what_amux_does() {
        let home = Home(tempfile::tempdir().unwrap());
        home.applies(&[], false);
        for path in INSTRUCTIONS_AT {
            assert_eq!(home.read(path).as_deref(), Some(MACHINE));
        }
        let brief = |text| [("instructions", text, false)];
        home.applies(&brief("Be concise.\n"), true);
        for path in INSTRUCTIONS_AT {
            let said = format!("Be concise.\n\n{MACHINE}");
            assert_eq!(home.read(path), Some(said));
        }
        // One agent notes something for the next.
        let noted = format!("Be concise.\nUse tabs.\n\n{MACHINE}");
        std::fs::write(home.at(INSTRUCTIONS_AT[0]), &noted).unwrap();
        home.applies(&brief("Be brief.\n"), true);
        assert_eq!(home.read(INSTRUCTIONS_AT[0]), Some(noted));
        let said = format!("Be brief.\n\n{MACHINE}");
        assert_eq!(home.read(INSTRUCTIONS_AT[1]), Some(said));
        home.applies(&[], true);
        for path in INSTRUCTIONS_AT {
            assert_eq!(home.read(path).as_deref(), Some(MACHINE));
        }
    }

    #[test]
    fn a_skill_has_its_files_and_goes_whole() {
        let home = Home(tempfile::tempdir().unwrap());
        let review = ("skill/review//SKILL.md", "Look at it.", false);
        let brief = ("skill/brief//SKILL.md", "Plan.", false);
        let script = ("skill/brief//scripts/check.sh", "#!/bin/sh", true);
        home.applies(&[review, brief, script], false);
        for folder in SKILLS_AT {
            let at = |path: &str| format!("{folder}/{path}");
            assert_eq!(home.read(&at("brief/SKILL.md")).as_deref(), Some("Plan."));
            let script = home.at(&at("brief/scripts/check.sh")).metadata().unwrap();
            assert!(os::fs::has_execute_bit(&script));
        }
        // The agent's own is no business of amux's.
        std::fs::create_dir_all(home.at(".claude/skills/own")).unwrap();
        std::fs::write(home.at(".claude/skills/own/SKILL.md"), "Mine.").unwrap();
        home.applies(&[review], true);
        for folder in SKILLS_AT {
            assert!(!home.at(&format!("{folder}/brief")).exists());
            assert!(home.at(&format!("{folder}/review/SKILL.md")).exists());
        }
        assert!(home.at(".claude/skills/own/SKILL.md").exists());
    }
}

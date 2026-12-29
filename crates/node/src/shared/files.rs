//! The files a person gives their sandboxes. Those a repository needs and Git
//! does not have are found in this computer's checkout of it, offered to its
//! person, and those they pick kept for its sandboxes. What they tell every
//! agent, and their skills, are for all of them.
//!
//! Only names are offered. What is in a file is read when its person has
//! picked it.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use prost::Message as _;
use sandbox_guest::files::{FILE, INSTRUCTIONS, SKILL, file_name};
use sandbox_guest::scripts::{asked_for, is_tracked, submodule_of};
use shared_values::List;
use wire::shared_file_name::Name;
use wire::{
    ErrorCode, FindFilesResponse, FoundFile, PersonalStatus, SharedFile, SharedFileName,
    SharedFileStatus, SharedSkill, SkillFile,
};

use crate::grpc::wire_error;
use crate::runtime::ProfileRuntime;

/// The most offered: a repository with more is asking for something else.
const MOST: usize = 50;

/// The most that all files a repository shares may be together, and all a
/// person's instructions and skills: every sandbox is told all of it.
pub(super) const MOST_TOGETHER: usize = 1024 * 1024;

/// The files offered, in any folder of a checkout, and why one starts
/// unpicked. An agent reads all its sandbox holds, and a mistake with what
/// opens production reaches real people. `.env.local` and `.env.test.local`
/// are kinds of `.env`, and so for each name.
const OFFERED: [(&str, &str); 3] = [
    (".env", ""),
    (".dev.vars", ""),
    ("config/master.key", "Can open production credentials"),
];

/// Kinds that hold no values: they are in Git already, or belong there.
const TEMPLATES: [&str; 5] = ["example", "sample", "template", "tpl", "dist"];
const PRODUCTION: [&str; 2] = ["production", "prod"];
const LOOKS_LIKE_PRODUCTION: &str = "Looks like production";

/// Whether the file at `path` is worth offering, and why it starts unpicked.
fn offered(path: &str) -> Option<&'static str> {
    OFFERED.into_iter().find_map(|(name, because)| {
        let (folders, kinds) = path.rsplit_once(name)?;
        let named = folders.is_empty() || folders.ends_with('/');
        let kinds = match kinds {
            "" => "",
            kinds => kinds.strip_prefix('.').filter(|it| !it.contains('/'))?,
        };
        let is = |names: &[&str]| kinds.split('.').any(|kind| names.contains(&kind));
        (named && !is(&TEMPLATES)).then(|| match is(&PRODUCTION) {
            true => LOOKS_LIKE_PRODUCTION,
            false => because,
        })
    })
}

/// The files kept for the repository at `repository`.
pub fn files_of(list: &List, repository: &str) -> Vec<SharedFileStatus> {
    let prefix = file_name(repository, "");
    let files = list.under(&prefix);
    files
        .map(|(path, stamp, value)| SharedFileStatus {
            path: path.to_owned(),
            changed_at_ms: stamp.at_ms,
            from_agent: SharedFile::decode(value).is_ok_and(|file| file.from_agent),
            in_git: false,
        })
        .collect()
}

/// What the person tells every agent, and their skills.
pub fn personal(list: &List) -> PersonalStatus {
    let instructions = list.entry(INSTRUCTIONS).filter(|it| it.value.is_some());
    let mut skills: BTreeMap<&str, SharedSkill> = BTreeMap::new();
    for (name, _, value) in list.under(SKILL) {
        let (Some((skill, path)), Ok(file)) = (name.split_once("//"), SharedFile::decode(value))
        else {
            continue;
        };
        let known = skills.entry(skill).or_insert_with(|| SharedSkill {
            name: skill.to_owned(),
            ..SharedSkill::default()
        });
        known.files += 1;
        known.scripts += u32::from(file.executable);
        if path == "SKILL.md" {
            known.description = described(&String::from_utf8_lossy(&file.contents));
        }
    }
    PersonalStatus {
        has_instructions: instructions.is_some(),
        changed_at_ms: instructions.map_or(0, |it| it.stamp.at_ms),
        skills: skills.into_values().collect(),
    }
}

/// What a skill says it is for, from the head of its `SKILL.md`; empty where
/// it says nothing.
pub(super) fn described(skill: &str) -> String {
    let mut lines = skill.lines();
    if lines.next().map(str::trim_end) != Some("---") {
        return String::new();
    }
    let head = lines.take_while(|line| line.trim_end() != "---");
    let mut head = head.skip_while(|line| !line.starts_with("description:"));
    let Some(first) = head.next() else {
        return String::new();
    };
    let first = first["description:".len()..].trim();
    // `>` and `|` say that the text is on the lines below, further in.
    let first = first.trim_start_matches(['>', '|', '-', '+']);
    let more = head.take_while(|line| line.starts_with([' ', '\t']) || line.is_empty());
    let parts = std::iter::once(first).chain(more.map(str::trim));
    let said: Vec<&str> = parts.filter(|part| !part.is_empty()).collect();
    said.join(" ").trim_matches(['"', '\'']).to_owned()
}

/// The name on the list of the file a client calls `name`.
fn listed_as(name: Option<SharedFileName>) -> Result<String, wire::Error> {
    let name = name.and_then(|name| name.name);
    let name = name.ok_or_else(|| wire_error(ErrorCode::InvalidArgument, "which file"))?;
    Ok(match name {
        Name::File(file) => {
            can_keep_for(&file.repository)?;
            file_name(&file.repository, inside(&file.path)?)
        }
        Name::Instructions(_) => INSTRUCTIONS.to_owned(),
        Name::Skill(SkillFile { skill, path }) => {
            format!("{}{}", skill_name(&skill)?, inside(&path)?)
        }
    })
}

/// What the names of all the files of `skill` begin with.
fn skill_name(skill: &str) -> Result<String, wire::Error> {
    match inside(skill)?.contains('/') {
        false => Ok(format!("{SKILL}{skill}//")),
        true => Err(wire_error(
            ErrorCode::InvalidArgument,
            "a skill's name is one word",
        )),
    }
}

/// `path` when it names a file inside a repository that is not Git's own.
pub(crate) fn inside(path: &str) -> Result<&str, wire::Error> {
    let plain = !path.is_empty()
        && !path.contains('\\')
        && Path::new(path).components().all(
            |part| matches!(part, Component::Normal(name) if !name.eq_ignore_ascii_case(".git")),
        );
    plain.then_some(path).ok_or_else(|| {
        wire_error(
            ErrorCode::InvalidArgument,
            "a file is named by its path inside the repository or the skill",
        )
    })
}

/// Why the file at `path` of the checkout at `root` is none to share. One a
/// sandbox could not use would hold up every sandbox of the repository, on
/// whichever device starts it.
fn refuses(root: &Path, path: &str) -> std::io::Result<Option<String>> {
    if is_tracked(root, path)? {
        let said = format!("Git has {path}, so sandboxes have it already");
        return Ok(Some(said));
    }
    if let Some(submodule) = submodule_of(root, path)? {
        return Ok(Some(format!(
            "{path} is in the submodule {submodule}, and sandboxes don't fetch submodules"
        )));
    }
    let asked = asked_for(root, path)?;
    Ok(asked.map(|(line, from)| {
        format!(
            "Git takes {path}, because {from} says `{line}`. An agent's next commit would \
             publish it"
        )
    }))
}

/// What is in the file at `path` of the checkout at `root`, when it may be
/// shared.
fn read(root: &Path, path: &str) -> Result<SharedFile, wire::Error> {
    let refused = refuses(root, path);
    let refused = refused.map_err(|error| wire_error(ErrorCode::Internal, error.to_string()))?;
    if let Some(said) = refused {
        return Err(wire_error(ErrorCode::FailedPrecondition, said));
    }
    let missing = |error| wire_error(ErrorCode::NotFound, format!("{path}: {error}"));
    let at = root.join(path);
    let file = SharedFile {
        contents: std::fs::read(&at).map_err(missing)?,
        executable: os::fs::has_execute_bit(&at.metadata().map_err(missing)?),
        from_agent: false,
    };
    if file.encoded_len() > shared_values::MAX_VALUE {
        return Err(wire_error(ErrorCode::InvalidArgument, too_large(path)));
    }
    Ok(file)
}

pub(super) fn too_large(path: &str) -> String {
    format!("{path} is too large to share: 64 KB is the most")
}

/// The file a person picked at `path`, which may be anywhere on this
/// computer, as one of the checkout at `root`.
fn picked(root: &Path, path: &str) -> Result<FoundFile, wire::Error> {
    let at = root.join(path);
    // Only its folder: a file that is a link is wanted by its own name.
    let folder = at.parent().and_then(|folder| folder.canonicalize().ok());
    let name = at.file_name().filter(|_| at.is_file());
    let within = || {
        let folder = folder?;
        let folder = folder.strip_prefix(root.canonicalize().ok()?).ok()?;
        let within = folder.join(name?);
        let parts = within.iter().map(|part| part.to_str());
        Some(parts.collect::<Option<Vec<_>>>()?.join("/"))
    };
    let path = within().ok_or_else(|| {
        let said = format!("there is no file at {path} in {}", root.display());
        wire_error(ErrorCode::NotFound, said)
    })?;
    read(root, inside(&path)?)?;
    Ok(FoundFile {
        path,
        unpicked_because: String::new(),
    })
}

/// The files under `root` worth offering that Git does not have. Looks into no
/// folder Git ignores: those are full of other people's packages.
pub(crate) fn find(root: &Path) -> Vec<FoundFile> {
    let listed = |args: &[&str]| {
        let mut git = std::process::Command::new(git_facts::program());
        git.arg("-C").arg(root).args(["ls-files", "-z", "--others"]);
        let output = git.args(args).stdin(std::process::Stdio::null()).output();
        let output = output.map(|output| output.stdout).unwrap_or_default();
        String::from_utf8_lossy(&output).into_owned()
    };
    let ignored = listed(&["--ignored", "--exclude-standard", "--directory"]);
    let untracked = listed(&["--exclude-standard"]);
    let mut found: Vec<FoundFile> = [ignored, untracked]
        .iter()
        .flat_map(|paths| paths.split_terminator('\0'))
        .filter_map(|path| Some((path, offered(path)?)))
        .filter(|(path, _)| root.join(path).is_file())
        // One picked from the start would have all the others refused with it.
        .filter(|(path, _)| matches!(refuses(root, path), Ok(None)))
        .map(|(path, because)| FoundFile {
            path: path.to_owned(),
            unpicked_because: because.to_owned(),
        })
        .collect();
    found.sort_by(|a, b| a.path.cmp(&b.path));
    found.dedup();
    found.truncate(MOST);
    found
}

/// Says that the file listed as `name` is one too many.
fn too_much(name: &str) -> wire::Error {
    let what = match name.starts_with(FILE) {
        true => "all files a repository shares",
        false => "your instructions and skills",
    };
    let said = format!("1 MB is the most for {what} together");
    wire_error(ErrorCode::InvalidArgument, said)
}

/// How much is kept in the files that count together with the one listed as
/// `name`: those of its repository, or all a person gives every sandbox.
fn size_beside(list: &List, name: &str) -> usize {
    let size = |value: &[u8]| SharedFile::decode(value).map_or(0, |file| file.contents.len());
    let under = |prefix: &str| {
        let files = list.under(prefix);
        let others = files.filter(|(rest, ..)| name.strip_prefix(prefix) != Some(rest));
        others.map(|(.., value)| size(value)).sum::<usize>()
    };
    match name.strip_prefix(FILE).and_then(|it| it.split_once("//")) {
        Some((repository, _)) => under(&file_name(repository, "")),
        None => {
            let instructions = list.get(INSTRUCTIONS).filter(|_| name != INSTRUCTIONS);
            under(SKILL) + instructions.map_or(0, size)
        }
    }
}

/// Refuses a repository no file can be kept for: `//` in a name is where the
/// repository ends, so one with it in its own address would be taken for a
/// shorter one's.
fn can_keep_for(repository: &str) -> Result<(), wire::Error> {
    let said = match repository {
        "" => "of which repository",
        address if address.contains("//") => {
            "a repository with // in its address can’t be shared for"
        }
        _ => return Ok(()),
    };
    Err(wire_error(ErrorCode::InvalidArgument, said))
}

impl ProfileRuntime {
    /// The checkout of `repository` here that was used last.
    pub(crate) fn checkout_of(&self, repository: &str) -> Option<PathBuf> {
        let folders = self.folders();
        let of = folders.iter().filter_map(|folder| {
            let checkout = folder.checkout.as_ref()?;
            let root = checkout.main.as_ref().unwrap_or(&checkout.root);
            (checkout.remote.as_deref() == Some(repository)).then_some((folder.last_used_ms, root))
        });
        of.max_by_key(|(used, _)| *used)
            .map(|(_, root)| PathBuf::from(root))
    }

    /// What this computer's checkout of `repository` has that its sandboxes
    /// could start with; nothing where it has no checkout.
    pub(crate) async fn find_files(
        &self,
        repository: &str,
    ) -> Result<FindFilesResponse, wire::Error> {
        can_keep_for(repository)?;
        let Some(root) = self.checkout_of(repository) else {
            return Ok(FindFilesResponse::default());
        };
        let found = os::task::aside(move || FindFilesResponse {
            files: find(&root),
            has_script: root.join(".agents/setup").is_file(),
            root: root.to_string_lossy().into_owned(),
        });
        Ok(found.await.unwrap_or_default())
    }

    fn checkout_here(&self, repository: &str) -> Result<PathBuf, wire::Error> {
        self.checkout_of(repository).ok_or_else(|| {
            wire_error(
                ErrorCode::FailedPrecondition,
                "this device has no checkout of that repository",
            )
        })
    }

    /// The file at `path` its person picked from this computer's checkout of
    /// `repository`, under the name its sandboxes would have it by.
    pub(crate) async fn find_file(
        &self,
        repository: &str,
        path: String,
    ) -> Result<FoundFile, wire::Error> {
        can_keep_for(repository)?;
        let root = self.checkout_here(repository)?;
        os::task::aside(move || picked(&root, &path))
            .await
            .map_err(|error| wire_error(ErrorCode::Internal, error.to_string()))?
    }

    /// Keeps `paths` of this computer's checkout for the sandboxes of
    /// `repository`: all of them, or none when one cannot be.
    pub(crate) async fn share_files(
        &self,
        repository: &str,
        paths: Vec<String>,
    ) -> Result<(), wire::Error> {
        can_keep_for(repository)?;
        let root = self.checkout_here(repository)?;
        for path in &paths {
            inside(path)?;
        }
        let read = os::task::aside(move || {
            let read = |path: String| read(&root, &path).map(|file| (path, file));
            paths.into_iter().map(read).collect::<Result<Vec<_>, _>>()
        });
        let read = read
            .await
            .map_err(|error| wire_error(ErrorCode::Internal, error.to_string()))??;
        for (path, file) in read {
            self.keep_file(&file_name(repository, &path), &file)?;
        }
        Ok(())
    }

    /// Keeps `file`, unless its repository would then share more than may be,
    /// or the person's instructions and skills be more together.
    fn keep_file(&self, name: &str, file: &SharedFile) -> Result<(), wire::Error> {
        if file.encoded_len() > shared_values::MAX_VALUE {
            let name = name.rsplit("//").next().unwrap_or(name);
            return Err(wire_error(ErrorCode::InvalidArgument, too_large(name)));
        }
        let beside = self.shared().read(|list| size_beside(list, name));
        if beside + file.contents.len() > MOST_TOGETHER {
            return Err(too_much(name));
        }
        let kept = self.shared().set(name, file.encode_to_vec());
        kept.map(drop).map_err(|error| error.to_wire())
    }

    /// Keeps all of `files`, by name, in place of what there is of `skills`.
    pub(super) fn keep_personal(
        &self,
        files: BTreeMap<String, SharedFile>,
        skills: &[String],
    ) -> Result<(), wire::Error> {
        let of_these = |name: &str| {
            let skill = name.strip_prefix(SKILL).and_then(|it| it.split_once("//"));
            skill.is_some_and(|(skill, _)| skills.iter().any(|it| it == skill))
        };
        let size = |value: &[u8]| SharedFile::decode(value).map_or(0, |file| file.contents.len());
        let (gone, stays) = self.shared().read(|list| {
            let (mut gone, mut stays) = (Vec::new(), 0);
            for (path, _, value) in list.under(SKILL) {
                let name = format!("{SKILL}{path}");
                match of_these(&name) {
                    true if !files.contains_key(&name) => gone.push(name),
                    true => {}
                    false => stays += size(value),
                }
            }
            let text = list.get(INSTRUCTIONS);
            let text = text.filter(|_| !files.contains_key(INSTRUCTIONS));
            (gone, stays + text.map_or(0, size))
        });
        let new: usize = files.values().map(|file| file.contents.len()).sum();
        if stays + new > MOST_TOGETHER {
            return Err(too_much(INSTRUCTIONS));
        }
        for name in gone {
            let gone = self.shared().delete(&name);
            gone.map_err(|error| error.to_wire())?;
        }
        for (name, file) in &files {
            self.keep_file(name, file)?;
        }
        Ok(())
    }

    pub(crate) fn read_shared_file(
        &self,
        name: Option<SharedFileName>,
    ) -> Result<SharedFile, wire::Error> {
        let name = listed_as(name)?;
        let file = self.shared().read(|list| {
            let held = list.get(&name)?;
            SharedFile::decode(held).ok()
        });
        file.ok_or_else(|| wire_error(ErrorCode::NotFound, "there is no such file"))
    }

    /// Keeps a file as its person wrote it.
    pub(crate) fn save_shared_file(
        &self,
        name: Option<SharedFileName>,
        contents: Vec<u8>,
        executable: bool,
    ) -> Result<(), wire::Error> {
        let file = SharedFile {
            contents,
            executable,
            from_agent: false,
        };
        self.keep_file(&listed_as(name)?, &file)
    }

    /// Takes a file away, or all of a skill where only that is named.
    pub(crate) fn forget_shared_file(
        &self,
        name: Option<SharedFileName>,
    ) -> Result<(), wire::Error> {
        let names = match name.as_ref().and_then(|name| name.name.as_ref()) {
            Some(Name::Skill(SkillFile { skill, path })) if path.is_empty() => {
                let prefix = skill_name(skill)?;
                self.shared().read(|list| {
                    let files = list.under(&prefix);
                    files.map(|(path, ..)| format!("{prefix}{path}")).collect()
                })
            }
            _ => vec![listed_as(name)?],
        };
        for name in names {
            let gone = self.shared().delete(&name);
            gone.map_err(|error| error.to_wire())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_skill_says_what_it_is_for_in_the_head_of_its_text() {
        for (skill, expected) in [
            (
                "---\nname: ship\ndescription: \"Ship it: now\"\n---\n# Ship",
                "Ship it: now",
            ),
            (
                "---\ndescription: >-\n  Ship it\n  now\nname: ship\n---\n",
                "Ship it now",
            ),
            ("---\nname: ship\n---\ndescription: not this", ""),
            ("# Ship\ndescription: nor this", ""),
        ] {
            assert_eq!(described(skill), expected, "{skill}");
        }
    }

    #[test]
    fn production_starts_unpicked_and_templates_are_not_offered() {
        let opens = Some("Can open production credentials");
        for (path, expected) in [
            (".env", Some("")),
            ("apps/web/.env.local", Some("")),
            (".env.development.local", Some("")),
            (".env.production", Some(LOOKS_LIKE_PRODUCTION)),
            ("api/.env.prod.local", Some(LOOKS_LIKE_PRODUCTION)),
            (".dev.vars", Some("")),
            ("worker/.dev.vars.staging", Some("")),
            (".dev.vars.production", Some(LOOKS_LIKE_PRODUCTION)),
            ("config/master.key", opens),
            ("shop/config/master.key", opens),
            ("master.key", None),
            ("myconfig/master.key", None),
            (".env.example", None),
            (".env.local.sample", None),
            (".envrc", None),
            ("env", None),
            (".environment", None),
            (".env/settings", None),
        ] {
            assert_eq!(offered(path), expected, "{path}");
        }
        for path in [
            "",
            "/etc/passwd",
            "../.env",
            "a/../../.env",
            "a\\.env",
            ".git/config",
            "vendor/dep/.GIT/config",
        ] {
            assert!(inside(path).is_err(), "{path}");
        }
    }
}

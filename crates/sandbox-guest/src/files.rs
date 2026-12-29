//! Putting what a person gives their sandboxes where programs look: a
//! repository's `.env` files in its checkout, and what they tell every agent
//! and their skills in the home folder ([`crate::personal`]).
//!
//! The agent works beside them and may change one, which is then its own:
//! nothing of its person's goes over it. So for each it is kept, in the
//! daemon's private folder, what was given and how amux left the file, by
//! hash: one that stands as it was left was changed by nobody.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use prost::Message as _;
use sandbox_core::settings;
use sha2::{Digest as _, Sha256};
use wire::{AddedToFile, SetUpProposal, SharedFile, SharedValue};

use crate::scripts;
use crate::sign_ins::Places;

/// Where a repository's files are in the list its person's devices share.
pub const FILE: &str = "file/";

/// Where what a person tells every agent is.
pub const INSTRUCTIONS: &str = "instructions";
/// Where each file of a person's skills is, by the skill's name, `//` and its
/// path inside it.
pub const SKILL: &str = "skill/";

/// The name `path`, in the repository at `repository`, is kept under. The
/// `//` is where the repository ends: `host/a/b` and `host/a/b/c` may both be
/// one, and neither gets the other's files.
pub fn file_name(repository: &str, path: &str) -> String {
    format!("{FILE}{repository}//{path}")
}

/// What was put at one path: the hash of what was given for it, and of the
/// file as amux and the repository's own scripts left it.
pub(crate) type Put = (String, String);
/// By path. One that Git has since has two empty hashes.
pub(crate) type AllPut = BTreeMap<String, Put>;

pub(crate) fn record(places: &Places) -> PathBuf {
    places.private.join("files")
}

pub(crate) fn read(record: &Path) -> io::Result<AllPut> {
    match std::fs::read(record) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(AllPut::new()),
        Err(error) => Err(error),
    }
}

pub(crate) fn keep(places: &Places, record: &Path, now: &AllPut) -> io::Result<()> {
    os::fs::create_private_dir(&places.private)?;
    let now = serde_json::to_vec(now).map_err(io::Error::other)?;
    os::fs::write_durably(record, &now)
}

pub(crate) fn hash(contents: &[u8], executable: bool) -> String {
    let hash = Sha256::digest(contents);
    let mut hash: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
    if executable {
        hash.push_str(" may be run");
    }
    hash
}

/// Of the file at `at`; none where there is none.
pub(crate) fn hash_at(at: &Path) -> io::Result<Option<String>> {
    let contents = match std::fs::read(at) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        read => read?,
    };
    let executable = os::fs::has_execute_bit(&at.metadata()?);
    Ok(Some(hash(&contents, executable)))
}

/// Whether what hashes to `given` goes where `there` is. `held` is what was
/// put there before, and `begun` whether an agent works here yet: until then
/// everything here is amux's, or a script's that anybody may run again.
pub(crate) fn goes_there(
    held: Option<&Put>,
    there: Option<&str>,
    given: &str,
    begun: bool,
) -> bool {
    match held {
        Some((was, _)) if was == given => false,
        Some((_, left)) => there.is_none_or(|there| there == left || there == given),
        None => !begun || there.is_none_or(|there| there == given),
    }
}

/// Writes `file` at `at`, and answers what to remember of it.
pub(crate) fn write(at: &Path, file: &SharedFile) -> io::Result<Put> {
    if let Some(dir) = at.parent() {
        std::fs::create_dir_all(dir)?;
    }
    os::fs::write_durably(at, &file.contents)?;
    if file.executable {
        os::fs::make_executable(at)?;
    }
    let given = hash(&file.contents, file.executable);
    Ok((given.clone(), given))
}

pub(crate) fn remove(at: &Path) -> io::Result<()> {
    match std::fs::remove_file(at) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Whether `path` names a file inside a repository or a skill, in the one way
/// it is written, so that no file has two names. Git's own are none of them: a
/// hook there runs with the next commit.
pub fn is_inside(path: &str) -> bool {
    let is_name =
        |part: &str| !matches!(part, "" | "." | "..") && !part.eq_ignore_ascii_case(".git");
    !path.contains('\\') && path.split('/').all(is_name)
}

/// Whether the file at `path` was put in the checkout, and may still be there
/// or have been copied from there.
pub fn was_put(places: &Places, path: &str) -> io::Result<bool> {
    Ok(read(&record(places))?.contains_key(path))
}

/// What came of [`apply`].
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Applied {
    /// Those that are the branch's, which are left as it has them: over one, a
    /// person's own values would go out with the next commit.
    pub in_git: Vec<String>,
    /// What a script of the repository had added to one went with its old
    /// text.
    pub undid_a_script: bool,
}

/// Puts in `project`, the checkout of `repository`, the files `values` holds
/// for it, where nobody here changed the one there is, and takes away those it
/// no longer holds. With no values, none that was put is left. `begun` is
/// whether an agent has begun to work here.
pub fn apply(
    places: &Places,
    values: &[SharedValue],
    repository: &str,
    project: &Path,
    begun: bool,
) -> io::Result<Applied> {
    let put = read(&record(places))?;
    let prefix = file_name(repository, "");
    let mut now = AllPut::new();
    let mut applied = Applied::default();
    for value in values {
        let (Some(path), Some(file)) = (value.name.strip_prefix(&prefix), value.value.as_deref())
        else {
            continue;
        };
        if !is_inside(path) {
            continue;
        }
        let held = put.get(path);
        if scripts::is_the_branchs(project, path)? {
            // Git may have it only since it was put here. What it had is not
            // to be forgotten, and it is put again once Git has it no more.
            if held.is_some() {
                now.insert(path.to_owned(), Put::default());
            }
            applied.in_git.push(path.to_owned());
            continue;
        }
        let file = SharedFile::decode(file).map_err(io::Error::other)?;
        let given = hash(&file.contents, file.executable);
        let at = project.join(path);
        let there = hash_at(&at)?;
        if goes_there(held, there.as_deref(), &given, begun) {
            scripts::keep_out(project, path)?;
            now.insert(path.to_owned(), write(&at, &file)?);
            applied.undid_a_script |= held.is_some_and(|(given, left)| given != left);
        } else if let Some(held) = held {
            now.insert(path.to_owned(), held.clone());
        }
    }
    for path in put.keys().filter(|path| !now.contains_key(*path)) {
        if !scripts::is_the_branchs(project, path)? {
            remove(&project.join(path))?;
        }
    }
    keep(places, &record(places), &now)?;
    Ok(applied)
}

/// What an agent added to the files its person may share, in the checkout of
/// `repository` it works in at `folder`: to those they do, and to those at
/// `others`, of which amux has nothing. What one of the `scripts` adds is there
/// without it, and so is what `is_public` says the repository itself has of a
/// file that is not shared: it was begun as a copy of an example.
pub fn added(
    values: &[SharedValue],
    repository: &str,
    folder: &Path,
    others: &[String],
    scripts: &[&str],
    is_public: impl Fn(&str) -> bool,
) -> io::Result<Vec<AddedToFile>> {
    let prefix = file_name(repository, "");
    let mut files = BTreeMap::new();
    for value in values {
        if let (Some(path), Some(file)) = (value.name.strip_prefix(&prefix), &value.value) {
            let file = SharedFile::decode(&**file).map_err(io::Error::other)?;
            files.insert(path, Some(file.contents));
        }
    }
    for path in others.iter().filter(|it| settings::takes_lines(it, false)) {
        files.entry(path).or_default();
    }
    let mut added = Vec::new();
    for (path, shared) in files {
        if !is_inside(path) || scripts::is_the_branchs(folder, path)? {
            continue;
        }
        let there = match std::fs::read(folder.join(path)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            read => read?,
        };
        let is_shared = shared.is_some();
        // Lines are added to text.
        let (Ok(shared), Ok(there)) = (
            String::from_utf8(shared.unwrap_or_default()),
            String::from_utf8(there),
        ) else {
            continue;
        };
        let mut new = settings::added(&shared, &there);
        new.retain(|it| {
            let sets = format!("{}=", it.name);
            let by_a_script = scripts.iter().any(|script| script.contains(&sets));
            let is_new = is_shared || !it.value.is_empty() && !is_public(&it.value);
            is_new && !by_a_script
        });
        if !new.is_empty() {
            let lines: String = new.iter().map(|it| &*it.lines).collect();
            added.push(AddedToFile {
                path: path.to_owned(),
                lines: lines.into_bytes(),
            });
        }
    }
    Ok(added)
}

/// `added` without the settings that were `refused` for later sandboxes, each
/// by its file's path and its name.
pub fn not_refused(
    added: Vec<AddedToFile>,
    refused: impl Fn(&str, &str) -> bool,
) -> Vec<AddedToFile> {
    let left = added.into_iter().map(|mut file| {
        let text = String::from_utf8_lossy(&file.lines);
        let new = settings::added("", &text).into_iter();
        let new = new.filter(|it| !refused(&file.path, &it.name));
        file.lines = new.map(|it| it.lines).collect::<String>().into_bytes();
        file
    });
    left.filter(|file| !file.lines.is_empty()).collect()
}

/// What the lines of `added` set, by name; none unless that is all there is in
/// them.
pub fn names(added: &AddedToFile) -> Option<Vec<String>> {
    let text = std::str::from_utf8(&added.lines).ok()?;
    let (_, is_all) = settings::settings(text);
    let names: Vec<_> = settings::added("", text)
        .into_iter()
        .map(|it| it.name)
        .collect();
    (is_all && !names.is_empty()).then_some(names)
}

/// `file` with the lines of `added` that set what it doesn't.
pub fn with_added(file: SharedFile, added: &AddedToFile) -> SharedFile {
    let text = String::from_utf8_lossy(&file.contents);
    let lines = String::from_utf8_lossy(&added.lines);
    let whole = settings::with_added(&text, &lines).into_bytes();
    if whole == file.contents {
        return file;
    }
    SharedFile {
        contents: whole,
        from_agent: true,
        ..file
    }
}

/// Whether `proposal` is about how the repository is set up, or that it can't
/// be, and not only about what a file is to have.
pub fn is_of_a_setup(proposal: &SetUpProposal) -> bool {
    proposal.script.is_some() || proposal.adds.is_empty()
}

/// Runs `run`, which is a script of the repository's own. What that changes of
/// the files put in `project` is no agent's doing.
pub fn around_a_script<T>(
    places: &Places,
    project: &Path,
    run: impl FnOnce() -> T,
) -> io::Result<T> {
    let record = record(places);
    let there = |path: &str| hash_at(&project.join(path));
    let mut before = read(&record)?;
    for (path, put) in std::mem::take(&mut before) {
        if there(&path)?.as_ref() == Some(&put.1) {
            before.insert(path, put);
        }
    }
    let ran = run();
    // It may have taken minutes, and another file come meanwhile.
    let mut put = read(&record)?;
    for (path, was) in before {
        if let Some(there) = there(&path)?
            && let Some(put) = put.get_mut(&path).filter(|put| **put == was)
        {
            put.1 = there;
        }
    }
    keep(places, &record, &put)?;
    Ok(ran)
}

#[cfg(all(test, unix))] // out of scope on Windows: holding sandboxes
mod tests {
    use super::*;
    use crate::scripts::tests::{commit, repository};

    const SHOP: &str = "github.com/acme/shop";

    struct Shop {
        dir: tempfile::TempDir,
        places: Places,
        project: PathBuf,
    }

    impl Shop {
        fn new(files: &[(&str, &str)]) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let places = Places {
                home: dir.path().join("home"),
                private: dir.path().join("private"),
                git_settings: dir.path().join("gitconfig"),
            };
            let project = dir.path().join("shop");
            std::fs::create_dir_all(&project).unwrap();
            repository(&project, files);
            Self {
                dir,
                places,
                project,
            }
        }

        /// While its agent works there.
        fn applied(&self, values: &[SharedValue]) -> Applied {
            apply(&self.places, values, SHOP, &self.project, true).unwrap()
        }

        fn apply(&self, values: &[SharedValue]) -> Vec<String> {
            self.applied(values).in_git
        }

        fn write(&self, path: &str, text: &str) {
            std::fs::write(self.project.join(path), text).unwrap();
        }

        fn read(&self, path: &str) -> Option<String> {
            std::fs::read_to_string(self.project.join(path)).ok()
        }

        fn git(&self, args: &[&str]) -> String {
            let mut git = std::process::Command::new("git");
            let ran = git.args(args).current_dir(&self.project).output().unwrap();
            assert!(ran.status.success(), "git {args:?}: {ran:?}");
            String::from_utf8(ran.stdout).unwrap()
        }
    }

    fn file(path: &str, text: &str) -> SharedValue {
        value(
            path,
            SharedFile {
                contents: text.as_bytes().to_vec(),
                ..SharedFile::default()
            },
        )
    }

    fn value(path: &str, file: SharedFile) -> SharedValue {
        SharedValue {
            name: file_name(SHOP, path),
            stamp: None,
            value: Some(file.encode_to_vec()),
        }
    }

    /// One turned into a script, with nothing else of it changed.
    #[test]
    fn a_script_can_be_run() {
        let shop = Shop::new(&[("README.md", "Shop")]);
        let runs = |executable| {
            let contents = b"#!/bin/sh".to_vec();
            let file = SharedFile {
                contents,
                executable,
                ..SharedFile::default()
            };
            shop.apply(&[value("bin/check", file)]);
            let at = shop.project.join("bin/check").metadata().unwrap();
            os::fs::has_execute_bit(&at)
        };
        assert_eq!([runs(false), runs(true), runs(false)], [false, true, false]);
    }

    #[test]
    fn a_new_value_goes_where_nobody_changed_the_old_one() {
        let shop = Shop::new(&[("committed/.env", "the branch's")]);
        let first = [
            file("web/.env", "A=1"),
            file("api/.env", "A=1"),
            file("../out", "A=1"),
        ];
        shop.apply(&first);
        assert_eq!(shop.read("web/.env").as_deref(), Some("A=1"));
        assert!(!shop.dir.path().join("out").exists());
        assert_eq!(shop.git(&["status", "--porcelain"]), "");
        shop.write("web/.env", "A=agent");
        shop.apply(&first);
        assert_eq!(shop.read("web/.env").as_deref(), Some("A=agent"));
        let second = [file("web/.env", "A=2"), file("api/.env", "A=2")];
        shop.apply(&second);
        assert_eq!(shop.read("web/.env").as_deref(), Some("A=agent"));
        assert_eq!(shop.read("api/.env").as_deref(), Some("A=2"));
        // Its agent has put it back.
        shop.write("web/.env", "A=1");
        shop.apply(&second);
        assert_eq!(shop.read("web/.env").as_deref(), Some("A=2"));

        shop.write(".env", "its own");
        let left = shop.apply(&[
            file(".env", "KEY=a person's"),
            file("committed/.env", "KEY=a person's"),
        ]);
        assert_eq!(left, ["committed/.env"]);
        let theirs = Some("the branch's");
        assert_eq!(shop.read("committed/.env").as_deref(), theirs);
        assert_eq!(shop.read(".env").as_deref(), Some("its own"));
        shop.apply(&[]);
        assert_eq!(shop.read("committed/.env").as_deref(), theirs);
        assert_eq!(shop.read("web/.env"), None);
        assert_eq!(shop.read("api/.env"), None);
        assert_eq!(shop.read(".env").as_deref(), Some("its own"));
    }

    /// A setup may write the file itself, and what runs at every start may add
    /// to it. Neither is an agent's change.
    #[test]
    fn what_a_script_did_to_a_file_does_not_make_it_the_agents() {
        let shop = Shop::new(&[("README.md", "Shop")]);
        shop.write(".env", "A=example");
        let first = [file(".env", "A=1\n")];
        apply(&shop.places, &first, SHOP, &shop.project, false).unwrap();
        let resumes = || {
            let text = shop.read(".env").unwrap() + "PORT=3000\n";
            shop.write(".env", &text);
        };
        around_a_script(&shop.places, &shop.project, resumes).unwrap();
        assert!(!shop.applied(&first).undid_a_script);
        assert_eq!(shop.read(".env").as_deref(), Some("A=1\nPORT=3000\n"));
        assert!(shop.applied(&[file(".env", "A=2\n")]).undid_a_script);
        assert_eq!(shop.read(".env").as_deref(), Some("A=2\n"));

        shop.write(".env", "A=agent\n");
        around_a_script(&shop.places, &shop.project, resumes).unwrap();
        shop.applied(&[file(".env", "A=3\n")]);
        let own = Some("A=agent\nPORT=3000\n");
        assert_eq!(shop.read(".env").as_deref(), own);
    }

    #[test]
    fn what_an_agent_added_is_told_by_name_without_what_a_script_adds() {
        let shop = Shop::new(&[("committed/.env", "THEIRS=1")]);
        let worktree = shop.dir.path().join("worktree");
        shop.git(&["worktree", "add", "--quiet", worktree.to_str().unwrap()]);
        let shared = [
            file(".env", "A=1"),
            file("committed/.env", "A=1"),
            file("b", ""),
        ];
        let there = "A=2\nPORT=3000\nSTRIPE_KEY=sk_1\n";
        std::fs::write(worktree.join(".env"), there).unwrap();
        std::fs::write(worktree.join("committed/.env"), "THEIRS=1\nNEW=1").unwrap();
        let scripts = ["", "echo PORT=3000 >> .env"];
        // Begun as a copy of the repository's example.
        std::fs::write(worktree.join(".env.local"), "MODE=dev\nEMPTY=\nAPI=new").unwrap();
        let others = [".env".to_owned(), ".env.local".to_owned()];
        let added = added(&shared, SHOP, &worktree, &others, &scripts, |value| {
            value == "dev"
        });
        let added = added.unwrap();
        let [added, other] = &added[..] else {
            panic!("two files have something new: {}", added.len());
        };
        assert_eq!(
            (&*added.path, names(added)),
            (".env", Some(vec!["STRIPE_KEY".to_owned()]))
        );
        assert_eq!(
            (&*other.path, names(other)),
            (".env.local", Some(vec!["API".to_owned()]))
        );
        let now = |contents: &str| {
            let file = SharedFile {
                contents: contents.into(),
                ..SharedFile::default()
            };
            let now = with_added(file, added);
            (String::from_utf8(now.contents).unwrap(), now.from_agent)
        };
        assert_eq!(now("A=9"), ("A=9\nSTRIPE_KEY=sk_1\n".to_owned(), true));
        let since = "STRIPE_KEY=another";
        assert_eq!(now(since), (since.to_owned(), false));
    }

    #[test]
    fn a_refused_setting_goes_by_its_file_and_its_name() {
        let added = |path: &str, lines: &str| AddedToFile {
            path: path.to_owned(),
            lines: lines.into(),
        };
        let both = "API_KEY=\"a\nb\"\nMAIL_KEY=c\n";
        let all = vec![added(".env", both), added("web/.env", both)];
        let left = not_refused(all.clone(), |path, name| {
            path == ".env" && name == "API_KEY"
        });
        let but_one = [added(".env", "MAIL_KEY=c\n"), added("web/.env", both)];
        assert!(left == but_one);
        assert!(not_refused(all, |_, _| true).is_empty());
    }

    /// A folder that is a link on this branch leads to files Git has: what a
    /// person shared goes in none of them, and none of them is taken away.
    #[test]
    fn a_link_on_the_way_leads_to_no_file_of_the_branch() {
        let shop = Shop::new(&[("settings/key.json", "the branch's")]);
        let shared = [file("config/key.json", "a person's")];
        assert_eq!(shop.apply(&shared), Vec::<String>::new());
        assert_eq!(shop.read("config/key.json").as_deref(), Some("a person's"));

        std::fs::remove_dir_all(shop.project.join("config")).unwrap();
        std::os::unix::fs::symlink("settings", shop.project.join("config")).unwrap();
        commit(&shop.project);
        let theirs = Some("the branch's");
        for changed in [&[file("config/key.json", "another")][..], &[]] {
            shop.apply(changed);
            assert_eq!(shop.read("settings/key.json").as_deref(), theirs);
            assert_eq!(shop.git(&["status", "--porcelain"]), "");
        }
    }

    /// One Git would offer whatever it is told is not written at all.
    #[test]
    fn a_file_git_cannot_be_kept_from_is_not_put() {
        let shop = Shop::new(&[(".gitignore", "!keys.json\n")]);
        let shared = [file("keys.json", "a person's")];
        apply(&shop.places, &shared, SHOP, &shop.project, false).unwrap_err();
        assert_eq!(shop.read("keys.json"), None);
    }

    /// What was put is remembered though Git has it since, and is put again
    /// once it has it no more.
    #[test]
    fn a_file_git_has_only_since_it_was_put_is_not_forgotten() {
        let shop = Shop::new(&[("shop.js", "1"), ("theirs", "the branch's")]);
        let shared = [file("key", "a person's"), file("theirs", "a person's")];
        shop.apply(&shared);
        shop.git(&["add", "--force", "key"]);
        assert_eq!(shop.apply(&shared), ["key", "theirs"]);
        assert!(was_put(&shop.places, "key").unwrap());
        assert!(!was_put(&shop.places, "theirs").unwrap());
        shop.git(&["rm", "--quiet", "--force", "key"]);
        assert_eq!(shop.apply(&shared), ["theirs"]);
        assert_eq!(shop.read("key").as_deref(), Some("a person's"));
    }
}

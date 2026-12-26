//! The work a sandbox was made for: its repository checked out, set up,
//! and the agent on it started. Each part is done once for a disk and is
//! nothing to do again, so a daemon that starts halfway through, or a
//! device that says it twice, carries on from what is there.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use daemon_core::workspaces::StartFrom;
use prost::Message as _;
use sandbox_guest::sign_ins;
use wire::sandbox_config::Work;
use wire::{SandboxConfig, SandboxRepository, SandboxStep, SharedEnvFile, UnpushedWork};

use super::{Sandboxed, keep, list, places};
use crate::api::{At, Caller, Surface};
use crate::runtime::ProfileRuntime;
use crate::shared::sandboxes::env_name;
use crate::workspaces::git;

/// Where a machine that is only a sandbox keeps the repository. One place
/// for every sandbox of a repository: Claude Code files its conversations
/// by folder.
const WORK: &str = "/work";
/// The repository's own script that gets it ready to run.
const SET_UP: &str = ".agents/setup";
/// In the root, once the repository was set up on this disk.
pub(super) const IS_SET_UP: &str = "set-up";
/// How much of the end of a script's output is told.
const SAID: usize = 4_000;

impl Sandboxed {
    pub(super) async fn do_work(
        self: &Arc<Self>,
        runtime: &Arc<ProfileRuntime>,
    ) -> Result<(), String> {
        let config = self.config.lock().unwrap().clone();
        let mut task = match config.work.clone() {
            Some(Work::Task(task)) => task,
            Some(Work::SetUpWork(work)) => work.agent.ok_or("the setup chat has no agent")?,
            Some(Work::Check(_)) => return Err("this amux cannot check a set-up yet".into()),
            None => return Ok(()),
        };
        if let Some(repository) = config.repository.clone() {
            self.at_step(SandboxStep::Cloning, String::new());
            let (root, named) = (self.root.clone(), task.name.clone());
            let given = config.clone();
            let folder = off_the_runtime(move || {
                let folder = check_out(&work_folder(), &repository, named.as_deref())?;
                sign_ins::prepare(&places(&root), &folder)
                    .map_err(|error| format!("setting its programs up: {error}"))?;
                put_env_files(&folder, &given)?;
                Ok(folder)
            })
            .await?;
            if matches!(config.work, Some(Work::Task(_))) {
                self.at_step(SandboxStep::SettingUp, String::new());
                let (root, folder) = (self.root.clone(), folder.clone());
                let given = config.clone();
                off_the_runtime(move || set_up(&root, &folder, &given)).await?;
            }
            task.folder = folder.display().to_string();
        }
        let agent = task.agent_id.clone();
        let made = runtime
            .read_store(move |store| store.agent_by_id(&agent))
            .await
            .map_err(|_| "the daemon is stopping")?
            .map_err(|error| error.to_string())?
            .is_some();
        if !made {
            // The person who started it did so on the device that made the
            // sandbox, whose own analytics count it.
            let person = Caller::Person {
                at: At::Here,
                surface: Surface::Terminal,
            };
            crate::create::create(&**runtime, &person, task)
                .await
                .map_err(|error| error.message)?;
        }
        let mut held = self.config.lock().unwrap();
        held.work = None;
        keep(&self.root, &held).map_err(|error| format!("keeping that it is done: {error}"))
    }
}

async fn off_the_runtime<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| error.to_string())?
}

/// `/work`, or a folder in the home of a user who may not make that.
fn work_folder() -> PathBuf {
    let work = PathBuf::from(WORK);
    match std::fs::create_dir_all(&work) {
        Ok(()) => work,
        Err(_) => std::env::home_dir().unwrap_or_default().join("work"),
    }
}

/// The repository, cloned if it is not there, on a branch of its own.
fn check_out(
    work: &Path,
    repository: &SandboxRepository,
    named: Option<&str>,
) -> Result<PathBuf, String> {
    let address = &repository.address;
    let name = address
        .rsplit('/')
        .next()
        .filter(|name| !name.is_empty() && !name.starts_with('.'))
        .ok_or_else(|| format!("{address} is no repository's address"))?;
    let folder = work.join(name);
    if !folder.join(".git").exists() {
        std::fs::create_dir_all(work)
            .map_err(|error| format!("making {}: {error}", work.display()))?;
        // Cloned aside, so half a clone is never taken for one.
        let partial = work.join(format!(".{name}"));
        let _ = std::fs::remove_dir_all(&partial);
        let url = format!("https://{address}.git");
        let into = partial.display().to_string();
        // All of its history, but of large files only what is checked out.
        let filter = "--filter=blob:limit=1m";
        git(
            work,
            &["clone", "--quiet", "--no-checkout", filter, &url, &into],
        )?;
        std::fs::rename(&partial, &folder)
            .map_err(|error| format!("putting the clone in place: {error}"))?;
    }
    for (key, value) in [
        ("user.name", &repository.git_name),
        ("user.email", &repository.git_email),
    ] {
        if !value.is_empty() {
            git(&folder, &["config", key, value])?;
        }
    }
    let branch = named.unwrap_or("amux");
    let there = format!("refs/heads/{branch}");
    if git(&folder, &["rev-parse", "--verify", "--quiet", &there]).is_ok() {
        // Made by an earlier try, or the clone's own: where it is, it stays,
        // with whatever was done on it.
        if git(&folder, &["symbolic-ref", "--quiet", "HEAD"]).as_deref() != Ok(&there) {
            git(&folder, &["switch", "--quiet", branch])?;
        } else if git(&folder, &["ls-files"]).is_ok_and(|files| files.is_empty()) {
            git(&folder, &["reset", "--quiet", "--hard"])?;
        }
        return Ok(folder);
    }
    use wire::start_from::At as From;
    let from = match repository.start_from.clone().and_then(|from| from.at) {
        None | Some(From::DefaultBranch(_)) => StartFrom::DefaultBranch,
        Some(From::Branch(name)) => StartFrom::Branch(name),
        Some(From::PullRequest(number)) => StartFrom::PullRequest(number),
    };
    let commit = crate::workspaces::start_commit(&folder, &from)?;
    git(&folder, &["switch", "--quiet", "--create", branch, &commit])?;
    Ok(folder)
}

/// Puts the repository's `.env` files where they go, and takes away those
/// it no longer has. Git is told not to offer them.
fn put_env_files(folder: &Path, config: &SandboxConfig) -> Result<(), String> {
    let Some(repository) = &config.repository else {
        return Ok(());
    };
    let under = env_name(&repository.address, "");
    let mut ignored = Vec::new();
    for (name, entry) in list(config).entries() {
        let Some(path) = name.strip_prefix(&under) else {
            continue;
        };
        let inside = Path::new(path)
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_)));
        if !inside {
            return Err(format!("{path} is not a path in the repository"));
        }
        let at = folder.join(path);
        let Some(value) = &entry.value else {
            let _ = std::fs::remove_file(&at);
            continue;
        };
        let file = SharedEnvFile::decode(&**value).map_err(|error| error.to_string())?;
        if let Some(parent) = at.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        os::fs::write_durably(&at, &file.contents)
            .map_err(|error| format!("writing {path}: {error}"))?;
        ignored.push(format!("/{path}\n"));
    }
    let exclude = folder.join(".git/info/exclude");
    let held = std::fs::read_to_string(&exclude).unwrap_or_default();
    let new: String = ignored
        .into_iter()
        .filter(|line| !held.contains(line.as_str()))
        .collect();
    if new.is_empty() {
        return Ok(());
    }
    let _ = std::fs::create_dir_all(folder.join(".git/info"));
    std::fs::write(&exclude, format!("{}\n{new}", held.trim_end()))
        .map_err(|error| format!("keeping its .env files out of Git: {error}"))
}

/// Runs the repository's set-up script, once for a disk.
fn set_up(root: &Path, folder: &Path, config: &SandboxConfig) -> Result<(), String> {
    let done = root.join(IS_SET_UP);
    if done.exists() {
        return Ok(());
    }
    let mut command = Command::new("sh");
    match &config.set_up {
        Some(script) if !script.setup.is_empty() => command.arg("-c").arg(&script.setup),
        _ if folder.join(SET_UP).is_file() => match runs_itself(&folder.join(SET_UP)) {
            true => {
                command = Command::new(folder.join(SET_UP));
                &mut command
            }
            false => command.arg(SET_UP),
        },
        _ => return Ok(()),
    };
    let ran = command
        .current_dir(folder)
        .envs(agent_dir::given::environment())
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("running the set-up script: {error}"))?;
    let mut said = String::from_utf8_lossy(&ran.stdout).into_owned();
    said.push_str(&String::from_utf8_lossy(&ran.stderr));
    if !ran.status.success() {
        let from = said.ceil_char_boundary(said.len().saturating_sub(SAID));
        return Err(format!(
            "the set-up script failed ({}):\n{}",
            ran.status,
            &said[from..]
        ));
    }
    std::fs::write(done, []).map_err(|error| format!("keeping that it is set up: {error}"))
}

#[cfg(unix)]
fn runs_itself(script: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::metadata(script).is_ok_and(|script| script.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn runs_itself(_: &Path) -> bool {
    false
}

/// What the working tree at `tree` has that no remote does; none when that
/// is nothing.
pub(super) fn unpushed(tree: &Path) -> Option<UnpushedWork> {
    let lines = |args: &[&str]| -> Vec<String> {
        git(tree, args)
            .map(|said| said.lines().map(str::to_owned).collect())
            .unwrap_or_default()
    };
    let branches = lines(&["for-each-ref", "--format=%(refname:short)", "refs/heads"])
        .into_iter()
        .filter_map(|name| {
            let branch = format!("refs/heads/{name}");
            let ahead = [
                "rev-list",
                "--count",
                &branch,
                "--not",
                "--remotes",
                "--glob=refs/amux/pull/*",
            ];
            let commits = git(tree, &ahead).ok()?.parse().ok()?;
            (commits > 0).then_some(wire::UnpushedBranch { name, commits })
        })
        .collect();
    let work = UnpushedWork {
        folder: tree.display().to_string(),
        changed_files: lines(&["status", "--porcelain", "--untracked-files=all"]).len() as u32,
        stashes: lines(&["stash", "list"]).len() as u32,
        branches,
    };
    let nothing = work.changed_files == 0 && work.stashes == 0 && work.branches.is_empty();
    (!nothing).then_some(work)
}

#[cfg(test)]
mod tests {
    use wire::start_from::At as From;

    use super::*;

    /// `origin` with one commit on `main`, reached by the address a sandbox
    /// is given, and what is made in the test's own folder.
    fn origin(home: &Path) -> PathBuf {
        let origin = home.join("origin");
        std::fs::create_dir_all(&origin).unwrap();
        for args in [
            &["init", "--quiet", "--initial-branch=main"][..],
            &["config", "user.name", "Test"],
            &["config", "user.email", "test@example.com"],
            &["commit", "--quiet", "--allow-empty", "-m", "First"],
        ] {
            git(&origin, args).unwrap();
        }
        std::fs::write(origin.join("shop.js"), "1").unwrap();
        git(&origin, &["add", "."]).unwrap();
        git(&origin, &["commit", "--quiet", "-m", "A shop"]).unwrap();
        origin
    }

    #[test]
    fn work_that_no_remote_has_is_found_wherever_git_keeps_it() {
        let home = tempfile::tempdir().unwrap();
        let origin = origin(home.path());
        let clone = home.path().join("clone");
        let (from, to) = (origin.display().to_string(), clone.display().to_string());
        git(home.path(), &["clone", "--quiet", &from, &to]).unwrap();
        git(&clone, &["config", "user.name", "Test"]).unwrap();
        git(&clone, &["config", "user.email", "test@example.com"]).unwrap();
        assert_eq!(unpushed(&clone), None);

        std::fs::write(clone.join("shop.js"), "2").unwrap();
        git(&clone, &["stash", "--quiet"]).unwrap();
        git(&clone, &["switch", "--quiet", "--create", "sale"]).unwrap();
        git(
            &clone,
            &["commit", "--quiet", "--allow-empty", "-m", "Sale"],
        )
        .unwrap();
        git(&clone, &["switch", "--quiet", "main"]).unwrap();
        std::fs::create_dir(clone.join("new")).unwrap();
        for file in ["shop.js", "new/a", "new/b"] {
            std::fs::write(clone.join(file), "3").unwrap();
        }
        let found = unpushed(&clone).unwrap();
        assert_eq!((found.changed_files, found.stashes), (3, 1));
        let sale = wire::UnpushedBranch {
            name: "sale".into(),
            commits: 1,
        };
        assert_eq!(found.branches, [sale]);
    }

    /// A daemon that stopped halfway checks out again over what is there,
    /// and an agent's own work on it is left alone.
    #[test]
    fn checking_out_again_changes_nothing() {
        let home = tempfile::tempdir().unwrap();
        let work = home.path().join("work");
        let folder = work.join("shop");
        std::fs::create_dir_all(&work).unwrap();
        let from = origin(home.path()).display().to_string();
        let to = folder.display().to_string();
        git(&work, &["clone", "--quiet", "--no-checkout", &from, &to]).unwrap();
        let repository = SandboxRepository {
            address: "example.com/acme/shop".into(),
            start_from: Some(wire::StartFrom {
                at: Some(From::Branch("main".into())),
            }),
            git_name: "Ada".into(),
            git_email: "ada@example.com".into(),
        };
        let again = || check_out(&work, &repository, Some("fix-cart")).unwrap();
        assert_eq!(again(), folder);
        assert_eq!(
            std::fs::read_to_string(folder.join("shop.js")).unwrap(),
            "1"
        );
        std::fs::write(folder.join("shop.js"), "mine").unwrap();
        git(&folder, &["commit", "--quiet", "--all", "-m", "Mine"]).unwrap();
        std::fs::write(folder.join("shop.js"), "not yet").unwrap();
        again();
        let author = git(&folder, &["log", "-1", "--format=%an %s"]).unwrap();
        assert_eq!(author, "Ada Mine");
        assert_eq!(
            git(&folder, &["branch", "--show-current"]).unwrap(),
            "fix-cart"
        );
        let text = std::fs::read_to_string(folder.join("shop.js")).unwrap();
        assert_eq!(text, "not yet");
    }
}

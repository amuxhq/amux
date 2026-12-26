//! What an agent's working tree changed, and what deleting the agent
//! would take with it, as this host answers them.
//!
//! Both are answered only for this host's own agents: only the owner has
//! the working tree, and only the owner removes a workspace. A copy of
//! another host's agent is not found here, and the refusal names that
//! host, since that is where the call goes.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};

use daemon_core::workspaces::{Kind, Resolved};
use git_facts::{Base, GitError};
use highlight::Language;
use store::{AgentKey, AgentRow, StoreError};
use wire::{
    ChangedFile, ErrorCode, FileFlag, FileStatus, GetChangesRequest, GetChangesResponse,
    PreviewDeleteRequest, PreviewDeleteResponse, get_changes_request,
};

use crate::api::Caller;
use crate::create::Starts;
use crate::grpc::wire_error;
use crate::handle::Host;
use crate::runtime::ProfileRuntime;
use crate::{AgentId, HostId, spec};

/// Why a call about one of this host's agents found none.
#[derive(Debug, thiserror::Error)]
pub enum NotHere {
    #[error("no agent with that id")]
    NoAgent,
    /// This host holds a copy of the agent, which another host runs: a
    /// client that sent the call here meant to send it there.
    #[error(
        "that agent runs on {name}, not on this host, which holds only a copy of it; ask {name} (host {host})"
    )]
    Elsewhere { host: HostId, name: String },
    #[error("the store: {0}")]
    Store(#[from] StoreError),
}

impl NotHere {
    pub fn to_wire(&self) -> wire::Error {
        let code = match self {
            Self::NoAgent | Self::Elsewhere { .. } => ErrorCode::NotFound,
            Self::Store(_) => ErrorCode::Internal,
        };
        wire_error(code, self.to_string())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ChangesError {
    #[error(transparent)]
    NotHere(#[from] NotHere),
    #[error("a branch to compare with has a name")]
    NoBranchName,
    #[error(
        "its worktree was removed once it was settled: write to it, and the worktree comes back"
    )]
    TidiedAway,
    #[error(transparent)]
    Git(#[from] GitError),
    #[error("reading the agent's spec: {0}")]
    Spec(io::Error),
    #[error("the store: {0}")]
    Store(#[from] StoreError),
}

impl ChangesError {
    pub fn to_wire(&self) -> wire::Error {
        let code = match self {
            Self::NotHere(not_here) => return not_here.to_wire(),
            Self::NoBranchName => ErrorCode::InvalidArgument,
            // The folder is not a repository, or the branch named shares
            // no history with it: the agent's state, not this host's.
            Self::TidiedAway | Self::Git(_) => ErrorCode::FailedPrecondition,
            Self::Spec(_) | Self::Store(_) => ErrorCode::Internal,
        };
        wire_error(code, self.to_string())
    }
}

/// One of this host's own agents' rows, by its id.
pub(crate) async fn own_row(here: &impl Host, agent: AgentId) -> Result<AgentRow, NotHere> {
    let row = here
        .read(move |store| store.agent_by_id(agent.as_bytes()))
        .await?
        .ok_or(NotHere::NoAgent)?;
    if row.agent.host == here.id().as_bytes() {
        return Ok(row);
    }
    let host = HostId::from_slice(&row.agent.host).map_err(|_| NotHere::NoAgent)?;
    Err(NotHere::Elsewhere {
        host,
        name: here.name_of(host),
    })
}

/// One of this host's own agents' rows, by the id a request names.
pub(crate) async fn own_agent(here: &impl Host, agent: &[u8]) -> Result<AgentRow, wire::Error> {
    own_row(here, named_agent(agent)?)
        .await
        .map_err(|error| error.to_wire())
}

/// The agent id a request gives.
pub(crate) fn named_agent(id: &[u8]) -> Result<AgentId, wire::Error> {
    AgentId::from_slice(id).map_err(|_| {
        wire_error(
            ErrorCode::InvalidArgument,
            format!("an agent id is 16 bytes, not {}", id.len()),
        )
    })
}

impl ProfileRuntime {
    /// What changed in the working tree of one of this host's agents
    /// against `base`: HEAD, a branch, or with none the default rule, from
    /// the base branch the agent's spec recorded.
    pub async fn changes(
        &self,
        agent: AgentId,
        base: Option<get_changes_request::Base>,
    ) -> Result<GetChangesResponse, ChangesError> {
        let row = own_row(self, agent).await?;
        changes_of(self, &row, base, &[]).await
    }

    /// What deleting one of this host's agents now would take with it.
    /// Changes nothing.
    pub async fn preview_delete(
        &self,
        agent: AgentId,
    ) -> Result<PreviewDeleteResponse, ChangesError> {
        let row = own_row(self, agent).await?;
        preview_delete_of(self, &row).await
    }
}

/// AgentService.PreviewDelete: what deleting the agent now would take with
/// it. Whoever may delete the agent may ask, by the same rule as
/// DeleteAgent's, so a warning is shown exactly to those who could act on it.
pub async fn preview_delete(
    host: &impl Starts,
    caller: &Caller,
    request: PreviewDeleteRequest,
) -> Result<PreviewDeleteResponse, wire::Error> {
    let row = own_agent(host, &request.agent_id).await?;
    caller.person_or_parent(&row, "an agent deletes only its own children")?;
    preview_delete_of(host, &row)
        .await
        .map_err(|error| error.to_wire())
}

async fn preview_delete_of(
    host: &impl Starts,
    row: &AgentRow,
) -> Result<PreviewDeleteResponse, ChangesError> {
    let rows = host.read(|store| store.agents()).await?;
    let backends = host.workspaces().clone();
    let agent = row.agent.clone();
    let removes_workspace = os::task::aside(move || {
        removes_workspace(&rows, &agent, |folder| backends.resolve(folder))
    })
    .await
    .expect("resolving workspaces does not panic");
    let folder = Path::new(&row.folder);
    // A folder that is gone has nothing left to lose.
    let facts = match folder.is_dir() {
        true => git_facts::delete_facts(folder).await?,
        false => None,
    };
    let (branch, own_commits, uncommitted) = match facts {
        Some(facts) => (facts.branch, facts.own_commits, facts.uncommitted),
        None => (None, None, git_facts::ChangeTotals::default()),
    };
    Ok(PreviewDeleteResponse {
        removes_workspace,
        branch,
        own_commits,
        uncommitted: Some(wire::ChangeTotals {
            files: uncommitted.files,
            added: uncommitted.added,
            removed: uncommitted.removed,
        }),
    })
}

/// ReviewService.GetChanges: a person may ask about any of this host's
/// agents, and an agent about its own children.
pub async fn get_changes(
    host: &impl Host,
    caller: &Caller,
    request: GetChangesRequest,
) -> Result<GetChangesResponse, wire::Error> {
    let row = own_agent(host, &request.agent_id).await?;
    caller.person_or_parent(&row, "an agent reads only its own children's changes")?;
    changes_of(host, &row, request.base, &request.lines_of)
        .await
        .map_err(|error| error.to_wire())
}

async fn changes_of(
    host: &impl Host,
    row: &AgentRow,
    base: Option<get_changes_request::Base>,
    lines_of: &[String],
) -> Result<GetChangesResponse, ChangesError> {
    let base = match base {
        Some(get_changes_request::Base::Head(_)) => Base::Head,
        Some(get_changes_request::Base::Branch(branch)) if branch.is_empty() => {
            return Err(ChangesError::NoBranchName);
        }
        Some(get_changes_request::Base::Branch(branch)) => Base::Branch(branch),
        None => Base::Default {
            recorded_branch: recorded_base_branch(host, row)?,
        },
    };
    let folder = PathBuf::from(&row.folder);
    if !folder.is_dir() {
        let tidied = host.read(|store| store.tidied_worktrees()).await?;
        if tidied.iter().any(|tidied| folder.starts_with(&tidied.path)) {
            return Err(ChangesError::TidiedAway);
        }
    }
    let mut changes = git_facts::changes(&folder, &base, lines_of).await?;
    let files = os::task::aside(move || {
        changes
            .files
            .into_iter()
            .map(|file| {
                let lines = changes.lines.remove(&file.path).unwrap_or_default();
                changed_file(&changes.root, file, lines)
            })
            .collect()
    })
    .await
    .expect("naming the files' languages does not panic");
    let used = changes.base;
    Ok(GetChangesResponse {
        // On the base branch itself the comparison ran from where the
        // branch left its upstream, so the upstream is the branch it was
        // made against: the commit is always the merge base with the
        // branch named here, or HEAD when none is.
        base_branch: used.upstream.or(used.branch).unwrap_or_default(),
        base_commit: used.commit.unwrap_or_default(),
        files,
    })
}

/// The branch the agent's worktree was made from, as its newest spec
/// records it: none for an agent that started in a folder of its own.
fn recorded_base_branch(host: &impl Host, row: &AgentRow) -> Result<Option<String>, ChangesError> {
    let Ok(id) = AgentId::from_slice(&row.agent.agent) else {
        return Ok(None);
    };
    match spec::newest(&host.roots().agent(id)) {
        Ok(spec) => Ok(spec.and_then(|spec| spec.base_branch)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(ChangesError::Spec(error)),
    }
}

/// Whether deleting `agent` removes its workspace, from the rows this host
/// holds and the workspaces on disk: the workspace goes with its last member
/// when this host made it. The agent's descendants go with it, so a member
/// among them does not keep the workspace; any other agent of this host
/// working in it does. The host checks again when it removes the workspace.
fn removes_workspace(
    rows: &[AgentRow],
    agent: &AgentKey,
    resolve: impl Fn(&str) -> Resolved,
) -> bool {
    let Some(target) = rows
        .iter()
        .find(|row| row.agent == *agent && row.native.is_none())
    else {
        return false;
    };
    let resolved = resolve(&target.folder);
    if !resolved.made_here || resolved.workspace.kind == Kind::Folder {
        return false;
    }
    let going = family(rows, agent);
    let root = Path::new(&resolved.workspace.id);
    let mut checked = BTreeSet::new();
    !rows.iter().any(|other| {
        if other.agent.host != agent.host || other.native.is_some() || going.contains(&other.agent)
        {
            return false;
        }
        if other.folder == target.folder {
            return true;
        }
        // Worktree workspace ids are the canonical root path of the worktree,
        // so an agent outside that tree cannot share it. Deduplicate distinct
        // subfolders inside the tree so each is resolved at most once.
        if !Path::new(&other.folder).starts_with(root) {
            return false;
        }
        if !checked.insert(other.folder.as_str()) {
            return false;
        }
        resolve(&other.folder).workspace == resolved.workspace
    })
}

/// The agent and every descendant among `rows`, on any host: a child on a
/// paired host goes with its parent too, and so does a child it made here.
fn family(rows: &[AgentRow], agent: &AgentKey) -> BTreeSet<AgentKey> {
    let mut children: BTreeMap<&AgentKey, Vec<&AgentKey>> = BTreeMap::new();
    for row in rows {
        if let Some(parent) = &row.parent {
            children.entry(parent).or_default().push(&row.agent);
        }
    }
    let mut going = BTreeSet::new();
    let mut stack = vec![agent];
    while let Some(at) = stack.pop() {
        if going.insert(at.clone()) {
            stack.extend(children.get(at).into_iter().flatten().copied());
        }
    }
    going
}

/// One file as the wire says it, its language picked by the one rule every
/// client colours code by.
fn changed_file(
    root: &Path,
    file: git_facts::ChangedFile,
    lines: Vec<git_facts::ChangedLines>,
) -> ChangedFile {
    let status = match file.status {
        git_facts::Status::Changed => FileStatus::Changed,
        git_facts::Status::Created => FileStatus::Created,
        git_facts::Status::Deleted => FileStatus::Deleted,
        git_facts::Status::Renamed => FileStatus::Renamed,
    };
    let readable = !file.binary && !file.flags.large && file.status != git_facts::Status::Deleted;
    let language = Language::from_path(&file.path)
        .or_else(|| {
            readable
                .then(|| first_line(&root.join(&file.path)))
                .flatten()
                .and_then(|line| Language::from_file(&file.path, &line))
        })
        .map_or_else(String::new, |language| language.name().to_owned());
    let flags = [
        (file.flags.generated, FileFlag::Generated),
        (file.flags.lockfile, FileFlag::Lockfile),
        (file.flags.vendored, FileFlag::Vendored),
        (file.flags.large, FileFlag::Large),
    ]
    .into_iter()
    .filter_map(|(set, flag)| set.then_some(flag as i32))
    .collect();
    ChangedFile {
        path: file.path,
        old_path: file.old_path,
        status: status as i32,
        added: file.added,
        removed: file.removed,
        binary: file.binary,
        language,
        flags,
        changes: lines
            .into_iter()
            .map(|lines| wire::ChangedLines {
                start: lines.start,
                count: lines.count,
                removed: lines.removed,
            })
            .collect(),
    }
}

/// How much of a file is read for the `#!` line a script without an
/// extension names its language by.
const SHEBANG_BYTES: u64 = 256;

/// The file's first line, for its `#!`; none when it cannot be read, and
/// none for anything but a regular file. A symbolic link is never opened:
/// it may point outside the checkout, or at a pipe an open would wait on.
fn first_line(path: &Path) -> Option<String> {
    if !std::fs::symlink_metadata(path).ok()?.is_file() {
        return None;
    }
    let mut head = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(SHEBANG_BYTES)
        .read_to_end(&mut head)
        .ok()?;
    let text = String::from_utf8_lossy(&head);
    Some(text.lines().next().unwrap_or_default().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A script's `#!` names its language, but only a regular file is read
    /// for it: a link to a script outside the checkout, or to a pipe that
    /// would hold an open forever, names none and returns at once.
    #[cfg(unix)] // Unix only by nature: a FIFO, which a path names and an open of waits on
    #[test]
    fn only_a_regular_file_is_read_for_its_language() {
        fn created(path: &str) -> git_facts::ChangedFile {
            git_facts::ChangedFile {
                path: path.to_owned(),
                old_path: None,
                status: git_facts::Status::Created,
                added: 1,
                removed: 0,
                binary: false,
                flags: git_facts::Flags::default(),
            }
        }

        let checkout = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let root = checkout.path().to_owned();
        std::fs::write(root.join("run"), "#!/bin/sh\necho hi\n").unwrap();
        let script = outside.path().join("script");
        std::fs::write(&script, "#!/bin/sh\necho hi\n").unwrap();
        std::os::unix::fs::symlink(&script, root.join("outside")).unwrap();
        let pipe = outside.path().join("pipe");
        let made = std::process::Command::new("mkfifo")
            .arg(&pipe)
            .status()
            .unwrap();
        assert!(made.success());
        std::os::unix::fs::symlink(&pipe, root.join("waits")).unwrap();

        let (sent, named) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let languages: Vec<_> = ["run", "outside", "waits"]
                .into_iter()
                .map(|path| changed_file(&root, created(path), Vec::new()).language)
                .collect();
            let _ = sent.send(languages);
        });
        let languages = named
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("naming the languages does not wait on a pipe");
        assert_eq!(
            languages[0],
            Language::from_file("run", "#!/bin/sh").unwrap().name()
        );
        assert_eq!(languages[1..], ["", ""]);
    }

    fn key(host: u8, agent: u8) -> AgentKey {
        AgentKey::new(vec![host; 16], vec![agent; 16])
    }

    fn member(agent: AgentKey, parent: Option<AgentKey>, workspace: &str) -> AgentRow {
        let mut row = AgentRow::new(agent, wire::Kind::Claude, workspace);
        row.parent = parent;
        row
    }

    fn resolved(kind: Kind, made_here: bool) -> impl Fn(&str) -> Resolved {
        move |folder| Resolved {
            workspace: daemon_core::workspaces::Key {
                kind,
                id: folder.to_owned(),
            },
            made_here,
        }
    }

    #[test]
    fn a_workspace_goes_with_its_last_member_and_its_family() {
        let (parent, child, grandchild) = (key(1, 1), key(1, 2), key(2, 3));
        let rows = vec![
            member(parent.clone(), None, "/w/fix"),
            member(child.clone(), Some(parent.clone()), "/w/fix"),
            // A child the child made on a paired host, and its own child
            // back here: both go with the family.
            member(grandchild.clone(), Some(child.clone()), "/p/fix"),
            member(key(1, 4), Some(grandchild), "/w/fix"),
        ];
        assert!(removes_workspace(&rows, &parent, resolved(Kind::Git, true)));
        assert!(
            !removes_workspace(&rows, &child, resolved(Kind::Git, true)),
            "its parent outside the child's family still works there"
        );
    }

    #[test]
    fn a_workspace_another_agent_works_in_stays() {
        let (agent, other) = (key(1, 1), key(1, 2));
        let shared = vec![
            member(agent.clone(), None, "/w/fix"),
            member(other, None, "/w/fix"),
        ];
        assert!(!removes_workspace(
            &shared,
            &agent,
            resolved(Kind::Git, true)
        ));

        // The same folder on another host is another workspace.
        let elsewhere = vec![
            member(agent.clone(), None, "/w/fix"),
            member(key(2, 2), None, "/w/fix"),
        ];
        assert!(removes_workspace(
            &elsewhere,
            &agent,
            resolved(Kind::Git, true)
        ));
    }

    #[test]
    fn a_workspace_this_host_did_not_make_or_a_plain_folder_stays() {
        let agent = key(1, 1);
        assert!(!removes_workspace(
            &[member(agent.clone(), None, "/w/fix")],
            &agent,
            resolved(Kind::Git, false)
        ));
        assert!(!removes_workspace(
            &[member(agent.clone(), None, "/w/fix")],
            &agent,
            resolved(Kind::Folder, true)
        ));
        assert!(!removes_workspace(&[], &agent, resolved(Kind::Git, true)));
    }

    #[test]
    fn removes_workspace_skips_unrelated_folders_and_checks_subfolders_once() {
        use std::cell::RefCell;

        let (agent, sibling_sub, sibling_sub_2, unrelated) =
            (key(1, 1), key(1, 2), key(1, 3), key(1, 4));
        let rows = vec![
            member(agent.clone(), None, "/w/fix"),
            member(unrelated, None, "/w/other"),
            member(key(1, 5), None, "/w/fix2"),
            member(sibling_sub, None, "/w/fix/packages/a"),
            member(sibling_sub_2, None, "/w/fix/packages/a"),
        ];
        let seen = RefCell::new(Vec::new());
        let stays = !removes_workspace(&rows, &agent, |folder| {
            seen.borrow_mut().push(folder.to_owned());
            let id = if folder.starts_with("/w/fix/packages") {
                "/w/fix"
            } else {
                folder
            };
            Resolved {
                workspace: daemon_core::workspaces::Key {
                    kind: Kind::Git,
                    id: id.to_owned(),
                },
                made_here: true,
            }
        });
        assert!(stays, "a sibling in a subfolder keeps the worktree");
        assert_eq!(
            *seen.borrow(),
            vec!["/w/fix".to_owned(), "/w/fix/packages/a".to_owned()],
            "unrelated folders are skipped and duplicate subfolders resolved once"
        );
    }

    #[test]
    fn a_files_language_is_picked_by_its_path_then_its_first_line() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("deploy"), "#!/usr/bin/env bash\necho\n").unwrap();
        std::fs::write(dir.path().join("notes"), "plain words\n").unwrap();
        let file = |path: &str, status| git_facts::ChangedFile {
            path: path.to_owned(),
            old_path: None,
            status,
            added: 1,
            removed: 0,
            binary: false,
            flags: git_facts::Flags::default(),
        };
        let language =
            |path: &str, status| changed_file(dir.path(), file(path, status), Vec::new()).language;
        assert_eq!(language("src/main.rs", git_facts::Status::Changed), "rust");
        assert_eq!(language("deploy", git_facts::Status::Created), "bash");
        assert_eq!(language("notes", git_facts::Status::Changed), "");
        assert_eq!(
            language("gone", git_facts::Status::Deleted),
            "",
            "a deleted file is not read"
        );
    }
}

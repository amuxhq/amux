//! wt trees, through wt's library: made for a repository wt is configured
//! for (its own `.wt.toml` or a user-layer configuration, as wt itself
//! decides), held while an agent is awake in them, started and stopped
//! with their agents, and removed with their last one. A tree this host
//! made has the owner `amux:<host id>`; any other tree, a person's
//! included, is hand-made, and amux only holds it and runs its agents in
//! its environment.
//!
//! wt's state is files under its home that every copy of wt on the machine
//! meets through, so the claims here are file locks like a `wt shell`'s,
//! and a stop waits for every other holder, this host's own claim among
//! them.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

use daemon_core::workspaces::{
    Key, Kind, Plan, PlanRefusal, Planned, Removal, Resolved, StartFrom,
};
use store::TidiedWorktree;
use uuid::Uuid;

use super::{
    Environment, Holder, Maker, Tidy, branch_start, broken, canonical_beyond, delete_if_empty,
    inspect, marked_at, refused, restore_branch, start_commit,
};

/// The file in a tree's private git directory written when amux had set the
/// tree up, and again when its create hook ended: what was there by then is
/// not a person's work. wt's own record of the hook is written again
/// whenever somebody runs the hook, and so says less.
const SET_UP: &str = "amux-set-up";

/// The wt trees of one host.
pub struct WtBackend {
    /// wt's home, or none for wt's own default.
    home: Option<PathBuf>,
    /// What this host's trees record as their owner.
    owner: String,
    /// amux's claim on each tree it holds, by the tree's root.
    holds: Mutex<HashMap<String, ::wt::Hold>>,
}

/// The owner a tree this host made records.
pub fn owner_of(host: Uuid) -> String {
    format!("amux:{host}")
}

impl WtBackend {
    pub fn new(host: Uuid, home: Option<PathBuf>) -> Self {
        Self {
            home,
            owner: owner_of(host),
            holds: Mutex::new(HashMap::new()),
        }
    }

    /// wt as it stands now: its settings are read afresh each time, so a
    /// change a person makes counts from the next call.
    fn open(&self) -> Result<::wt::Wt, ::wt::Error> {
        match &self.home {
            Some(home) => ::wt::Wt::with_home(home),
            None => ::wt::Wt::open(),
        }
    }

    /// Removes the tree, and its branch when that has no commits of its own.
    /// The branch is deleted here rather than by wt, by the rule a delete's
    /// warning counts with, so the two cannot disagree.
    fn remove(&self, wt: &::wt::Wt, tree: &::wt::Tree, discard: bool) -> Result<(), ::wt::Error> {
        let options = ::wt::Remove {
            ignore_dirty: discard,
            delete_empty_branch: false,
            ..::wt::Remove::default()
        };
        let removed = wt.remove(tree, options)?;
        for warning in &removed.warnings {
            tracing::warn!(root = %tree.root.display(), %warning, "removing a wt tree");
        }
        if let Some(branch) = &removed.branch
            && let Err(error) = delete_if_empty(&tree.main, branch)
        {
            tracing::warn!(root = %tree.root.display(), %error, "deleting a wt tree's empty branch failed");
        }
        Ok(())
    }

    /// The tree whose root is the workspace's id.
    fn tree(&self, workspace: &Key) -> Result<::wt::Tree, String> {
        let wt = self.open().map_err(|error| error.to_string())?;
        let tree = wt
            .find(None, Path::new(&workspace.id))
            .map_err(|error| error.to_string())?;
        if canonical(&tree.root) != workspace.id {
            return Err(format!("{} is no longer a tree of its own", workspace.id));
        }
        Ok(tree)
    }
}

fn canonical(path: &Path) -> String {
    crate::plain_paths::canonical(path)
        .unwrap_or_else(|_| path.to_owned())
        .to_string_lossy()
        .into_owned()
}

/// Refuses a plan that no longer puts the tree where the workspace is.
fn still_at(planned: &::wt::Planned, workspace: &Key) -> Result<(), ::wt::Error> {
    if canonical_beyond(&planned.path).to_string_lossy() == workspace.id {
        return Ok(());
    }
    Err(::wt::Error::Conflict(format!(
        "the tree would now be at {}",
        planned.path.display()
    )))
}

/// Makes the planned tree, with its inputs, and starts its create hook.
fn set_up(
    wt: &::wt::Wt,
    planned: &::wt::Planned,
    options: ::wt::NewTree,
) -> Result<(), ::wt::Error> {
    let created = wt.new_tree(planned, options)?;
    for warning in &created.warnings {
        tracing::info!(path = %planned.path.display(), %warning, "making a wt tree");
    }
    let tree = created.tree;
    tree.copy_inputs()?;
    // The files wt writes into the tree, which it otherwise would as the
    // first agent launches, when they would pass for somebody's. What is
    // wrong with them is said then.
    let _ = tree.env();
    // The create hook builds on in the background; wt keeps a start, a stop
    // or a removal behind it.
    let creating = tree.spawn_create()?;
    let mark = git_facts::private_dir(&tree.root)
        .ok_or_else(|| ::wt::Error::Conflict("the tree has no git directory".into()))?
        .join(SET_UP);
    let is_set_up = move || {
        std::fs::write(&mark, "").map_err(|error| {
            ::wt::Error::Conflict(format!("noting that the tree is set up: {error}"))
        })
    };
    is_set_up()?;
    if let Some(mut child) = creating {
        std::thread::spawn(move || {
            let _ = child.wait();
            // Gone already, or not to be written: its files then count as
            // somebody's, and keep the tree.
            let _ = is_set_up();
        });
    }
    Ok(())
}

impl Maker for WtBackend {
    fn plan(
        &self,
        folder: &Path,
        name: &str,
        from: &StartFrom,
    ) -> Result<Option<Planned>, PlanRefusal> {
        let wt = self.open().map_err(|error| {
            refused(wire::ErrorCode::FailedPrecondition, format!("wt: {error}"))
        })?;
        let planned = match wt.plan(folder, name) {
            Ok(Some(planned)) => planned,
            Ok(None) => return Ok(None),
            Err(::wt::Error::Taken(why)) => return Err(PlanRefusal::Taken(why)),
            Err(error) => {
                return Err(refused(
                    wire::ErrorCode::FailedPrecondition,
                    format!("wt: {error}"),
                ));
            }
        };
        let base_branch = match from {
            StartFrom::Checkout => branch_start(folder).0,
            StartFrom::Branch(name) => Some(name.clone()),
            StartFrom::DefaultBranch | StartFrom::PullRequest(_) => None,
        };
        Ok(Some(Planned {
            workspace: Key {
                kind: Kind::Wt,
                id: canonical_beyond(&planned.path)
                    .to_string_lossy()
                    .into_owned(),
            },
            plan: Plan {
                repository: folder.to_string_lossy().into_owned(),
                name: planned.name,
                branch: planned.branch,
                from: from.clone(),
            },
            base_branch,
        }))
    }

    fn make(&self, workspace: &Key, plan: &Plan) -> Result<(), String> {
        let made = (|| {
            let wt = self.open()?;
            // Planned again, since anything may have changed since the
            // plan, and wt makes a tree only from a plan of its own.
            let planned = wt
                .plan(Path::new(&plan.repository), &plan.name)?
                .ok_or_else(|| {
                    ::wt::Error::Conflict("wt is no longer configured for the repository".into())
                })?;
            still_at(&planned, workspace)?;
            // wt starts a tree from the default branch, freshly fetched,
            // when it is told nothing.
            let repository = Path::new(&plan.repository);
            let from = match &plan.from {
                StartFrom::Checkout => branch_start(repository).1,
                StartFrom::DefaultBranch => None,
                from => Some(start_commit(repository, from).map_err(::wt::Error::Conflict)?),
            };
            let options = ::wt::NewTree {
                from,
                fetch: true,
                fresh_branch: true,
                owner: Some(self.owner.clone()),
            };
            set_up(&wt, &planned, options)
        })();
        made.map_err(|error: ::wt::Error| format!("making the wt tree: {error}"))
    }

    fn start(&self, workspace: &Key) -> Result<(), String> {
        let tree = self.tree(workspace)?;
        let ran = tree
            .run_hook(::wt::Hook::Start, ::wt::RunHook::default())
            .map_err(|error| error.to_string())?;
        ran.problem().map_or(Ok(()), Err)
    }

    fn delete(&self, workspace: &Key, discard: bool) -> Removal {
        let Ok(wt) = self.open() else {
            return Removal::Kept;
        };
        let tree = match wt.find(None, Path::new(&workspace.id)) {
            Ok(tree) if canonical(&tree.root) == workspace.id => tree,
            // Nothing of it is wt's: a make that never got as far.
            _ if !Path::new(&workspace.id).exists() => return Removal::Removed,
            _ => return Removal::Kept,
        };
        // Only a tree this host made is its to remove or disown. Another
        // profile's make of the same tree may have won, and the tree is
        // then the winner's: this host leaves it as it is.
        if tree.owner().as_deref() != Some(self.owner.as_str()) {
            return Removal::Kept;
        }
        match self.remove(&wt, &tree, discard) {
            Ok(()) => Removal::Removed,
            // Someone holds it, or it has work nobody agreed to lose: it
            // stays, nobody's.
            Err(::wt::Error::Held(why) | ::wt::Error::Conflict(why)) => {
                tracing::info!(id = %workspace.id, %why, "keeping a wt tree, disowned");
                if let Err(error) = tree.disown() {
                    tracing::warn!(id = %workspace.id, %error, "disowning a wt tree failed");
                }
                Removal::Kept
            }
            Err(error) => {
                tracing::warn!(id = %workspace.id, %error, "removing a wt tree failed");
                Removal::Kept
            }
        }
    }

    fn inspect(&self, workspace: &Key) -> Option<TidiedWorktree> {
        let tree = self.tree(workspace).ok()?;
        if tree.owner().as_deref() != Some(self.owner.as_str()) {
            return None;
        }
        inspect(Path::new(&workspace.id), true, self.set_up(workspace))
    }

    fn tidy(&self, workspace: &Key) -> Tidy {
        let (Ok(wt), Ok(tree)) = (self.open(), self.tree(workspace)) else {
            return Tidy::Kept;
        };
        // wt looks again for changes just before the tree goes, but takes
        // ignored files whatever they are.
        if self.inspect(workspace).is_none() {
            return Tidy::Kept;
        }
        match self.remove(&wt, &tree, false) {
            Ok(()) => Tidy::Gone,
            Err(error @ (::wt::Error::Held(_) | ::wt::Error::Conflict(_))) => {
                tracing::info!(id = %workspace.id, %error, "keeping a settled wt tree");
                Tidy::Kept
            }
            Err(error) => {
                tracing::warn!(id = %workspace.id, %error, "removing a settled wt tree failed");
                if broken(&tree.root) {
                    Tidy::Part
                } else {
                    Tidy::Kept
                }
            }
        }
    }

    fn set_up(&self, workspace: &Key) -> Option<SystemTime> {
        let tree = self.tree(workspace).ok()?;
        (tree.owner().as_deref() == Some(self.owner.as_str()))
            .then(|| marked_at(&tree.root, SET_UP))?
    }

    fn remake(&self, workspace: &Key, tidied: &TidiedWorktree) -> Result<(), String> {
        let repository = Path::new(&tidied.repository);
        restore_branch(repository, tidied)?;
        let made = (|| {
            let wt = self.open()?;
            // A removal cut short may have left wt's record of a tree that
            // is gone from the disk.
            for tree in wt.list()? {
                if canonical_beyond(&tree.root).to_string_lossy() == workspace.id {
                    wt.remove(&tree, ::wt::Remove::default())?;
                }
            }
            let name = Path::new(&workspace.id)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            let request = ::wt::PlanRequest {
                branch: Some(tidied.branch.clone()),
                ..::wt::PlanRequest::named(name)
            };
            let planned = wt.plan_new(repository, &request)?;
            still_at(&planned, workspace)?;
            // Its branch is here: nothing is fetched to check it out.
            let options = ::wt::NewTree {
                from: None,
                fetch: false,
                fresh_branch: false,
                owner: Some(self.owner.clone()),
            };
            set_up(&wt, &planned, options)
        })();
        made.map_err(|error: ::wt::Error| error.to_string())
    }

    fn owned(&self) -> Vec<Key> {
        let Ok(trees) = self.open().and_then(|wt| wt.list()) else {
            return Vec::new();
        };
        trees
            .into_iter()
            .filter(|tree| tree.owner().as_deref() == Some(self.owner.as_str()))
            .map(|tree| Key {
                kind: Kind::Wt,
                id: canonical(&tree.root),
            })
            .collect()
    }
}

impl Holder for WtBackend {
    fn resolve(&self, folder: &Path) -> Option<Resolved> {
        let tree = self.open().ok()?.find(None, folder).ok()?;
        Some(Resolved {
            workspace: Key {
                kind: Kind::Wt,
                id: canonical(&tree.root),
            },
            made_here: tree.owner().as_deref() == Some(self.owner.as_str()),
        })
    }

    fn try_claim(&self, workspace: &Key) -> Result<bool, String> {
        let tree = self.tree(workspace)?;
        match tree.try_hold().map_err(|error| error.to_string())? {
            Some(hold) => {
                self.holds
                    .lock()
                    .unwrap()
                    .insert(workspace.id.clone(), hold);
                Ok(true)
            }
            None => Ok(false),
        }
    }

    fn claim(&self, workspace: &Key) -> Result<(), String> {
        let tree = self.tree(workspace)?;
        let hold = tree.hold().map_err(|error| error.to_string())?;
        self.holds
            .lock()
            .unwrap()
            .insert(workspace.id.clone(), hold);
        Ok(())
    }

    fn release(&self, workspace: &Key) {
        self.holds.lock().unwrap().remove(&workspace.id);
    }

    fn stop_when_unheld(&self, workspace: &Key) -> Result<(), String> {
        let tree = self.tree(workspace)?;
        match tree
            .stop_when_unheld(::wt::RunHook::default())
            .map_err(|error| error.to_string())?
        {
            ::wt::Stopped::Ran(ran) => ran.problem().map_or(Ok(()), Err),
            ::wt::Stopped::Pinned | ::wt::Stopped::Gone => Ok(()),
        }
    }

    fn environment(&self, workspace: &Key) -> Result<Option<Environment>, String> {
        let env = self
            .tree(workspace)?
            .env()
            .map_err(|error| error.to_string())?;
        Ok(Some(Environment {
            vars: env.vars,
            path_prefix: env.path_prefix,
        }))
    }
}

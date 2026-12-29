//! The workspace lifecycle as one function of its state and an input.
//!
//! A workspace is where an agent runs: a plain folder, a git worktree this
//! host made, or the checkout a sandbox is for. [`Workspaces::step`] takes
//! what happened to a workspace's members (one was added, is about to launch,
//! was deleted) and what a job it asked for came back with, and says which
//! jobs to run: make a workspace, delete it, and when a member may launch.
//! Running the jobs is the driver's; nothing here reads a file, a clock or a
//! process.
//!
//! The rules it decides:
//!
//! - A member launches only in a workspace that exists and is not being
//!   deleted.
//! - Only workspaces this host made are made or deleted.
//! - A workspace this host made is deleted once, after its last member is,
//!   and with its changes discarded only when a member's delete gave consent
//!   while every other member was its descendant, since it last gained a
//!   member. The backend refuses a dirty one without consent and keeps it,
//!   clearing its owner, so it is no longer this host's.
//!
//! An entry lives while the workspace has a member or a job of the core's is
//! outstanding on it, so the answer to a job always finds the entry that
//! asked for it: the core never has two jobs of one kind outstanding on one
//! workspace, and the workspace names the job. See `docs/ARCHITECTURE.md` for
//! the principles every core follows.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

pub mod latest;
pub mod needs;
#[cfg(test)]
mod tests;

/// What a workspace is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Kind {
    /// A plain folder, a repository's own working tree or a worktree made by
    /// hand: never made or removed.
    Folder,
    /// A git worktree amux made.
    Git,
    /// The checkout a sandbox's machine is for: made once, before its first
    /// agent starts, and gone only with the machine.
    Checkout,
}

impl Kind {
    /// amux makes and removes workspaces of this kind.
    pub const fn makes(self) -> bool {
        !matches!(self, Kind::Folder)
    }
}

/// A workspace: its kind and id. For every local kind the id is the
/// workspace's root, a canonical path on its host.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Key {
    pub kind: Kind,
    pub id: String,
}

/// A member: an agent of this host, by its id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct MemberId(pub [u8; 16]);

/// How to make a new workspace, as the backend planned it without touching
/// the network. The core passes it to [`Output::Make`] as it came.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Plan {
    /// The repository the workspace is a checkout of.
    pub repository: String,
    /// The branch it checks out, new.
    pub branch: String,
    pub from: StartFrom,
}

/// Where a new workspace's branch starts.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StartFrom {
    /// What the creating folder has checked out.
    Checkout,
    /// The repository's default branch, freshly fetched.
    DefaultBranch,
    /// A branch, freshly fetched.
    Branch(String),
    /// A pull request, by number, freshly fetched.
    PullRequest(u32),
}

/// What a delete did.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Removal {
    /// The workspace is gone.
    Removed,
    /// The backend refused (it has changes and the delete did not discard
    /// them) and cleared its owner: it stays on disk, no longer this host's.
    Kept,
}

/// Everything that can happen to the workspaces, decoded by the driver.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Input {
    /// A member was created in a new workspace this host is to make by
    /// `plan`. Its row is written; it launches once the workspace is made.
    /// A workspace the core already holds is joined, not made: a plan never
    /// names a folder that is taken.
    Create {
        member: MemberId,
        workspace: Key,
        plan: Plan,
    },
    /// A member is in an existing workspace: created in its folder, or
    /// resolved from its folder as the daemon starts. `made_here` is what
    /// the workspace said on disk as it was resolved: this host made it. It
    /// counts for the workspace's first member; after that the core's own
    /// record stands.
    Added {
        member: MemberId,
        workspace: Key,
        made_here: bool,
    },
    /// The daemon is about to launch the member's process, to start or
    /// resume it, and waits for [`Output::Launch`] (or [`Output::NotMade`]).
    Launching { member: MemberId },
    /// A launch the member waited for was given up.
    GaveUp { member: MemberId },
    /// The member's row was deleted. `discard`: the delete agreed to lose
    /// the workspace's uncommitted changes. `descendants`: the workspace's
    /// other members that descend from it, which the family rule deletes
    /// after it.
    Removed {
        member: MemberId,
        discard: bool,
        descendants: Vec<MemberId>,
    },
    /// The daemon's start sweep found these workspaces saying on disk that
    /// this host made them; fed once every member has been added. Each
    /// without a member is deleted, keeping its changes.
    Swept { owned: Vec<Key> },
    /// [`Output::Make`] finished: the workspace exists, or could not be made.
    Made {
        workspace: Key,
        result: Result<(), String>,
    },
    /// [`Output::Delete`] finished.
    Deleted { workspace: Key, removal: Removal },
}

/// Everything the core wants done, in order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Output {
    /// Make the workspace by its plan; answered with [`Input::Made`] once it
    /// exists.
    Make { workspace: Key, plan: Plan },
    /// Remove the workspace: kept, and its owner cleared, if it has changes
    /// and `discard` is false. Answered with [`Input::Deleted`].
    Delete { workspace: Key, discard: bool },
    /// The member's process may start now.
    Launch { member: MemberId },
    /// The member cannot launch: its workspace could not be made, or was
    /// removed. The daemon ends its row as could-not-start with `detail`.
    NotMade { member: MemberId, detail: String },
    /// Whether the workspace is still being made changed.
    Publish { view: View },
}

/// A workspace as its members share it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct View {
    pub workspace: Key,
    /// This host made it, and may remove it.
    pub made_here: bool,
    /// It is being made.
    pub creating: bool,
}

/// One cheap invariant the core checks after a step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Check {
    /// A stable token, `workspace.<name>`, as the other cores' checks have.
    pub id: &'static str,
    /// The invariant, as the sentence it checks.
    pub sentence: &'static str,
}

/// A check that failed, and what it saw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Broken {
    pub check: Check,
    pub detail: String,
}

impl fmt::Display for Broken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.check.sentence, self.detail)
    }
}

pub const WAITING_FOR_NOTHING: Check = Check {
    id: "workspace.waiting_for_nothing",
    sentence: "a member waits to launch only while its workspace is being made or deleted",
};
pub const IDLE_ENTRY: Check = Check {
    id: "workspace.idle_entry",
    sentence: "a workspace without members is kept only while a job of the core's is outstanding on it",
};
pub const MEMBER_INDEX: Check = Check {
    id: "workspace.member_index",
    sentence: "each member is in exactly the workspace the index names",
};

/// Every check [`Workspaces::check_invariants`] makes.
pub const CHECKS: &[Check] = &[WAITING_FOR_NOTHING, IDLE_ENTRY, MEMBER_INDEX];

/// Where the workspace is in being made and removed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
enum Phase {
    /// Its make is outstanding.
    Creating,
    /// It exists.
    Ready,
    /// Its delete is outstanding.
    Deleting,
    /// Nothing of it exists that the core knows of: its make failed, or it
    /// was removed.
    Absent,
}

/// One workspace: only what amux itself decides.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
struct Workspace {
    made_here: bool,
    phase: Phase,
    /// Each member, and whether it waits to launch.
    members: BTreeMap<MemberId, bool>,
    /// A member's delete agreed to discard changes, when every other member
    /// then was its descendant, since the workspace last gained a member.
    consent: bool,
}

impl Workspace {
    fn new(made_here: bool, phase: Phase) -> Self {
        Self {
            made_here,
            phase,
            members: BTreeMap::new(),
            consent: false,
        }
    }

    /// A new member: consent given before it does not cover its changes.
    fn join(&mut self, member: MemberId) {
        self.members.insert(member, false);
        self.consent = false;
    }

    /// Every member waiting to launch is told it cannot.
    fn not_made(&mut self, detail: &str, out: &mut Vec<Output>) {
        for (member, waiting) in &mut self.members {
            if std::mem::take(waiting) {
                out.push(Output::NotMade {
                    member: *member,
                    detail: detail.to_owned(),
                });
            }
        }
    }
}

/// Every workspace this host's agents are in, and those it still has a job
/// outstanding on.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Workspaces {
    workspaces: BTreeMap<Key, Workspace>,
    /// Which workspace each member is in.
    members: BTreeMap<MemberId, Key>,
}

impl Workspaces {
    /// The core a daemon starts with: it learns its members as each is
    /// resolved ([`Input::Added`]), then sweeps ([`Input::Swept`]). Nothing
    /// carries over from before a restart.
    pub fn new() -> Self {
        Self::default()
    }

    /// One input in, outputs appended. The daemon core composing this one
    /// checks [`Workspaces::check_invariants`] at the end of its own step.
    pub fn step(&mut self, input: Input, out: &mut Vec<Output>) {
        let touched = self.touched_by(&input);
        let before: Vec<Option<View>> = touched.iter().map(|key| self.view(key)).collect();
        self.take(input, out);
        for key in &touched {
            self.settle(key, out);
        }
        for (key, before) in touched.iter().zip(before) {
            let after = self.view(key);
            if after != before
                && let Some(view) = after
                && !self.workspaces[key].members.is_empty()
            {
                out.push(Output::Publish { view });
            }
        }
    }

    /// The workspace as its members share it, while the core holds it.
    pub fn view(&self, key: &Key) -> Option<View> {
        let workspace = self.workspaces.get(key)?;
        Some(View {
            workspace: key.clone(),
            made_here: workspace.made_here,
            creating: workspace.phase == Phase::Creating,
        })
    }

    /// The member's workspace.
    pub fn view_of(&self, member: MemberId) -> Option<View> {
        self.view(self.members.get(&member)?)
    }

    /// The workspace the member is in.
    pub fn workspace_of(&self, member: MemberId) -> Option<&Key> {
        self.members.get(&member)
    }

    /// The workspace's members, in id order.
    pub fn members(&self, key: &Key) -> Vec<MemberId> {
        self.workspaces
            .get(key)
            .map(|workspace| workspace.members.keys().copied().collect())
            .unwrap_or_default()
    }

    /// The workspaces the core holds, in key order.
    pub fn keys(&self) -> impl Iterator<Item = &Key> {
        self.workspaces.keys()
    }

    /// The cheap predicates checked after every step, each a [`Check`].
    pub fn check_invariants(&self) -> Result<(), Broken> {
        let broken = |check, key: &Key, workspace: &Workspace| Broken {
            check,
            detail: format!("{key:?}: {workspace:?}"),
        };
        for (key, workspace) in &self.workspaces {
            let under_way = matches!(workspace.phase, Phase::Creating | Phase::Deleting);
            if !under_way && workspace.members.values().any(|waiting| *waiting) {
                return Err(broken(WAITING_FOR_NOTHING, key, workspace));
            }
            if !under_way && workspace.members.is_empty() {
                return Err(broken(IDLE_ENTRY, key, workspace));
            }
            for member in workspace.members.keys() {
                if self.members.get(member) != Some(key) {
                    return Err(broken(MEMBER_INDEX, key, workspace));
                }
            }
        }
        for (member, key) in &self.members {
            if !self
                .workspaces
                .get(key)
                .is_some_and(|workspace| workspace.members.contains_key(member))
            {
                return Err(Broken {
                    check: MEMBER_INDEX,
                    detail: format!("{member:?} is indexed in {key:?}, which does not hold it"),
                });
            }
        }
        Ok(())
    }

    // --- inputs ----------------------------------------------------------

    /// The workspaces an input may change.
    fn touched_by(&self, input: &Input) -> Vec<Key> {
        let mut keys = Vec::new();
        match input {
            Input::Create {
                member, workspace, ..
            }
            | Input::Added {
                member, workspace, ..
            } => {
                keys.push(workspace.clone());
                if let Some(old) = self.members.get(member)
                    && old != workspace
                {
                    keys.push(old.clone());
                }
            }
            Input::Launching { member }
            | Input::GaveUp { member }
            | Input::Removed { member, .. } => keys.extend(self.members.get(member).cloned()),
            Input::Swept { owned } => keys.extend(owned.iter().cloned()),
            Input::Made { workspace, .. } | Input::Deleted { workspace, .. } => {
                keys.push(workspace.clone())
            }
        }
        keys
    }

    fn take(&mut self, input: Input, out: &mut Vec<Output>) {
        match input {
            Input::Create {
                member,
                workspace,
                plan,
            } => {
                self.detach(member, &workspace);
                let entry = self
                    .workspaces
                    .entry(workspace.clone())
                    .or_insert_with(|| Workspace::new(false, Phase::Absent));
                if entry.phase == Phase::Absent && workspace.kind.makes() {
                    entry.phase = Phase::Creating;
                    entry.made_here = true;
                    out.push(Output::Make {
                        workspace: workspace.clone(),
                        plan,
                    });
                } else if entry.phase == Phase::Absent {
                    // A folder is never made: it is there.
                    entry.phase = Phase::Ready;
                }
                entry.join(member);
                self.members.insert(member, workspace);
            }
            Input::Added {
                member,
                workspace,
                made_here,
            } => {
                self.detach(member, &workspace);
                let made_here = made_here && workspace.kind.makes();
                let entry = self
                    .workspaces
                    .entry(workspace.clone())
                    .or_insert_with(|| Workspace::new(made_here, Phase::Ready));
                // A workspace resolved from its folder exists, whatever the
                // core last knew of it.
                if entry.phase == Phase::Absent {
                    entry.phase = Phase::Ready;
                    entry.made_here = made_here;
                }
                entry.join(member);
                self.members.insert(member, workspace);
            }
            Input::Launching { member } => {
                let Some(workspace) = self.workspace_mut(member) else {
                    return;
                };
                if workspace.phase == Phase::Absent {
                    out.push(Output::NotMade {
                        member,
                        detail: "its workspace no longer exists".to_owned(),
                    });
                } else {
                    workspace.members.insert(member, true);
                }
            }
            Input::GaveUp { member } => {
                if let Some(workspace) = self.workspace_mut(member) {
                    workspace.members.insert(member, false);
                }
            }
            Input::Removed {
                member,
                discard,
                descendants,
            } => {
                let Some(key) = self.members.remove(&member) else {
                    return;
                };
                let workspace = self.workspaces.get_mut(&key).expect("an indexed workspace");
                workspace.members.remove(&member);
                // A delete agrees to lose its own changes and those of the
                // descendants that follow it, and no other member's: the
                // clients warn of the loss only when everyone else in the
                // workspace goes with it.
                let covers = workspace
                    .members
                    .keys()
                    .all(|other| descendants.contains(other));
                workspace.consent |= discard && covers;
            }
            Input::Swept { owned } => {
                for key in owned {
                    if key.kind.makes() && !self.workspaces.contains_key(&key) {
                        self.workspaces
                            .insert(key, Workspace::new(true, Phase::Ready));
                    }
                }
            }
            Input::Made { workspace, result } => {
                let Some(entry) = self.workspaces.get_mut(&workspace) else {
                    return;
                };
                if entry.phase != Phase::Creating {
                    return;
                }
                match result {
                    Ok(()) => entry.phase = Phase::Ready,
                    // What is left of it is still this host's to remove
                    // with its last member.
                    Err(detail) => {
                        entry.phase = Phase::Absent;
                        entry.not_made(&detail, out);
                    }
                }
            }
            Input::Deleted { workspace, removal } => {
                let Some(entry) = self.workspaces.get_mut(&workspace) else {
                    return;
                };
                if entry.phase != Phase::Deleting {
                    return;
                }
                // Removed or kept, it is no longer this host's: a kept one
                // had its owner cleared, so a member that joined meanwhile
                // finds it as one made by hand.
                entry.made_here = false;
                entry.consent = false;
                match removal {
                    Removal::Removed => {
                        entry.phase = Phase::Absent;
                        entry.not_made("its workspace was removed", out);
                    }
                    Removal::Kept => entry.phase = Phase::Ready,
                }
            }
        }
    }

    /// Takes a member out of a workspace it is leaving for `to`, as a delete
    /// that keeps changes would.
    fn detach(&mut self, member: MemberId, to: &Key) {
        if let Some(old) = self.members.get(&member)
            && old != to
        {
            let old = self.members.remove(&member).expect("just read");
            if let Some(workspace) = self.workspaces.get_mut(&old) {
                workspace.members.remove(&member);
            }
        }
    }

    fn workspace_mut(&mut self, member: MemberId) -> Option<&mut Workspace> {
        let key = self.members.get(&member)?;
        self.workspaces.get_mut(key)
    }

    // --- decisions -------------------------------------------------------

    /// Everything the workspace's state now calls for.
    fn settle(&mut self, key: &Key, out: &mut Vec<Output>) {
        let Some(workspace) = self.workspaces.get_mut(key) else {
            return;
        };
        if workspace.phase == Phase::Ready {
            for (member, waiting) in &mut workspace.members {
                if std::mem::take(waiting) {
                    out.push(Output::Launch { member: *member });
                }
            }
        }
        if !workspace.members.is_empty()
            || matches!(workspace.phase, Phase::Creating | Phase::Deleting)
        {
            return;
        }
        if workspace.made_here {
            workspace.phase = Phase::Deleting;
            out.push(Output::Delete {
                workspace: key.clone(),
                discard: workspace.consent,
            });
        } else {
            self.workspaces.remove(key);
        }
    }
}

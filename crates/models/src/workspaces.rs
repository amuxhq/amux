//! One git worktree this host makes, and the agents in it: when they may
//! launch there, when it is removed, and whose changes go with it.
//!
//! The core is the real `workspace_core::Workspaces`, held between steps as
//! its value. The first agent is created in the new worktree, any later one
//! in the worktree as it is; the second is the first's child, so it follows
//! the first's delete, and a third is nobody's. Agents are launched, end and
//! are deleted, with or without consent to discard the worktree's changes.
//! The worktree is edited and committed clean, a make fails, and the daemon
//! restarts. A removal is refused, keeping the worktree and clearing its
//! owner, when it is dirty and the delete does not discard, and its answer
//! reaches the core after it ran, so an agent may join between. A restart
//! keeps the agents' processes and loses the calls outstanding: the new
//! daemon adds every agent from its folder, then sweeps what it owns.

use workspace_core::{Input, Key, Kind, MemberId, Output, Plan, Removal, StartFrom, Workspaces};

use crate::{Machine, Property};

const TREE: &str = "/trees/fix";

/// The worktree's lifecycle, within its bounds.
#[derive(Clone, Debug)]
pub struct WorkspaceLifecycle {
    /// Agents created in the worktree, all told.
    pub agents: u8,
    /// Launches of an agent after its first, all told.
    pub launches: u8,
    pub restarts: u8,
    /// Makes that fail, all told.
    pub failures: u8,
    /// Times the worktree is left dirty or committed clean again, all told.
    pub edits: u8,
}

impl WorkspaceLifecycle {
    /// The bounds `just test` explores exhaustively.
    pub const fn ci() -> Self {
        Self {
            agents: 3,
            launches: 2,
            restarts: 2,
            failures: 1,
            edits: 2,
        }
    }

    fn key(&self) -> Key {
        Key {
            kind: Kind::Git,
            id: TREE.to_owned(),
        }
    }
}

fn member(index: u8) -> MemberId {
    MemberId([index + 1; 16])
}

/// Whether `index` descends from `ancestor`: the second agent is the
/// first's child.
fn descends(index: u8, ancestor: u8) -> bool {
    index == 1 && ancestor == 0
}

/// What the model does or lets happen.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    /// The next agent is created in the worktree and launched.
    Create,
    /// An agent without a process is resumed.
    Launch(u8),
    /// An agent's process ends, or a launch it waits for is given up.
    End(u8),
    /// An agent's row is deleted, its process gone.
    Delete {
        agent: u8,
        discard: bool,
    },
    /// The worktree is left dirty, or committed clean.
    Edit,
    MakeEnds {
        ok: bool,
    },
    /// The backend runs a removal.
    DeleteRuns,
    /// The removal's answer reaches the core.
    DeleteAnswered,
    Restart,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Agent {
    Unborn,
    Idle,
    Launching,
    Running,
    Gone,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct State {
    core: Workspaces,
    /// The worktree is on disk.
    exists: bool,
    /// It says this host made it.
    ours: bool,
    dirty: bool,
    making: bool,
    /// The removal asked for, and whether it discards.
    deleting: Option<bool>,
    /// What the removal did, not yet told.
    deleted: Option<Removal>,
    agents: Vec<Agent>,
    /// Consent an agent's delete gave that still covers everyone there.
    consent: bool,
    created: u8,
    launches: u8,
    restarts: u8,
    failures: u8,
    edits: u8,
    seen: Seen,
}

/// What some step did, for the properties.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
struct Seen {
    broken: Option<String>,
    launched: bool,
    launched_absent: bool,
    removed_with_member: bool,
    removed_not_ours: bool,
    lost_changes: bool,
    dirty_kept: bool,
    discarded: bool,
    joined_removed: bool,
}

impl State {
    fn live(&self) -> usize {
        self.agents
            .iter()
            .filter(|agent| !matches!(agent, Agent::Unborn | Agent::Gone))
            .count()
    }
}

impl WorkspaceLifecycle {
    fn feed(&self, state: &mut State, input: Input) {
        let mut out = Vec::new();
        state.core.step(input, &mut out);
        if let Err(broken) = state.core.check_invariants() {
            state.seen.broken = Some(broken.to_string());
        }
        for output in out {
            match output {
                Output::Make { .. } => state.making = true,
                Output::Delete { discard, .. } => {
                    state.seen.removed_with_member |= state.live() > 0;
                    state.seen.lost_changes |= discard && !state.consent;
                    state.deleting = Some(discard);
                }
                Output::Launch { member } => {
                    let agent = &mut state.agents[usize::from(member.0[0] - 1)];
                    if *agent != Agent::Launching {
                        state.seen.broken = Some(format!("a launch of {agent:?}"));
                    }
                    *agent = Agent::Running;
                    state.seen.launched = true;
                    state.seen.launched_absent |= !state.exists;
                }
                Output::NotMade { member, .. } => {
                    let agent = &mut state.agents[usize::from(member.0[0] - 1)];
                    *agent = Agent::Idle;
                    state.seen.joined_removed |= !state.exists && state.created > 1;
                }
                Output::Publish { .. } => {}
            }
        }
    }

    fn launch(&self, state: &mut State, index: u8) {
        state.agents[usize::from(index)] = Agent::Launching;
        let member = member(index);
        self.feed(state, Input::Launching { member });
    }

    fn create(&self, state: &mut State) {
        let index = state.created;
        state.created += 1;
        state.consent = false;
        state.agents[usize::from(index)] = Agent::Idle;
        let (member, workspace) = (member(index), self.key());
        let input = match index {
            0 => Input::Create {
                member,
                workspace,
                plan: Plan {
                    repository: "/source/repo".to_owned(),
                    branch: "fix".to_owned(),
                    from: StartFrom::Checkout,
                },
            },
            _ => Input::Added {
                member,
                workspace,
                made_here: state.ours,
            },
        };
        self.feed(state, input);
        self.launch(state, index);
    }

    fn restart(&self, state: &mut State) {
        state.restarts += 1;
        state.consent = false;
        state.deleting = None;
        state.deleted = None;
        if std::mem::take(&mut state.making) {
            // Half made, and marked this host's.
            state.exists = true;
            state.ours = true;
        }
        for agent in &mut state.agents {
            if *agent == Agent::Launching {
                *agent = Agent::Idle;
            }
        }
        state.core = Workspaces::new();
        // A folder that is gone is a plain folder's workspace at its path.
        let workspace = match state.exists {
            true => self.key(),
            false => Key {
                kind: Kind::Folder,
                id: TREE.to_owned(),
            },
        };
        for index in 0..self.agents {
            if !matches!(
                state.agents[usize::from(index)],
                Agent::Unborn | Agent::Gone
            ) {
                let added = Input::Added {
                    member: member(index),
                    workspace: workspace.clone(),
                    made_here: state.ours,
                };
                self.feed(state, added);
            }
        }
        let owned = match state.exists && state.ours {
            true => vec![self.key()],
            false => Vec::new(),
        };
        self.feed(state, Input::Swept { owned });
    }
}

impl Machine for WorkspaceLifecycle {
    type State = State;
    type Action = Action;

    fn init(&self) -> State {
        State {
            core: Workspaces::new(),
            exists: false,
            ours: false,
            dirty: false,
            making: false,
            deleting: None,
            deleted: None,
            agents: vec![Agent::Unborn; usize::from(self.agents)],
            consent: false,
            created: 0,
            launches: 0,
            restarts: 0,
            failures: 0,
            edits: 0,
            seen: Seen::default(),
        }
    }

    fn actions(&self, s: &State, out: &mut Vec<Action>) {
        if s.created < self.agents && (s.created == 0 || s.exists) {
            out.push(Action::Create);
        }
        // A stop or a delete while the worktree is being made waits in the
        // agent's lane until making ends.
        if !s.making {
            for (index, agent) in (0..self.agents).zip(&s.agents) {
                match agent {
                    // A launch where there is no folder fails before it asks.
                    Agent::Idle if s.exists && s.launches < self.launches => {
                        out.push(Action::Launch(index))
                    }
                    Agent::Launching | Agent::Running => out.push(Action::End(index)),
                    _ => {}
                }
                if *agent == Agent::Idle {
                    for discard in [false, true] {
                        let agent = index;
                        out.push(Action::Delete { agent, discard });
                    }
                }
            }
        }
        if s.exists && s.edits < self.edits {
            out.push(Action::Edit);
        }
        if s.making {
            out.push(Action::MakeEnds { ok: true });
            if s.failures < self.failures {
                out.push(Action::MakeEnds { ok: false });
            }
        }
        if s.deleting.is_some() {
            out.push(Action::DeleteRuns);
        }
        if s.deleted.is_some() {
            out.push(Action::DeleteAnswered);
        }
        if s.restarts < self.restarts {
            out.push(Action::Restart);
        }
    }

    fn next(&self, state: &State, action: &Action) -> Option<State> {
        let mut state = state.clone();
        match *action {
            Action::Create => self.create(&mut state),
            Action::Launch(index) => {
                state.launches += 1;
                self.launch(&mut state, index);
            }
            Action::End(index) => {
                state.agents[usize::from(index)] = Agent::Idle;
                let member = member(index);
                self.feed(&mut state, Input::GaveUp { member });
            }
            Action::Delete { agent, discard } => {
                state.agents[usize::from(agent)] = Agent::Gone;
                let left: Vec<u8> = (0..self.agents)
                    .filter(|other| {
                        !matches!(
                            state.agents[usize::from(*other)],
                            Agent::Unborn | Agent::Gone
                        )
                    })
                    .collect();
                let covers = left.iter().all(|other| descends(*other, agent));
                state.consent |= discard && covers;
                let descendants = left.into_iter().filter(|other| descends(*other, agent));
                let removed = Input::Removed {
                    member: member(agent),
                    discard,
                    descendants: descendants.map(member).collect(),
                };
                self.feed(&mut state, removed);
            }
            Action::Edit => {
                state.edits += 1;
                state.dirty = !state.dirty;
            }
            Action::MakeEnds { ok } => {
                state.making = false;
                state.exists = ok;
                state.ours = ok;
                state.failures += u8::from(!ok);
                let made = Input::Made {
                    workspace: self.key(),
                    result: if ok { Ok(()) } else { Err("no".to_owned()) },
                };
                self.feed(&mut state, made);
            }
            Action::DeleteRuns => {
                let discard = state.deleting.take()?;
                state.deleted = Some(if !state.exists {
                    Removal::Removed
                } else if state.dirty && !discard {
                    state.ours = false;
                    state.seen.dirty_kept = true;
                    Removal::Kept
                } else {
                    state.seen.removed_not_ours |= !state.ours;
                    state.seen.discarded |= state.dirty;
                    state.exists = false;
                    state.ours = false;
                    state.dirty = false;
                    Removal::Removed
                });
            }
            Action::DeleteAnswered => {
                let deleted = Input::Deleted {
                    workspace: self.key(),
                    removal: state.deleted.take()?,
                };
                self.feed(&mut state, deleted);
            }
            Action::Restart => self.restart(&mut state),
        }
        Some(state)
    }

    fn properties(&self) -> Vec<Property<Self>> {
        vec![
            Property::always(
                "the workspace core's own checks hold after every step",
                |_, s: &State| s.seen.broken.is_none(),
            ),
            Property::always(
                "an agent launches only in a worktree that is there",
                |_, s: &State| !s.seen.launched_absent,
            ),
            Property::always(
                "a worktree is removed only once nobody is in it, and only one this host made",
                |_, s: &State| !s.seen.removed_with_member && !s.seen.removed_not_ours,
            ),
            Property::always(
                "changes are discarded only when a delete agreed to it for everyone then there",
                |_, s: &State| !s.seen.lost_changes,
            ),
            Property::eventually(
                "a worktree this host made that nobody is in is gone",
                |_, s: &State| {
                    let under_way = s.making || s.deleting.is_some() || s.deleted.is_some();
                    !under_way && (s.live() > 0 || !(s.exists && s.ours))
                },
            ),
            Property::sometimes("an agent launches", |_, s: &State| s.seen.launched),
            Property::sometimes(
                "a dirty worktree is left on disk by a delete without consent",
                |_, s: &State| s.seen.dirty_kept,
            ),
            Property::sometimes(
                "a dirty worktree goes with a delete that agreed to it",
                |_, s: &State| s.seen.discarded,
            ),
            Property::sometimes(
                "an agent that joins as the worktree is removed is told it cannot launch",
                |_, s: &State| s.seen.joined_removed,
            ),
        ]
    }
}

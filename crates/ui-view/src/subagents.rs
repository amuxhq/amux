//! The calls that open agents, and how they fold. A call that starts or
//! continues an agent (a provider subagent, or a child amux's spawn made)
//! names the agent, and its row opens that agent's chat. How the agent
//! stands (running, waiting on the person, done) is read from its fleet
//! row, which every client holds, never from the call: a call can return
//! while its subagent runs on, and the provider's own progress on the call
//! says nothing of an ask the subagent is waiting on.
//!
//! The calls that opened more than one agent in one turn fold into one
//! row, "3 subagents", with their combined state; opening it shows each
//! call's own row. Like a run of tool steps, the group is an attribute on
//! its members, decided here so every client draws the same: it draws at
//! its first call, and a client holds it open by any of its calls, in the
//! same set that holds open runs, which [`crate::run::keep_open_runs`] moves to
//! the group's newest call as calls join it.
//!
//! A turn here is the one each item names, so a turn the provider began on
//! its own, or that an agent's message or a background task's notice
//! opened, groups its own calls and no other turn's. A call between turns
//! (none names one) is in no group.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

#[cfg(feature = "schema")]
use schemars::JsonSchema;
use serde::Serialize;
use ui_state::{
    AgentKey, Attention, FleetState, Held, Key, PhaseView, SessionState, Transcript, agent_key,
    attention, exit_cause, shown_name,
};
use wire::{Agent, Kind};

use crate::fleet::ExitCause;
use crate::rows::CallPhase;
use crate::status::Tone;

/// Where an agent a call opened stands, as the call's row says it.
///
/// Computed once in Rust so TUI, Apple, and Android share one canonical
/// mapping and precedence order instead of duplicating it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum AgentStanding {
    Running,
    NeedsYou,
    /// Live and waiting for its parent, as an amux child between turns.
    Idle,
    #[default]
    Done,
    Stopped,
    Failed,
}

impl AgentStanding {
    pub fn of_phase(phase: &PhaseView) -> Self {
        match phase {
            PhaseView::Starting | PhaseView::Working => Self::Running,
            PhaseView::NeedsYou => Self::NeedsYou,
            PhaseView::Idle => Self::Idle,
            PhaseView::Exited { cause } => match cause {
                ExitCause::Finished => Self::Done,
                ExitCause::Ended => Self::Stopped,
                ExitCause::Failed(_) => Self::Failed,
            },
        }
    }

    pub fn of_call(call: CallPhase) -> Self {
        match call {
            CallPhase::Pending | CallPhase::Running => Self::Running,
            CallPhase::Asking => Self::NeedsYou,
            CallPhase::Succeeded => Self::Done,
            CallPhase::Failed => Self::Failed,
            CallPhase::Cancelled | CallPhase::Denied => Self::Stopped,
        }
    }

    pub fn of(opened: Option<&OpenedAgent>, call: CallPhase) -> Self {
        opened.map_or_else(|| Self::of_call(call), |o| o.standing)
    }

    pub fn tone(self) -> Tone {
        match self {
            Self::NeedsYou => Tone::Attention,
            Self::Failed => Tone::Error,
            Self::Running => Tone::Muted,
            Self::Idle | Self::Done | Self::Stopped => Tone::Quiet,
        }
    }

    pub fn is_live(self) -> bool {
        self == Self::Running
    }
}

/// One non-zero standing bucket inside a [`SubagentGroupSummary`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct StandingCount {
    pub standing: AgentStanding,
    pub count: u32,
}

/// Canonical display breakdown and overall standing of a subagent group.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct SubagentGroupSummary {
    pub total: u32,
    /// Non-zero counts in canonical action order:
    /// Running, NeedsYou, Idle, Done, Stopped, Failed.
    pub parts: Vec<StandingCount>,
    /// Overall standing precedence:
    /// NeedsYou > Running > Failed > Stopped (when finished == 0) > Done.
    pub standing: AgentStanding,
}

/// The calls in one turn that opened more than one agent, stated on each
/// of them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct SubagentGroup {
    /// The group's oldest held call, where its one row draws, folded or
    /// open. It moves as the window's low edge does, so it names no group:
    /// hold an open group by any of its calls (see [`toggle_group`]).
    pub first: Key,
    /// Each agent its calls opened, once, in the order first opened: what
    /// [`group_state`] sums.
    pub agents: Vec<Vec<u8>>,
    /// The reader opened it, so each call shows its own row. Always open
    /// for a view that folds nothing, or hides only tool steps: these calls
    /// are not steps.
    pub open: bool,
}

/// The agent a call opens, as its fleet row has it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct OpenedAgent {
    /// The chat a client opens from the row.
    pub agent: AgentKey,
    /// What a person reads it as: its title, else its name.
    pub name: String,
    pub kind: Kind,
    /// Where it stands: working, waiting on the person, idle, or how it
    /// ended.
    pub phase: PhaseView,
    /// Canonical standing derived from `phase`.
    pub standing: AgentStanding,
}

/// What the agents of a group come to, by where each stands: "2 running ·
/// 1 waiting on you".
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct GroupState {
    /// How many agents the group opened.
    pub agents: u32,
    /// Starting or working.
    pub running: u32,
    pub needs_you: u32,
    /// Live and waiting for its parent, as an amux child between turns.
    pub idle: u32,
    pub finished: u32,
    /// Stopped, or ended some way that is not failure.
    pub ended: u32,
    pub failed: u32,
    /// Not in this client's fleet: not listed yet, or deleted.
    pub unknown: u32,
    /// Pre-computed canonical breakdown and overall standing.
    pub summary: SubagentGroupSummary,
}

impl GroupState {
    /// Recomputes [`SubagentGroupSummary`] from the raw counters.
    pub fn summarize(&self) -> SubagentGroupSummary {
        let mut parts = Vec::with_capacity(6);
        for (count, standing) in [
            (self.running, AgentStanding::Running),
            (self.needs_you, AgentStanding::NeedsYou),
            (self.idle, AgentStanding::Idle),
            (self.finished, AgentStanding::Done),
            (self.ended, AgentStanding::Stopped),
            (self.failed, AgentStanding::Failed),
        ] {
            if count > 0 {
                parts.push(StandingCount { standing, count });
            }
        }
        let standing = if self.needs_you > 0 {
            AgentStanding::NeedsYou
        } else if self.running > 0 {
            AgentStanding::Running
        } else if self.failed > 0 {
            AgentStanding::Failed
        } else if self.finished == 0 && self.ended > 0 {
            AgentStanding::Stopped
        } else {
            AgentStanding::Done
        };
        SubagentGroupSummary {
            total: self.agents,
            parts,
            standing,
        }
    }
}

/// The agents a chat's held rows open, with each group's combined state:
/// what a client that keeps rows apart from the fleet redraws when the
/// fleet moves, since no row changes then.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct ChatAgents {
    /// Each agent a held row opens and the fleet holds, once, oldest call
    /// first.
    pub agents: Vec<OpenedAgent>,
    /// Each group the held rows make, by its first call.
    pub groups: Vec<GroupView>,
    /// The agents of `agents` still at work or waiting on the person, by
    /// where each stands. While the agent waits on its subagents and one of
    /// them waits on the person, the activity line says this in the group
    /// row's words ("3 subagents · 2 running · 1 waiting on you") rather
    /// than that they all work: only the fleet knows of a subagent's ask.
    pub live: GroupState,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct GroupView {
    pub first: Key,
    pub state: GroupState,
}

/// The agent `agent_id` as the fleet has it; None when the fleet does not
/// hold it, and then the call's own state is all a client can say.
pub fn opened_agent(fleet: &FleetState, agent_id: &[u8]) -> Option<OpenedAgent> {
    let agent = fleet.find(agent_id)?;
    let phase = phase_of(fleet, agent);
    let standing = AgentStanding::of_phase(&phase);
    Some(OpenedAgent {
        agent: agent_key(agent),
        name: shown_name(agent).to_owned(),
        kind: agent.kind(),
        phase,
        standing,
    })
}

/// An agent's phase from its fleet row alone.
fn phase_of(fleet: &FleetState, agent: &Agent) -> PhaseView {
    match attention(agent) {
        Attention::Exited => PhaseView::Exited {
            cause: exit_cause(fleet.host(&agent.host_id), agent),
        },
        Attention::Idle => PhaseView::Idle,
        Attention::Starting => PhaseView::Starting,
        Attention::Working => PhaseView::Working,
        Attention::NeedsYou => PhaseView::NeedsYou,
    }
}

/// What `agents` come to, each by its fleet row.
pub fn group_state(fleet: &FleetState, agents: &[Vec<u8>]) -> GroupState {
    let mut state = GroupState {
        agents: agents.len() as u32,
        ..GroupState::default()
    };
    for agent in agents {
        let count = match opened_agent(fleet, agent).map(|opened| opened.phase) {
            None => &mut state.unknown,
            Some(PhaseView::Starting | PhaseView::Working) => &mut state.running,
            Some(PhaseView::NeedsYou) => &mut state.needs_you,
            Some(PhaseView::Idle) => &mut state.idle,
            Some(PhaseView::Exited { cause }) => match cause {
                ExitCause::Finished => &mut state.finished,
                ExitCause::Ended => &mut state.ended,
                ExitCause::Failed(_) => &mut state.failed,
            },
        };
        *count += 1;
    }
    state.summary = state.summarize();
    state
}

/// Every agent the held rows open and every group they make, with what the
/// fleet says of each.
pub fn chat_agents(state: &SessionState, fleet: &FleetState) -> ChatAgents {
    let transcript = state.transcript();
    let mut seen = BTreeSet::new();
    let mut agents = Vec::new();
    let mut turns: BTreeMap<u64, Vec<(Key, Vec<u8>)>> = BTreeMap::new();
    for held in transcript.iter() {
        let Some(agent) = ui_state::opens(&held.body) else {
            continue;
        };
        if held.item.turn != 0 {
            turns
                .entry(held.item.turn)
                .or_default()
                .push((held.item.key.clone(), agent.to_vec()));
        }
        if seen.insert(agent.to_vec())
            && let Some(opened) = opened_agent(fleet, agent)
        {
            agents.push(opened);
        }
    }
    let groups = turns
        .values()
        .filter_map(|calls| {
            let opened = distinct(calls.iter().map(|(_, agent)| agent));
            (opened.len() > 1).then(|| GroupView {
                first: calls[0].0.clone(),
                state: group_state(fleet, &opened),
            })
        })
        .collect();
    let opened: Vec<&[u8]> = agents
        .iter()
        .map(|opened| opened.agent.agent.as_slice())
        .collect();
    ChatAgents {
        live: live_state(fleet, opened),
        agents,
        groups,
    }
}

/// Each agent the held rows open, once, oldest call first: what
/// [`live_state`] sums for a client that holds the session apart from the
/// fleet, as home does.
pub(crate) fn opened_agents(state: &SessionState) -> Vec<Vec<u8>> {
    let mut seen = HashSet::new();
    state
        .transcript()
        .iter()
        .filter_map(|held| ui_state::opens(&held.body))
        .filter(|agent| seen.insert(*agent))
        .map(<[u8]>::to_vec)
        .collect()
}

/// How those of `opened` still at work or waiting on the person stand, by
/// their fleet rows: [`ChatAgents::live`], and what home says of a parent
/// that waits on them, so the two agree. An agent the fleet does not hold
/// is left out.
pub(crate) fn live_state<'a>(
    fleet: &FleetState,
    opened: impl IntoIterator<Item = &'a [u8]>,
) -> GroupState {
    let live: Vec<Vec<u8>> = opened
        .into_iter()
        .filter(|agent| {
            opened_agent(fleet, agent).is_some_and(|opened| {
                matches!(
                    opened.phase,
                    PhaseView::Starting | PhaseView::Working | PhaseView::NeedsYou
                )
            })
        })
        .map(<[u8]>::to_vec)
        .collect();
    group_state(fleet, &live)
}

/// Each agent once, in the order first met.
fn distinct<'a>(agents: impl Iterator<Item = &'a Vec<u8>>) -> Vec<Vec<u8>> {
    let mut seen = HashSet::new();
    agents
        .filter(|agent| seen.insert(agent.as_slice()))
        .cloned()
        .collect()
}

/// A call that opens an agent: its key and agent.
type Call = (Key, Vec<u8>);

/// The held calls of the turn `turn` that open an agent, oldest first; none
/// for the calls between turns, which group with nothing.
fn calls(transcript: &Transcript, turn: u64) -> Vec<Call> {
    if turn == 0 {
        return Vec::new();
    }
    // A finished turn's record says exactly which orders its work takes;
    // a running turn's starts where its record says and is the newest
    // held. Bounded so, a read that meets many turns walks each turn's
    // items once, not every later turn's with them.
    let span = transcript.turn(turn).map_or(0..=u64::MAX, |held| {
        let last = if held.finished() {
            held.record.last_order
        } else {
            u64::MAX
        };
        held.record.first_order..=last
    });
    transcript
        .range(span)
        .filter(|held| held.item.turn == turn)
        .filter_map(|held| {
            ui_state::opens(&held.body).map(|agent| (held.item.key.clone(), agent.to_vec()))
        })
        .collect()
}

/// The turns one read of rows has met, each with its calls and the agents
/// they open, so a turn is walked once however many of its calls the read
/// places.
#[derive(Default)]
pub(crate) struct Groups {
    met: HashMap<u64, (Vec<Call>, Vec<Vec<u8>>)>,
}

impl Groups {
    /// The group the call `held` belongs to, when its turn's calls opened
    /// more than one agent.
    pub(crate) fn of(
        &mut self,
        state: &SessionState,
        held: &Held,
        open: &HashSet<Key>,
    ) -> Option<SubagentGroup> {
        let turn = held.item.turn;
        let (calls, agents) = self.met.entry(turn).or_insert_with(|| {
            let calls = calls(state.transcript(), turn);
            let agents = distinct(calls.iter().map(|(_, agent)| agent));
            (calls, agents)
        });
        if agents.len() < 2 {
            return None;
        }
        Some(SubagentGroup {
            first: calls[0].0.clone(),
            agents: agents.clone(),
            open: calls.iter().any(|(key, _)| open.contains(key)),
        })
    }
}

/// Opens the group the call `member` belongs to, holding its newest call,
/// which no trim at the low edge takes first, or closes it, forgetting
/// every call of it the set holds. The set is the one that holds open runs.
pub fn toggle_group(state: &SessionState, member: &Key, open: &mut HashSet<Key>) {
    let transcript = state.transcript();
    let Some(held) = transcript.get(member) else {
        return;
    };
    let calls = calls(transcript, held.item.turn);
    let held: Vec<&Key> = calls
        .iter()
        .map(|(key, _)| key)
        .filter(|key| open.contains(*key))
        .collect();
    if held.is_empty() {
        if let Some((newest, _)) = calls.last() {
            open.insert(newest.clone());
        }
    } else {
        for key in held {
            open.remove(key);
        }
    }
}

/// Moves each hold on an open group to the group's newest call, so a
/// window that trims the group's oldest calls while more join it never
/// drops the hold; [`crate::run::keep_open_runs`] calls it for the set both
/// share. A key no longer held stays, as a run's does.
pub(crate) fn keep_open_groups(state: &SessionState, open: &mut HashSet<Key>) {
    let transcript = state.transcript();
    let moved: Vec<(Key, Key)> = open
        .iter()
        .filter_map(|key| {
            let held = transcript.get(key)?;
            ui_state::opens(&held.body)?;
            let calls = calls(transcript, held.item.turn);
            let (newest, _) = calls.last()?;
            (newest != key).then(|| (key.clone(), newest.clone()))
        })
        .collect();
    for (old, new) in moved {
        open.remove(&old);
        open.insert(new);
    }
}

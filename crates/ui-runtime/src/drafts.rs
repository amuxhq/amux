//! Each agent's kept draft: what a person leaves in a chat's composer, kept
//! with this machine's daemon so it outlives the chat and the client.
//!
//! Saves to one agent go in order and the newest wins: one overtaken before
//! it is sent is never sent. A chat reads the agent's draft only after every
//! save to it sent before, so a chat that reopens at once finds what was left
//! in it, an emptied one empty.
//!
//! A new agent's draft stays here until its start is over: the daemon keeps
//! drafts for agents that exist, and one its host refuses never will.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use client::Client;
use ui_state::AgentKey;

#[derive(Default)]
pub(crate) struct Drafts {
    agents: Mutex<HashMap<AgentKey, Arc<Saves>>>,
}

/// What becomes of an agent's saves.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum To {
    /// They go to the daemon.
    #[default]
    Daemon,
    /// The agent is being started: the newest waits here.
    Held,
    /// The agent was not made: its chat may still save once as it closes,
    /// for nobody.
    Nowhere,
}

#[derive(Default)]
struct Saves {
    /// The newest draft not yet handed to the daemon, and where it goes.
    pending: Mutex<(Option<wire::Draft>, To)>,
    /// Held while a save or a read is with the daemon, so they go one at a
    /// time and in the order they were asked for.
    turn: tokio::sync::Mutex<()>,
}

impl Saves {
    fn pending(&self) -> MutexGuard<'_, (Option<wire::Draft>, To)> {
        self.pending.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Hands the daemon the newest pending draft, if any; called holding
    /// the turn. A save that fails loses only what the client still shows.
    async fn flush(&self, client: &Client, agent_id: &[u8]) {
        let newest = match &mut *self.pending() {
            (newest, To::Daemon) => newest.take(),
            _ => None,
        };
        if let Some(draft) = newest {
            let _ = client.drafts().update(agent_id, draft).await;
        }
    }

    /// Saves `draft`, after every save asked for before.
    fn save(self: Arc<Self>, client: Client, agent: &AgentKey, draft: wire::Draft) {
        {
            let mut pending = self.pending();
            match pending.1 {
                To::Daemon => pending.0 = Some(draft),
                To::Held => {
                    pending.0 = Some(draft);
                    return;
                }
                To::Nowhere => return,
            }
        }
        self.send(client, agent);
    }

    fn send(self: Arc<Self>, client: Client, agent: &AgentKey) {
        let agent_id = agent.agent.clone();
        tokio::spawn(async move {
            let _turn = self.turn.lock().await;
            self.flush(&client, &agent_id).await;
        });
    }
}

impl Drafts {
    fn saves(&self, agent: &AgentKey) -> Arc<Saves> {
        self.agents
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(agent.clone())
            .or_default()
            .clone()
    }

    pub(crate) fn keep(&self, client: Client, agent: &AgentKey, draft: wire::Draft) {
        self.saves(agent).save(client, agent, draft);
    }

    /// The agent is being started: its saves wait here until
    /// [`Drafts::made`] or [`Drafts::failed`].
    pub(crate) fn hold(&self, agent: &AgentKey) {
        self.saves(agent).pending().1 = To::Held;
    }

    /// The newest draft held for an agent being started.
    pub(crate) fn held(&self, agent: &AgentKey) -> Option<wire::Draft> {
        match &*self.saves(agent).pending() {
            (newest, To::Held) => newest.clone().filter(|draft| !blank(draft)),
            _ => None,
        }
    }

    /// The start is over and the agent made: what was held for it goes to
    /// the daemon.
    pub(crate) fn made(&self, client: Client, agent: &AgentKey) {
        let saves = self.saves(agent);
        let waiting = {
            let mut pending = saves.pending();
            pending.1 = To::Daemon;
            pending.0.is_some()
        };
        if waiting {
            saves.send(client, agent);
        }
    }

    /// The start failed: what was held for the agent. Nothing more is kept
    /// for one that was not made; one that `may_exist`, the answer to its
    /// create being lost, keeps its drafts as any agent does.
    pub(crate) fn failed(&self, agent: &AgentKey, may_exist: bool) -> Option<wire::Draft> {
        let held = self.held(agent);
        let to = if may_exist { To::Daemon } else { To::Nowhere };
        *self.saves(agent).pending() = (None, to);
        held
    }

    pub(crate) async fn kept(&self, client: &Client, agent: &AgentKey) -> Option<wire::Draft> {
        let saves = self.saves(agent);
        // The daemon has nothing for an agent still being started.
        if saves.pending().1 == To::Held {
            return self.held(agent);
        }
        let _turn = saves.turn.lock().await;
        saves.flush(client, &agent.agent).await;
        let draft = client.drafts().get(&agent.agent).await.unwrap_or_default();
        Some(draft).filter(|draft| !blank(draft))
    }

    /// Hands the daemon every newest draft, as the client quits: one held
    /// for an agent still being started goes too, for when it is made.
    pub(crate) async fn flushed(&self, client: &Client) {
        let agents: Vec<(AgentKey, Arc<Saves>)> = self
            .agents
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|(agent, saves)| (agent.clone(), saves.clone()))
            .collect();
        for (agent, saves) in agents {
            {
                let mut pending = saves.pending();
                if pending.1 == To::Held {
                    pending.1 = To::Daemon;
                }
            }
            let _turn = saves.turn.lock().await;
            saves.flush(client, &agent.agent).await;
        }
    }
}

fn blank(draft: &wire::Draft) -> bool {
    draft.text.is_empty() && draft.attachments.is_empty()
}

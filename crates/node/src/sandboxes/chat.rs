//! A sandbox's chat, as this device lists it before it ever heard from the
//! sandbox, and as it tells the person's other devices of it.
//!
//! The sandbox's entry in the shared list has what a list of chats shows, so
//! a new device shows them all and starts none of their machines. What a
//! chat says is only in the sandbox: that is fetched, once, when somebody
//! opens it.

use daemon_core::from_wire;
use daemon_core::payload::ClientRequest;
use store::AgentRow;
use wire::inventory_event::Of;
use wire::{
    Phase, SharedChat, SharedSandboxFiled, SharedSandboxSaid, UnpushedBranch, UnpushedCount,
    UnpushedCounts, UnpushedWork,
};

use super::{Look, Runtime, Unit, awake};
use crate::runtime::ProfileRuntime;
use crate::shared::sandboxes::{FILED, SAID, Sandbox, note_settled, sandboxes};
use crate::{HostId, pairing};

/// How long before the stream of rows is opened again after it ended.
const REOPEN: std::time::Duration = std::time::Duration::from_secs(1);

/// The row of a chat in the sandbox `id` that has not been heard from.
/// None for a sandbox that has none.
pub(super) fn row_of(id: HostId, sandbox: &Sandbox, phase: Phase) -> Option<wire::Agent> {
    let chat = sandbox.chat()?;
    let kind = wire::agents::own_provider(&chat.provider)
        .map_or(wire::Kind::Acp, |provider| provider.kind);
    Some(wire::Agent {
        agent_id: chat.agent_id,
        parent: sandbox.started.parent.clone(),
        started_by: sandbox.started.started_by.clone(),
        host_id: id.as_bytes().to_vec(),
        kind: kind as i32,
        provider: chat.provider,
        name: chat.name,
        folder: chat.folder,
        created_at_ms: chat.created_at_ms,
        lifecycle: wire::Lifecycle::Live as i32,
        incarnation: 1,
        filing: chat.filing,
        status: Some(Box::new(wire::AgentStatus {
            phase: phase as i32,
            phase_since_ms: chat.created_at_ms,
            title: chat.title,
            ..wire::AgentStatus::default()
        })),
        ..wire::Agent::default()
    })
}

/// What the others are told of the chat whose row here is `row`.
fn told_of(row: &AgentRow) -> SharedChat {
    SharedChat {
        agent_id: row.agent.agent.clone(),
        provider: row.provider.clone(),
        name: row.name.clone(),
        title: row.title.clone(),
        folder: row.folder.clone(),
        created_at_ms: row.created_at_ms,
        filing: row.filing,
    }
}

/// `unpushed` as the others are told of it.
fn counts(unpushed: Vec<UnpushedWork>) -> Vec<UnpushedCount> {
    let count = |work: UnpushedWork| UnpushedCount {
        folder: work.folder,
        changed_files: work.changed_files,
        stashes: work.stashes,
        commits: work.branches.iter().map(|branch| branch.commits).sum(),
        is_unknown: !work.unknown.is_empty(),
    };
    unpushed.into_iter().map(count).collect()
}

/// What `counts` made of it, as a client is told.
pub(super) fn uncounted(count: UnpushedCount) -> UnpushedWork {
    let branch = UnpushedBranch {
        name: String::new(),
        commits: count.commits,
    };
    UnpushedWork {
        folder: count.folder,
        changed_files: count.changed_files,
        stashes: count.stashes,
        branches: (count.commits > 0).then_some(branch).into_iter().collect(),
        unknown: match count.is_unknown {
            true => "Git couldn’t read it".to_owned(),
            false => String::new(),
        },
    }
}

impl ProfileRuntime {
    /// Lists the chats of the sandboxes this device never heard from, as
    /// the list has them, and files those whose person did so where the sandbox
    /// could not hear it.
    pub(super) async fn list_chats(&self) {
        let Some(edge) = self.edge() else { return };
        let listed: Vec<(HostId, Sandbox)> = self.shared().read(|list| sandboxes(list).collect());
        let unheard = self.read_store(move |store| {
            let unheard = |id: &HostId| matches!(store.host_generation(id.as_bytes()), Ok(None));
            let mut listed = listed;
            listed.retain(|(id, sandbox)| sandbox.filing_is_unheard() || unheard(id));
            listed
        });
        for (id, sandbox) in unheard.await.unwrap_or_default() {
            // What it is at is not known, and nobody waits for it.
            let Some(row) = row_of(id, &sandbox, Phase::Idle) else {
                continue;
            };
            let kept = pairing::ask(
                &*edge,
                ClientRequest::AwaitChat {
                    chat: Box::new(row),
                    first: None,
                    filed: sandbox.filing_is_unheard(),
                },
            )
            .await;
            if let Err(error) = kept {
                tracing::warn!(error = %error.message, sandbox = %id, "a sandbox's chat could not be listed");
            }
        }
    }

    /// The chats of the sandbox `id`, as they are known here.
    async fn chats_in(&self, id: HostId) -> Vec<AgentRow> {
        let there = move |host: &[u8]| host == id.as_bytes();
        let rows = self.read_store(|store| store.agents()).await;
        let rows = rows.ok().and_then(Result::ok).unwrap_or_default();
        let is_chat = |row: &AgentRow| {
            // One that another there started is that one's.
            there(&row.agent.host) && !row.parent.as_ref().is_some_and(|of| there(&of.host))
        };
        rows.into_iter().filter(is_chat).collect()
    }

    /// Whether every chat of the sandbox `id` but `chat` is settled.
    pub(super) async fn others_are_settled(&self, id: HostId, chat: &[u8]) -> bool {
        let chats = self.chats_in(id).await;
        let mut others = chats.iter().filter(|row| row.agent.agent != chat);
        others.all(AgentRow::is_closed)
    }

    /// Tells the others what the sandbox of `unit`, which this device is linked
    /// to, says otherwise than the list; whether there was any of it.
    pub(super) async fn passes_on(
        &self,
        unit: &Unit,
        sandbox: &Sandbox,
    ) -> Result<bool, wire::Error> {
        let (id, now) = (unit.id, self.clock_now());
        let chats = self.chats_in(id).await;
        let chat = match &sandbox.said.chat {
            Some(known) => chats.iter().find(|row| row.agent.agent == known.agent_id),
            // It was started for the first.
            None => chats.iter().min_by_key(|row| row.created_at_ms),
        };
        let chat = chat.map(told_of);
        let unpushed = unit.said.lock().unwrap().clone();
        let unpushed = unpushed.map(|said| counts(said.unpushed));
        let mut told = sandbox.said.clone();
        told.chat = chat.or(told.chat);
        // When it said the same before is no news.
        if let Some(folders) = unpushed
            && told.unpushed.as_ref().map(|held| &held.folders) != Some(&folders)
        {
            told.unpushed = Some(UnpushedCounts {
                folders,
                said_at_ms: now,
            });
        }
        let is_news = told != sandbox.said;
        if is_news {
            self.revise_sandbox(SAID, id, |said: &mut SharedSandboxSaid| {
                let heard = said.heard_filed_at_ms;
                *said = told;
                said.heard_filed_at_ms = heard;
            })?;
        }
        let all = chats.iter().all(AgentRow::is_closed);
        let is_noted = chats.is_empty() || all == sandbox.filed.settled_at_ms.is_some();
        if !is_noted {
            self.revise_sandbox(FILED, id, |filed: &mut SharedSandboxFiled| {
                note_settled(filed, all, now);
            })?;
        }
        Ok(is_news || !is_noted)
    }

    /// Has the sandbox that the chat `agent` is in looked at. The sandbox too
    /// where it has to be up before the chat can be shown at all: nothing of
    /// what it says was ever copied here.
    pub(crate) async fn looks_at(&self, agent: &[u8]) -> Option<(Look, Option<HostId>)> {
        let agent = agent.to_vec();
        let row = self.read_store(move |store| store.agent_by_id(&agent));
        let row = row.await.ok()?.ok()??;
        let host = HostId::from_slice(&row.agent.host).ok()?;
        // What a chat that is only waited for opens with is of no generation.
        let unread = row.complete_from_order.is_none() || row.source_generation == 0;
        let look = self.sandboxes.get(host)?.look();
        Some((look, unread.then_some(host)))
    }
}

/// Has the sandbox up until this device has heard from it, or until this is
/// dropped.
pub(crate) async fn fetch(runtime: Runtime, sandbox: HostId) {
    drop(awake(&runtime, sandbox).await);
}

/// Looks at a sandbox again whenever what this device shows of its chat is no
/// longer what the others are told.
pub(super) async fn follow(runtime: Runtime) {
    loop {
        let Some(me) = runtime.upgrade() else { return };
        let opened = me.subscribe_inventory().await;
        drop(me);
        if let Ok(mut inventory) = opened {
            while let Some(event) = inventory.next().await {
                let Some(Of::Agent(agent)) = &event.of else {
                    continue;
                };
                let Some(me) = runtime.upgrade() else { return };
                let unit = HostId::from_slice(&agent.host_id)
                    .ok()
                    .and_then(|host| me.sandboxes.get(host));
                let Some(unit) = unit else { continue };
                if me.tells_otherwise(&unit, agent) {
                    unit.ring.notify_one();
                }
            }
        }
        tokio::time::sleep(REOPEN).await;
    }
}

impl ProfileRuntime {
    fn tells_otherwise(&self, unit: &Unit, agent: &wire::Agent) -> bool {
        self.shared_sandbox(unit.id)
            .is_some_and(|sandbox| match sandbox.said.chat {
                Some(chat) => chat.agent_id == agent.agent_id && told_of(&from_wire(agent)) != chat,
                None => true,
            })
    }
}

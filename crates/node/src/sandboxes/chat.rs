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
use wire::{Phase, SharedChat, SharedSandbox};

use super::{Look, Runtime, Unit, awake};
use crate::runtime::ProfileRuntime;
use crate::shared::sandboxes::sandboxes;
use crate::{HostId, pairing};

/// How long before the stream of rows is opened again after it ended.
const REOPEN: std::time::Duration = std::time::Duration::from_secs(1);

/// The row of a chat in the sandbox `id` that has not been heard from.
/// None for a sandbox that has none.
pub(super) fn row_of(id: HostId, sandbox: &SharedSandbox, phase: Phase) -> Option<wire::Agent> {
    let chat = sandbox.chat.clone()?;
    let kind = wire::agents::own_provider(&chat.provider)
        .map_or(wire::Kind::Acp, |provider| provider.kind);
    Some(wire::Agent {
        agent_id: chat.agent_id,
        parent: sandbox.parent.clone(),
        started_by: sandbox.started_by.clone(),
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

/// Of the agents in the sandbox `id`, the one it was started for: the first
/// that no other there started.
fn first_of(rows: Vec<AgentRow>, id: HostId) -> Option<AgentRow> {
    let there = |host: &[u8]| host == id.as_bytes();
    rows.into_iter()
        .filter(|row| there(&row.agent.host))
        .filter(|row| !row.parent.as_ref().is_some_and(|of| there(&of.host)))
        .min_by_key(|row| row.created_at_ms)
}

impl ProfileRuntime {
    /// Lists the chats of the sandboxes this device never heard from, as
    /// the list has them, and files those whose person did so where the sandbox
    /// could not hear it.
    pub(super) async fn list_chats(&self) {
        let Some(edge) = self.edge() else { return };
        let listed: Vec<(HostId, SharedSandbox)> =
            self.shared().read(|list| sandboxes(list).collect());
        let unheard = self.read_store(move |store| {
            let unheard = |id: &HostId| matches!(store.host_generation(id.as_bytes()), Ok(None));
            let mut listed = listed;
            listed.retain(|(id, sandbox)| sandbox.filing_unheard || unheard(id));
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
                    filed: sandbox.filing_unheard,
                },
            )
            .await;
            if let Err(error) = kept {
                tracing::warn!(error = %error.message, sandbox = %id, "a sandbox's chat could not be listed");
            }
        }
    }

    /// The chat of the sandbox `id`, which this device is linked to, where
    /// the list has it otherwise than the sandbox does, or not at all.
    pub(super) async fn chat_to_tell(
        &self,
        id: HostId,
        sandbox: &SharedSandbox,
    ) -> Option<SharedChat> {
        let known = sandbox.chat.as_ref().map(|chat| chat.agent_id.clone());
        let row = self.read_store(move |store| match known {
            Some(agent) => store.agent_by_id(&agent),
            None => store.agents().map(|rows| first_of(rows, id)),
        });
        let now = Some(told_of(&row.await.ok()?.ok()??));
        (now != sandbox.chat).then_some(now).flatten()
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
            .is_some_and(|sandbox| match sandbox.chat {
                Some(chat) => chat.agent_id == agent.agent_id && told_of(&from_wire(agent)) != chat,
                None => true,
            })
    }
}

//! Telling a person's phones that something waits to be allowed.

use std::sync::Arc;

use daemon_core::payload::{KeyWanted, Push};
use wire::{ApprovalRequest, Said};

use crate::runtime::{AgentId, ProfileRuntime};
use crate::terminals;

/// Says on the phones paired with this host that this agent of its own asks
/// for a key. It is for when the request begins to wait, and once.
pub(crate) fn wanted(runtime: &Arc<ProfileRuntime>, agent: AgentId, request: &ApprovalRequest) {
    // With no runtime there is no phone to tell either.
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        return;
    };
    let runtime = Arc::downgrade(runtime);
    let request = request.clone();
    handle.spawn(async move {
        if let Some(runtime) = runtime.upgrade() {
            send(&runtime, agent, &request).await;
        }
    });
}

async fn send(runtime: &ProfileRuntime, agent: AgentId, request: &ApprovalRequest) {
    let Said::KeyWanted {
        key,
        changes,
        command,
    } = Said::key_wanted(request)
    else {
        return;
    };
    let agent_id = agent.as_bytes().to_vec();
    let of = agent_id.clone();
    let row = runtime
        .read_store(move |store| store.agent_by_id(&of))
        .await;
    let Some(row) = row.ok().and_then(Result::ok).flatten() else {
        return;
    };
    let push = Push {
        host_id: runtime.host().as_bytes().to_vec(),
        agent_id,
        revision: u64::try_from(request.asked_at_ms).unwrap_or_default(),
        name: row.name,
        notice: Vec::new(),
        terminal: None,
        set_up: None,
        key: Some(KeyWanted {
            key,
            changes,
            command,
        }),
        recipients: terminals::phones(runtime).await,
    };
    terminals::send_push(runtime, push);
}

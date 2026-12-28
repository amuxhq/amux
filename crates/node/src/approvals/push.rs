//! Telling a person's phones that something waits to be allowed.

use daemon_core::payload::{Push, Pushed};
use wire::{ApprovalRequest, Said};

use crate::runtime::{AgentId, ProfileRuntime};
use crate::terminals;

/// Says on the phones paired with this host that this agent of its own asks
/// for a key. It is for when the request begins to wait, and once.
pub(crate) async fn wanted(runtime: &ProfileRuntime, agent: AgentId, request: &ApprovalRequest) {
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
        what: Pushed::Said(Said::key_wanted(request)),
        recipients: terminals::phones(runtime).await,
    };
    terminals::send_push(runtime, push);
}

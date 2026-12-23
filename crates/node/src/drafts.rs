//! Unsent drafts, kept by the profile's core for this machine's clients:
//! DraftService.

use daemon_core::payload::{ClientRequest, Response};
use wire::{
    Error, GetDraftRequest, GetDraftResponse, ListDraftsResponse, UpdateDraftRequest,
    UpdateDraftResponse,
};

use crate::api::Caller;
use crate::handle::Host;
#[cfg(any(test, feature = "testing"))]
use crate::runtime::ProfileRuntime;

const REFUSAL: &str = "an agent keeps drafts only for its own children";

/// DraftService.UpdateDraft: keeps an agent's unsent draft; an empty one
/// forgets it.
pub async fn update(
    host: &impl Host,
    caller: &Caller,
    request: UpdateDraftRequest,
) -> Result<UpdateDraftResponse, Error> {
    caller.may_read(host, &request.agent_id, REFUSAL).await?;
    let draft = request.draft.unwrap_or_default();
    keep(host, request.agent_id, draft.clone()).await;
    Ok(UpdateDraftResponse { draft: Some(draft) })
}

async fn keep(host: &impl Host, agent_id: Vec<u8>, draft: wire::Draft) {
    let _ = host
        .ask(ClientRequest::UpdateDraft { agent_id, draft })
        .await;
}

/// DraftService.GetDraft: an agent's unsent draft, as this machine's clients
/// last saved it.
pub async fn get(
    host: &impl Host,
    caller: &Caller,
    request: GetDraftRequest,
) -> Result<GetDraftResponse, Error> {
    caller.may_read(host, &request.agent_id, REFUSAL).await?;
    Ok(GetDraftResponse {
        draft: Some(kept(host, request.agent_id).await),
    })
}

async fn kept(host: &impl Host, agent_id: Vec<u8>) -> wire::Draft {
    match host.ask(ClientRequest::GetDraft { agent_id }).await {
        Ok(Some(Response::Draft(draft))) => draft,
        _ => wire::Draft::default(),
    }
}

/// DraftService.ListDrafts: the agents with an unsent draft here, of those
/// whose draft the caller may read.
pub async fn list(host: &impl Host, caller: &Caller) -> Result<ListDraftsResponse, Error> {
    let drafted = match host.ask(ClientRequest::ListDrafts).await {
        Ok(Some(Response::Drafted(drafted))) => drafted,
        _ => Vec::new(),
    };
    let mut agent_ids = Vec::new();
    for agent in drafted {
        if caller.may_read(host, &agent, REFUSAL).await.is_ok() {
            agent_ids.push(agent);
        }
    }
    Ok(ListDraftsResponse { agent_ids })
}

/// The drafts of a profile under test, read and kept past the caller's
/// rules.
#[cfg(any(test, feature = "testing"))]
impl ProfileRuntime {
    pub async fn draft(&self, agent_id: &[u8]) -> wire::Draft {
        kept(self, agent_id.to_vec()).await
    }

    pub async fn update_draft(&self, agent_id: &[u8], draft: &wire::Draft) {
        keep(self, agent_id.to_vec(), draft.clone()).await;
    }
}

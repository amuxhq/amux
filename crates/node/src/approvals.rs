//! What takes a key that whoever asks for it must not see: an agent asks its
//! person, who allows it from any of their devices.
//!
//! The two sides never meet: nothing an agent can call allows anything. What
//! an agent asked is its own process's to keep and to carry out, and its row
//! shows it. A person's word about it is only handed on here, with the keys it
//! brings, to a process that is started where there is none.

use daemon_core::Startable;
use daemon_core::payload::ClientRequest;
use uuid::Uuid;
use wire::{
    AnswerApprovalRequest, ErrorCode, ListedSecret, Refusal, SendInputResponse, StopRequests,
    ctl_frame, send_input_response,
};

pub(crate) mod commands;
pub(crate) mod push;

use crate::api::{At, Caller};
use crate::grpc::wire_error;
use crate::relay::{Said, relay_or_wake};
use crate::runtime::{AgentId, ProfileRuntime, RegistryError, core_agent};
use crate::shared::devices::{SECRET, Sharing, devices};
use crate::shared::sandboxes::listed;
use crate::{HostId, own_agents};

/// The agent of `host` that asks, as nobody else does.
pub fn asking(host: HostId, caller: &Caller) -> Result<AgentId, wire::Error> {
    match caller {
        Caller::Agent { agent, .. } if agent.host == host => Ok(agent.agent),
        Caller::Agent { .. } => Err(wire_error(
            ErrorCode::PermissionDenied,
            "an agent asks for a key on its own host",
        )),
        Caller::Person { .. } => Err(wire_error(
            ErrorCode::PermissionDenied,
            "only an agent asks its person for a key",
        )),
    }
}

/// Refuses all but a person at this machine, who alone types a command here.
pub fn types(caller: &Caller) -> Result<(), wire::Error> {
    match caller {
        Caller::Person { at: At::Here, .. } => Ok(()),
        _ => Err(wire_error(
            ErrorCode::PermissionDenied,
            "a command asks on the device it is typed on",
        )),
    }
}

/// Where the person is who allows a key, refuses one, or stops one being used,
/// which nobody else does.
pub fn decides(caller: &Caller) -> Result<At, wire::Error> {
    match caller {
        Caller::Person { at, .. } => Ok(*at),
        Caller::Agent { .. } => Err(wire_error(
            ErrorCode::PermissionDenied,
            "only a person decides about their keys",
        )),
    }
}

impl ProfileRuntime {
    /// Whether the person's other devices have a list and have not given it to
    /// this one. Each writes itself in it, so one is known by that.
    pub(crate) fn is_left_out(&self) -> bool {
        let Some(edge) = self.edge() else {
            return false;
        };
        let theirs = |host| match self.sharing_with(host) {
            Sharing::Shared => true,
            // Nobody is here to say whose that is, so it is told by it.
            Sharing::Ask => edge.unattended(),
            Sharing::NotShared => false,
        };
        let own = self.host();
        edge.trusted().into_iter().any(|(host, ..)| theirs(host))
            && (self.shared()).read(|list| devices(list).iter().all(|(host, _)| *host == own))
    }

    /// What an agent here may know of its person's secrets, by name.
    pub(crate) fn listed_secrets(&self) -> Vec<ListedSecret> {
        let mut all: Vec<_> = match self.sandboxed() {
            Some(sandboxed) => sandboxed.listed_secrets(),
            None => self.shared().read(|list| {
                let secrets = list.under(SECRET);
                secrets.filter_map(|(.., value)| listed(value)).collect()
            }),
        };
        all.sort_by_cached_key(|one| one.name.to_lowercase());
        all
    }

    /// A person's answer. What it allows is under way once this returns.
    pub(crate) async fn answer_approval(
        &self,
        at: At,
        answer: AnswerApprovalRequest,
    ) -> Result<(), wire::Error> {
        if answer.answer.is_none() {
            let words = "it neither allows nor refuses";
            return Err(wire_error(ErrorCode::InvalidArgument, words));
        }
        if let Some(answered) = self.answer_command(&answer, at) {
            return answered;
        }
        let agent = self.asked_by(&answer.request_id).await?;
        let said = Said {
            id: answer.request_id.clone(),
            of: ctl_frame::Of::AnswerApproval(answer),
        };
        match refusal(&self.says_of_requests(agent, said).await?) {
            None => Ok(()),
            Some((Refusal::Unsupported, why)) => {
                let words = "it needs a key for each secret it asks for, and one of these is none";
                let words = why.unwrap_or_else(|| words.to_owned());
                Err(wire_error(ErrorCode::InvalidArgument, words))
            }
            Some(_) => Err(nothing_waits()),
        }
    }

    /// The person stops it: the agent can read nothing with a key any more,
    /// and nothing of its waits.
    pub(crate) async fn stop_approvals(&self, agent: AgentId) -> Result<(), wire::Error> {
        let row = crate::changes::own_row(self, agent).await;
        // A subagent's parent waits for it, so it has to hear this and finish.
        // Any other is left alone where it has no process.
        if row.map_err(|error| error.to_wire())?.parent.is_none() {
            let agent_id = core_agent(agent);
            let taken = ClientRequest::TakeBackRequests { agent: agent_id };
            let taken = own_agents::ask(self, agent, taken).await;
            match taken {
                Ok(_) => return Ok(()),
                Err(RegistryError::Live(_)) => {}
                Err(error) => return Err(error.to_wire()),
            }
        }
        let id = Uuid::new_v4().into_bytes().to_vec();
        let said = Said {
            id: id.clone(),
            of: ctl_frame::Of::StopRequests(StopRequests { id }),
        };
        // One that is gone, or on its way out, waits for nothing.
        self.says_of_requests(agent, said).await.map(drop)
    }

    /// Has the agents drop every key and end what runs with one. False where
    /// none had any.
    pub(crate) async fn drops_keys(&self) -> bool {
        let own = self.host().as_bytes().to_vec();
        let rows = self.read_store(|store| store.agents()).await;
        let Ok(Ok(rows)) = rows else { return false };
        let mut any = false;
        for row in rows.into_iter().filter(|row| row.agent.host == own) {
            let has =
                |asked: &wire::AgentApprovals| !asked.doing.is_empty() || !asked.reading.is_empty();
            let Ok(agent) = AgentId::from_slice(&row.agent.agent) else {
                continue;
            };
            if !row.approvals.as_ref().is_some_and(has) {
                continue;
            }
            any = true;
            let id = Uuid::new_v4().into_bytes().to_vec();
            let of = ctl_frame::Of::DropKeys(wire::DropKeys { id: id.clone() });
            if let Err(error) = self.relay(agent, id, of).await {
                tracing::warn!(%agent, %error, "an agent wasn't told to drop its keys");
            }
        }
        any
    }

    /// Hands the agent's process its person's word about what it asked. One
    /// with none is started where its row says that it waits.
    async fn says_of_requests(
        &self,
        agent: AgentId,
        said: Said,
    ) -> Result<SendInputResponse, wire::Error> {
        let row = crate::changes::own_row(self, agent).await;
        let row = row.map_err(|error| error.to_wire())?;
        let verdict = relay_or_wake(self, agent, &row, said, Startable::Asking).await;
        verdict.map_err(|error| error.to_wire())
    }

    /// The agent of this host whose request `id` waits.
    async fn asked_by(&self, id: &[u8]) -> Result<AgentId, wire::Error> {
        let own = self.host().as_bytes().to_vec();
        let rows = self.read_store(|store| store.agents()).await;
        let failed = |why: String| wire_error(ErrorCode::Internal, why);
        let rows = rows.map_err(|error| failed(error.to_string()))?;
        let rows = rows.map_err(|error| failed(error.to_string()))?;
        let mut rows = rows.into_iter().filter(|row| row.agent.host == own);
        let found = rows.find(|row| {
            let mut waiting = row.approvals.iter().flat_map(|asked| &asked.waiting);
            waiting.any(|request| request.request_id == id)
        });
        let found = found.and_then(|row| AgentId::from_slice(&row.agent.agent).ok());
        found.ok_or_else(nothing_waits)
    }
}

/// Why the agent's process didn't take it, and in what words.
fn refusal(verdict: &SendInputResponse) -> Option<(Refusal, Option<String>)> {
    match &verdict.of {
        Some(send_input_response::Of::Rejected(why)) => Some((why.refusal(), why.detail.clone())),
        _ => None,
    }
}

fn nothing_waits() -> wire::Error {
    let words = secret_core::NotAllowed::NotWaiting.to_string();
    wire_error(ErrorCode::NotFound, words)
}

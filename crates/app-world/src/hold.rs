//! Calls a test stops on their way.

use app_core::kit::{Kind, Request};
use ui_state::AgentKey;

use crate::carry::Key;
use crate::machine::Machine;

/// A call held, or to be held once it is made: the first its app makes
/// after the hold.
#[derive(Debug, PartialEq, Eq)]
#[must_use = "a held call stays held until it is released or lost"]
pub struct Held(pub(crate) u64);

/// Where a held call goes: a device, or one agent wherever the call is
/// answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum At {
    Machine(usize),
    Agent(AgentKey),
}

impl From<Machine> for At {
    fn from(machine: Machine) -> Self {
        At::Machine(machine.at)
    }
}

impl From<&AgentKey> for At {
    fn from(agent: &AgentKey) -> Self {
        At::Agent(agent.clone())
    }
}

/// Which way the call is stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Way {
    /// Before the host has heard of it.
    Request,
    /// Once the host has done it, before the app has heard.
    Reply,
}

#[derive(Debug)]
pub(crate) struct Hold {
    pub(crate) app: usize,
    pub(crate) kind: Kind,
    pub(crate) at: At,
    pub(crate) way: Way,
    pub(crate) caught: Option<Key>,
}

impl Hold {
    /// Whether this is the call it waits for, which goes to `to`.
    pub(crate) fn catches(
        &self,
        key: Key,
        request: &Request,
        to: usize,
        folder_of_agent: impl Fn(&AgentKey) -> Option<String>,
    ) -> bool {
        self.caught.is_none()
            && self.app == key.app
            && self.kind == request.kind()
            && match &self.at {
                At::Machine(at) => *at == to,
                At::Agent(agent) => {
                    if let Some(id) = agent_of(request) {
                        id == &agent.agent[..]
                    } else if let Some(folder) = folder_of(request) {
                        folder_of_agent(agent).as_deref() == Some(folder)
                    } else {
                        false
                    }
                }
            }
    }
}

/// The agent a request names.
fn agent_of(request: &Request) -> Option<&[u8]> {
    use wire::attach_terminal_request::Of;
    Some(match request {
        Request::Session(of) => &of.agent_id,
        Request::ListEntries(of) => &of.agent_id,
        Request::ListItems(of) => &of.agent_id,
        Request::ListMessages(of) => &of.agent_id,
        Request::GetItem(of) => &of.agent_id,
        Request::GetBlob(of) => &of.agent_id,
        Request::GetDraft(of) => &of.agent_id,
        Request::UpdateDraft(of) => &of.agent_id,
        Request::CreateAgent(of) => &of.agent_id,
        Request::SendInput(of) => &of.agent_id,
        Request::RenameAgent(of) => &of.agent_id,
        Request::SetFiling(of) => &of.agent_id,
        Request::MarkSeen(of) => &of.agent_id,
        Request::ResumeAgent(of) => &of.agent_id,
        Request::DeleteAgent(of) => &of.agent_id,
        Request::PutBlob(of) => &of.agent_id,
        Request::OpenReview(of) => &of.agent_id,
        Request::EditReview(of) => &of.agent_id,
        Request::GetReviewFiles(of) => &of.agent_id,
        Request::GetChanges(of) => &of.agent_id,
        Request::PreviewDelete(of) => &of.agent_id,
        Request::CreateTerminal(of) => of.agent_id.as_deref()?,
        Request::CaptureTerminal(of) => &of.agent_id,
        Request::AttachTerminal(of) => match &of.of {
            Some(Of::Open(open)) => open.agent_id.as_deref()?,
            _ => return None,
        },
        _ => return None,
    })
}

/// The folder a folder-addressed request names.
fn folder_of(request: &Request) -> Option<&str> {
    Some(match request {
        Request::Terminals(of) => &of.folder,
        Request::CreateTerminal(of) => &of.folder,
        Request::EndTerminal(of) => &of.folder,
        Request::CloseTerminal(of) => &of.folder,
        Request::RenameTerminal(of) => &of.folder,
        Request::CaptureTerminal(of) => &of.folder,
        Request::AttachTerminal(of) => match &of.of {
            Some(wire::attach_terminal_request::Of::Open(open)) => &open.folder,
            _ => return None,
        },
        _ => return None,
    })
}

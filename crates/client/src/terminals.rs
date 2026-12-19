//! Calls on `amux.v1.TerminalService`: terminals in a folder on a host (or
//! its home directory when `folder` is empty), with optional `agent_id` for
//! push opener metadata and required `agent_id` for capture.

use tokio::sync::mpsc;
use wire::terminal_service_client::TerminalServiceClient;
use wire::{
    AttachTerminalRequest, AttachTerminalResponse, CaptureTerminalRequest, CloseTerminalRequest,
    CreateTerminalRequest, EndTerminalRequest, FollowTerminalsRequest, FollowTerminalsResponse,
    RenameTerminalRequest, TerminalClosed, TerminalOpen, TerminalSize, TerminalSummary,
    attach_terminal_request, capture_terminal_request,
};

use crate::{Addressed, Conn, EventStream, RpcError, events, held, stub};

/// The terminals of one folder on a host, optionally associated with an agent
/// for push opener metadata and output capture.
#[derive(Clone)]
pub struct FolderTerminals {
    to: Addressed,
    folder: String,
    agent_id: Option<Vec<u8>>,
}

/// An open view of a terminal: what is sent to it, and what it sends.
/// Dropping the sender ends the view, which the terminal hears as the view
/// leaving.
pub struct Attached {
    pub to_host: mpsc::UnboundedSender<AttachTerminalRequest>,
    pub from_host: EventStream<AttachTerminalResponse>,
}

impl FolderTerminals {
    pub(crate) fn new(to: Addressed, folder: String, agent_id: Option<Vec<u8>>) -> Self {
        Self {
            to,
            folder,
            agent_id,
        }
    }

    fn stub(&self) -> Result<TerminalServiceClient<Conn>, RpcError> {
        Ok(stub!(TerminalServiceClient<Conn>, self.to.conn()?))
    }

    /// The folder's terminals, now and as they change.
    pub async fn follow(&self) -> Result<EventStream<FollowTerminalsResponse>, RpcError> {
        let request = FollowTerminalsRequest {
            folder: self.folder.clone(),
        };
        Ok(events(
            self.stub()?.follow_terminals(request).await?.into_inner(),
        ))
    }

    /// Starts a terminal in the folder, at the size of the view that will
    /// open it.
    pub async fn create(&self, size: Option<TerminalSize>) -> Result<TerminalSummary, RpcError> {
        let request = CreateTerminalRequest {
            folder: self.folder.clone(),
            size,
            agent_id: self.agent_id.clone(),
        };
        held(
            self.stub()?
                .create_terminal(request)
                .await?
                .into_inner()
                .terminal,
        )
    }

    /// Ends a terminal: its shell is hung up on, and killed if it lingers.
    pub async fn end(&self, terminal_id: &[u8]) -> Result<bool, RpcError> {
        let request = EndTerminalRequest {
            folder: self.folder.clone(),
            terminal_id: terminal_id.to_vec(),
        };
        Ok(self.stub()?.end_terminal(request).await?.into_inner().ended)
    }

    /// Closes a terminal this client has no view of, as closing its last view
    /// on purpose does: it ends if its shell waits at its prompt with no
    /// view, and the answer says whether it did. Never ask again after an
    /// error: the shell may be at work by then, and one left running is
    /// better than one ended by mistake.
    pub async fn close(&self, terminal_id: &[u8]) -> Result<TerminalClosed, RpcError> {
        let request = CloseTerminalRequest {
            folder: self.folder.clone(),
            terminal_id: terminal_id.to_vec(),
        };
        let response = self.stub()?.close_terminal(request).await?.into_inner();
        Ok(response.closed())
    }

    /// Names a terminal; an empty name gives it back the name of what it
    /// runs.
    pub async fn rename(
        &self,
        terminal_id: &[u8],
        name: &str,
    ) -> Result<TerminalSummary, RpcError> {
        let request = RenameTerminalRequest {
            folder: self.folder.clone(),
            terminal_id: terminal_id.to_vec(),
            name: name.to_owned(),
        };
        held(
            self.stub()?
                .rename_terminal(request)
                .await?
                .into_inner()
                .terminal,
        )
    }

    /// Captures a command, rows or the screen as an attachment for this
    /// handle's agent: written on its host, referenced here.
    pub async fn capture(
        &self,
        terminal_id: &[u8],
        what: capture_terminal_request::What,
    ) -> Result<wire::Attachment, RpcError> {
        let request = CaptureTerminalRequest {
            folder: self.folder.clone(),
            terminal_id: terminal_id.to_vec(),
            agent_id: self.agent_id.clone().unwrap_or_default(),
            what: Some(what),
        };
        held(
            self.stub()?
                .capture_terminal(request)
                .await?
                .into_inner()
                .attachment,
        )
    }

    /// Opens a view of a terminal with `open` (its folder and optional agent
    /// filled in here).
    pub async fn attach(&self, mut open: TerminalOpen) -> Result<Attached, RpcError> {
        open.folder = self.folder.clone();
        if open.agent_id.is_none() {
            open.agent_id = self.agent_id.clone();
        }
        let (to_host, outbound) = mpsc::unbounded_channel();
        let _ = to_host.send(AttachTerminalRequest {
            of: Some(attach_terminal_request::Of::Open(open)),
        });
        let requests = futures_util::stream::unfold(outbound, |mut outbound| async move {
            outbound.recv().await.map(|message| (message, outbound))
        });
        let from_host = events(self.stub()?.attach_terminal(requests).await?.into_inner());
        Ok(Attached { to_host, from_host })
    }
}

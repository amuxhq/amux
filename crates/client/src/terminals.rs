//! The terminals experiment's calls on the workspace an agent works in, at
//! the agent's host: `amux.experimental.Terminals1`. A host that does not
//! run the experiment answers each one with an [`RpcError`] whose code is
//! `Unimplemented`, which is how a client knows not to offer terminals
//! there.

use tokio::sync::mpsc;
use wire::experimental::terminals1_client::Terminals1Client;
use wire::experimental::{
    TerminalCaptureRequest, TerminalClientMessage, TerminalCloseRequest, TerminalClosed,
    TerminalCreateRequest, TerminalFollowRequest, TerminalHostMessage, TerminalList, TerminalOpen,
    TerminalRenameRequest, TerminalRequest, TerminalSize, TerminalSummary,
    terminal_capture_request, terminal_client_message,
};

use crate::{Addressed, Conn, EventStream, RpcError, events, held, stub};

/// The terminals of one agent's workspace, each call addressed to the
/// agent's host and naming the agent by the id held there.
#[derive(Clone)]
pub struct AgentTerminals {
    to: Addressed,
    agent_id: Vec<u8>,
}

/// An open view of a terminal: what is sent to it, and what it sends.
/// Dropping the sender ends the view, which the terminal hears as the view
/// leaving.
pub struct Attached {
    pub to_host: mpsc::UnboundedSender<TerminalClientMessage>,
    pub from_host: EventStream<TerminalHostMessage>,
}

impl AgentTerminals {
    pub(crate) fn new(to: Addressed, agent_id: Vec<u8>) -> Self {
        Self { to, agent_id }
    }

    fn stub(&self) -> Result<Terminals1Client<Conn>, RpcError> {
        Ok(stub!(Terminals1Client<Conn>, self.to.conn()?))
    }

    /// The workspace's terminals, now and as they change.
    pub async fn follow(&self) -> Result<EventStream<TerminalList>, RpcError> {
        let request = TerminalFollowRequest {
            agent_id: self.agent_id.clone(),
        };
        Ok(events(
            self.stub()?.follow_terminals(request).await?.into_inner(),
        ))
    }

    /// Starts a terminal in the workspace, at the size of the view that
    /// will open it.
    pub async fn create(&self, size: Option<TerminalSize>) -> Result<TerminalSummary, RpcError> {
        let request = TerminalCreateRequest {
            agent_id: self.agent_id.clone(),
            size,
        };
        Ok(self.stub()?.create_terminal(request).await?.into_inner())
    }

    /// Ends a terminal: its shell is hung up on, and killed if it lingers.
    pub async fn end(&self, terminal_id: &str) -> Result<bool, RpcError> {
        let request = TerminalRequest {
            agent_id: self.agent_id.clone(),
            terminal_id: terminal_id.to_owned(),
        };
        Ok(self.stub()?.end_terminal(request).await?.into_inner().ended)
    }

    /// Closes a terminal this client has no view of, as closing its last view
    /// on purpose does: it ends if its shell waits at its prompt with no
    /// view, and the answer says whether it did. Never ask again after an
    /// error: the shell may be at work by then, and one left running is
    /// better than one ended by mistake.
    pub async fn close(&self, terminal_id: &str) -> Result<TerminalClosed, RpcError> {
        let request = TerminalCloseRequest {
            agent_id: self.agent_id.clone(),
            terminal_id: terminal_id.to_owned(),
        };
        let response = self.stub()?.close_terminal(request).await?.into_inner();
        Ok(response.closed())
    }

    /// Names a terminal; an empty name gives it back the name of what it
    /// runs.
    pub async fn rename(&self, terminal_id: &str, name: &str) -> Result<TerminalSummary, RpcError> {
        let request = TerminalRenameRequest {
            agent_id: self.agent_id.clone(),
            terminal_id: terminal_id.to_owned(),
            name: name.to_owned(),
        };
        Ok(self.stub()?.rename_terminal(request).await?.into_inner())
    }

    /// Captures a command, rows or the screen as an attachment for this
    /// agent: written on its host, referenced here.
    pub async fn capture(
        &self,
        terminal_id: &str,
        what: terminal_capture_request::What,
    ) -> Result<wire::Attachment, RpcError> {
        let request = TerminalCaptureRequest {
            agent_id: self.agent_id.clone(),
            terminal_id: terminal_id.to_owned(),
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

    /// Opens a view of a terminal with `open` (its agent filled in here).
    pub async fn attach(&self, mut open: TerminalOpen) -> Result<Attached, RpcError> {
        open.agent_id = self.agent_id.clone();
        let (to_host, outbound) = mpsc::unbounded_channel();
        let _ = to_host.send(TerminalClientMessage {
            of: Some(terminal_client_message::Of::Open(open)),
        });
        let requests = futures_util::stream::unfold(outbound, |mut outbound| async move {
            outbound.recv().await.map(|message| (message, outbound))
        });
        let from_host = events(self.stub()?.attach_terminal(requests).await?.into_inner());
        Ok(Attached { to_host, from_host })
    }
}

//! The terminals experiment's service, Terminals1: the shells of a
//! workspace on this host, for a person.
//!
//! Mounted only while this host runs the experiment, so a host without it
//! answers every call "unimplemented", which a client reads as terminals
//! not being offered there. Never mounted on an agent's tools socket, and
//! an agent's call that arrives another way is refused: agents do not
//! drive terminals. Every call names one of this host's own agents, and is
//! answered for the workspace that agent works in: every agent of a
//! workspace (a provider's subagent among them, which works in its
//! parent's folder) sees the same terminals.

use std::sync::{Arc, Weak};

use agent_dir::local_socket::LocalStream;
use futures_util::{Stream, StreamExt as _};
use store::AgentRow;
use tonic::service::RoutesBuilder;
use tonic::{Request, Response, Status, Streaming};
use wire::experimental::terminals1_server::Terminals1;
use wire::experimental::{
    TERMINAL_CAPTURE, TerminalCaptureRequest, TerminalCaptureResponse, TerminalClientMessage,
    TerminalCloseResponse, TerminalClosed, TerminalCreateRequest, TerminalEndResponse,
    TerminalFollowRequest, TerminalHostMessage, TerminalList, TerminalRenameRequest,
    TerminalRequest, TerminalSummary, terminal_client_message, terminal_control_request,
};
use wire::{Attachment, ErrorCode, InlineText, PutBlobRequest, attachment};

use crate::api::Entry;
use crate::api::caller::{Caller, for_a_caller};
use crate::grpc::{EventStream, agent_id, status, upgrade, wire_error};
use crate::runtime::ProfileRuntime;
use crate::terminals::{Terminal, Terminals};

/// Output up to this long goes into the chat as text; longer, as a file.
const INLINE_TEXT: usize = 8 * 1024;

pub(in crate::api) fn mount(
    routes: &mut RoutesBuilder,
    runtime: &Weak<ProfileRuntime>,
    entry: Entry,
) {
    match entry {
        Entry::Profile | Entry::Phone | Entry::Link => {}
        Entry::Tools(_) => return,
    }
    let Some(on) = runtime.upgrade().filter(|runtime| {
        runtime
            .launch()
            .experiments
            .is_on(&settings::experiments::TERMINALS)
    }) else {
        return;
    };
    // The terminals a daemon before this one started are dialled now, not
    // on the first call: what they say of themselves is wanted from the
    // start.
    on.terminals();
    {
        routes.add_service(for_a_caller(wire::experimental::terminals1_server(
            TerminalsService {
                runtime: runtime.clone(),
            },
        )));
    }
}

#[derive(Clone)]
struct TerminalsService {
    runtime: Weak<ProfileRuntime>,
}

/// A call as a person makes it of the workspace an own agent works in.
struct Asked {
    runtime: Arc<ProfileRuntime>,
    terminals: Arc<Terminals>,
    row: AgentRow,
    /// The workspace's root.
    root: String,
    caller: Caller,
}

fn refused(code: ErrorCode, message: impl Into<String>) -> Status {
    status(wire_error(code, message.into()))
}

impl TerminalsService {
    async fn asked(&self, caller: Caller, agent: &[u8]) -> Result<Asked, Status> {
        if let Caller::Agent { .. } = caller {
            return Err(refused(
                ErrorCode::PermissionDenied,
                "terminals are a person's: agents do not drive them",
            ));
        }
        let runtime = upgrade(&self.runtime)?;
        let row = runtime
            .own_row(agent_id(agent)?)
            .await
            .map_err(|error| status(error.to_wire()))?;
        let backends = runtime.workspaces().clone();
        let folder = row.folder.clone();
        let resolved = tokio::task::spawn_blocking(move || backends.resolve(&folder))
            .await
            .map_err(|error| Status::internal(error.to_string()))?;
        Ok(Asked {
            terminals: runtime.terminals(),
            runtime,
            row,
            root: resolved.workspace.id,
            caller,
        })
    }

    fn terminal(asked: &Asked, id: &str) -> Result<Arc<Terminal>, Status> {
        asked.terminals.get(&asked.root, id).ok_or_else(|| {
            refused(
                ErrorCode::NotFound,
                "no such terminal in this agent's workspace: it may have ended",
            )
        })
    }
}

/// The agent the call names, as a push about the terminal names it.
fn opener(asked: &Asked) -> crate::terminals::Opener {
    crate::terminals::Opener {
        host_id: asked.row.agent.host.clone(),
        agent_id: asked.row.agent.agent.clone(),
        name: asked.row.name.clone(),
    }
}

fn list(terminals: &Terminals, root: &str) -> TerminalList {
    TerminalList {
        terminals: terminals.of(root).iter().map(|t| t.summary()).collect(),
    }
}

#[tonic::async_trait]
impl Terminals1 for TerminalsService {
    type FollowTerminalsStream = EventStream<TerminalList>;
    type AttachTerminalStream = EventStream<TerminalHostMessage>;

    async fn follow_terminals(
        &self,
        request: Request<TerminalFollowRequest>,
    ) -> Result<Response<Self::FollowTerminalsStream>, Status> {
        let caller = Caller::of(&request)?;
        let asked = self.asked(caller, &request.get_ref().agent_id).await?;
        let changes = asked.terminals.changes();
        let state = (asked.terminals, asked.root, changes, None::<TerminalList>);
        let stream = futures_util::stream::unfold(
            state,
            |(terminals, root, mut changes, last)| async move {
                loop {
                    let now = list(&terminals, &root);
                    if last.as_ref() != Some(&now) {
                        return Some((Ok(now.clone()), (terminals, root, changes, Some(now))));
                    }
                    changes.changed().await.ok()?;
                }
            },
        );
        Ok(Response::new(Box::pin(stream)))
    }

    async fn create_terminal(
        &self,
        request: Request<TerminalCreateRequest>,
    ) -> Result<Response<TerminalSummary>, Status> {
        let caller = Caller::of(&request)?;
        let request = request.into_inner();
        let asked = self.asked(caller, &request.agent_id).await?;
        // On a task of its own: a client that goes away while the shell
        // starts drops this call, and the shell would run with no terminal
        // known for it.
        let made = tokio::spawn(async move {
            let summary = asked.terminals.create(&asked.root, request.size).await?;
            if let Some(terminal) = asked.terminals.get(&asked.root, &summary.id) {
                terminal.opened_by(opener(&asked));
            }
            Ok(summary)
        });
        let summary = made
            .await
            .unwrap_or_else(|panicked| Err(std::io::Error::other(panicked)))
            .map_err(|error| {
                refused(
                    ErrorCode::Unavailable,
                    format!("starting a terminal: {error}"),
                )
            })?;
        Ok(Response::new(summary))
    }

    async fn end_terminal(
        &self,
        request: Request<TerminalRequest>,
    ) -> Result<Response<TerminalEndResponse>, Status> {
        let caller = Caller::of(&request)?;
        let request = request.into_inner();
        let asked = self.asked(caller, &request.agent_id).await?;
        let terminal = Self::terminal(&asked, &request.terminal_id)?;
        let ended = terminal
            .ask(terminal_control_request::Of::End(true))
            .await
            .is_none_or(|answer| answer.ended);
        Ok(Response::new(TerminalEndResponse { ended }))
    }

    async fn close_terminal(
        &self,
        request: Request<TerminalRequest>,
    ) -> Result<Response<TerminalCloseResponse>, Status> {
        let caller = Caller::of(&request)?;
        let request = request.into_inner();
        let asked = self.asked(caller, &request.agent_id).await?;
        let closed = match asked.terminals.get(&asked.root, &request.terminal_id) {
            Some(terminal) => terminal.close().await.ok_or_else(|| {
                refused(
                    ErrorCode::Unavailable,
                    "the terminal did not say whether it closed",
                )
            })?,
            None => TerminalClosed::Gone,
        };
        Ok(Response::new(TerminalCloseResponse {
            closed: closed as i32,
        }))
    }

    async fn rename_terminal(
        &self,
        request: Request<TerminalRenameRequest>,
    ) -> Result<Response<TerminalSummary>, Status> {
        let caller = Caller::of(&request)?;
        let request = request.into_inner();
        let asked = self.asked(caller, &request.agent_id).await?;
        let terminal = Self::terminal(&asked, &request.terminal_id)?;
        let mut changes = asked.terminals.changes();
        terminal
            .ask(terminal_control_request::Of::Rename(request.name.clone()))
            .await
            .ok_or_else(|| refused(ErrorCode::NotFound, "the terminal ended"))?;
        // The new name arrives on the terminal's next summary.
        let want = request.name.trim().to_owned();
        let _ = tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while !(terminal.summary().named == !want.is_empty()
                && (want.is_empty() || terminal.summary().name == want))
            {
                if changes.changed().await.is_err() {
                    return;
                }
            }
        })
        .await;
        Ok(Response::new(terminal.summary()))
    }

    async fn attach_terminal(
        &self,
        request: Request<Streaming<TerminalClientMessage>>,
    ) -> Result<Response<Self::AttachTerminalStream>, Status> {
        let caller = Caller::of(&request)?;
        let mut inbound = request.into_inner();
        let first = inbound
            .message()
            .await?
            .ok_or_else(|| refused(ErrorCode::InvalidArgument, "an attach starts with an open"))?;
        let Some(terminal_client_message::Of::Open(mut open)) = first.of else {
            return Err(refused(
                ErrorCode::InvalidArgument,
                "an attach starts with an open",
            ));
        };
        let asked = self.asked(caller, &open.agent_id).await?;
        let terminal = Self::terminal(&asked, &open.terminal_id)?;
        terminal.opened_by(opener(&asked));
        if open.device.is_empty() {
            open.device = device_of(&asked);
        }
        let stream = Terminals::view(&terminal, open).await.map_err(|error| {
            refused(
                ErrorCode::Unavailable,
                format!("opening the terminal: {error}"),
            )
        })?;
        Ok(Response::new(Box::pin(carry(stream, inbound))))
    }

    async fn capture_terminal(
        &self,
        request: Request<TerminalCaptureRequest>,
    ) -> Result<Response<TerminalCaptureResponse>, Status> {
        let caller = Caller::of(&request)?;
        let request = request.into_inner();
        let asked = self.asked(caller, &request.agent_id).await?;
        let terminal = Self::terminal(&asked, &request.terminal_id)?;
        let answer = terminal
            .ask(terminal_control_request::Of::Capture(request.clone()))
            .await
            .ok_or_else(|| refused(ErrorCode::NotFound, "the terminal ended"))?;
        if !answer.error.is_empty() {
            return Err(refused(ErrorCode::InvalidArgument, answer.error));
        }
        let card = answer.capture.unwrap_or_default();
        let name = file_name(&card.command);
        let mut text = answer.text;
        let of = if text.len() <= INLINE_TEXT {
            attachment::Of::Text(InlineText { name, text })
        } else {
            // What does not fit an attachment keeps its end, where a
            // command's failure is.
            let limit = wire::ATTACHMENT_SIZE_LIMIT;
            if text.len() > limit {
                let mut cut = text.len() - limit;
                while !text.is_char_boundary(cut) {
                    cut += 1;
                }
                text.drain(..cut);
            }
            let blob = asked
                .runtime
                .put_blob(PutBlobRequest {
                    agent_id: asked.row.agent.agent.clone(),
                    name,
                    mime: "text/plain".into(),
                    bytes: text.into_bytes(),
                })
                .await
                .map_err(|error| status(error.to_wire()))?;
            attachment::Of::File(blob)
        };
        let mut attachment = Attachment {
            of: Some(of),
            ..Default::default()
        };
        TERMINAL_CAPTURE.put(&mut attachment.experimental, &card);
        Ok(Response::new(TerminalCaptureResponse {
            attachment: Some(attachment),
        }))
    }
}

/// Carries a view between its client and the terminal's process: what the
/// client sends goes to `terminal` as it comes, and the answer is what the
/// terminal says until it has no more.
fn carry(
    terminal: LocalStream,
    mut client: impl Stream<Item = Result<TerminalClientMessage, Status>> + Send + Unpin + 'static,
) -> impl Stream<Item = Result<TerminalHostMessage, Status>> + Send {
    let closer = terminal.closer();
    let (read, mut write) = tokio::io::split(terminal);
    tokio::spawn(async move {
        while let Some(Ok(message)) = client.next().await {
            if agent_dir::write_message(&mut write, &message)
                .await
                .is_err()
            {
                // The terminal's process has gone, and its last words, the
                // shell's exit among them, may still be unread: closing here
                // would lose them.
                return;
            }
        }
        // The client going (its stream ending or failing) closes the view,
        // which is how the terminal learns the view left.
        closer.close();
    });
    futures_util::stream::unfold(read, |mut read| async move {
        let message = agent_dir::read_message::<_, TerminalHostMessage>(&mut read)
            .await
            .ok()??;
        Some((Ok(message), read))
    })
}

/// What a view from `asked`'s caller is called when the client gave no
/// name: the app it uses, as a person names it.
fn device_of(asked: &Asked) -> String {
    use analytics::Client;
    let Caller::Person { surface, .. } = &asked.caller else {
        return "an agent".into();
    };
    match surface {
        Client::Terminal => "the terminal",
        Client::Mac => "Mac",
        Client::Ios => "iPhone",
        Client::Android => "Android",
        Client::Browser => "the browser",
        Client::Other => "another app",
    }
    .into()
}

/// A capture's file name: its command's first word, else "terminal".
fn file_name(command: &str) -> String {
    let word: String = command
        .split_whitespace()
        .next()
        .unwrap_or("terminal")
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .take(40)
        .collect();
    let word = if word.is_empty() {
        "terminal".to_owned()
    } else {
        word
    };
    format!("{word}-output.txt")
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use agent_dir::local_socket::{LocalListener, connect};
    use tokio::sync::mpsc;
    use wire::experimental::{TerminalExited, terminal_host_message};

    use super::*;

    /// A client still sending as the shell exits (an app acknowledging the
    /// last frame) hears the exit: without it, the terminal's tab stays.
    #[tokio::test]
    async fn a_client_sending_as_the_shell_exits_still_hears_the_exit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sock");
        let mut listener = LocalListener::bind(&path).unwrap();
        let (view, terminal) = tokio::join!(connect(&path), listener.accept());
        let (view, mut terminal) = (view.unwrap(), terminal.unwrap());

        let exited = TerminalHostMessage {
            of: Some(terminal_host_message::Of::Exited(TerminalExited {
                exit_code: Some(1),
            })),
        };
        agent_dir::write_message(&mut terminal, &exited)
            .await
            .unwrap();
        terminal.close();

        let (client, sent) = mpsc::unbounded_channel();
        let sent = futures_util::stream::unfold(sent, |mut sent| async move {
            let message = sent.recv().await?;
            Some((Ok(message), sent))
        });
        let mut heard = Box::pin(carry(view, Box::pin(sent)));
        // Until a message fails to reach the terminal. The first may not:
        // Windows still takes a write to a pipe whose other end is only
        // just closing.
        let acknowledged = TerminalClientMessage {
            of: Some(terminal_client_message::Of::Close(false)),
        };
        while client.send(acknowledged.clone()).is_ok() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }

        assert_eq!(heard.next().await.unwrap().unwrap(), exited);
        assert!(heard.next().await.is_none());
    }
}

//! The agent process's end of its own socket (`agent_dir::agent_sock`),
//! where its tool server asks it things.
//!
//! One ask is for something that takes a key of the person's. The process
//! looks at it, its core decides, and the tool hears what came of it, or that
//! its person is asked.
//!
//! The other is a spawn, which goes through here to the child's host, by way
//! of the daemon.
//!
//! An agent with a parent exits when its work is done, and its work is not
//! done while a child it started still runs. The daemon knows which children
//! exist and says so, but its word and the turn's end reach the process on
//! different sockets, in either order, and a child made on another host
//! reaches the daemon's list only once that host's rows are copied here.
//! So the process does not learn of its own spawns from the daemon: it
//! carries each one. The core hears of the child before the request goes
//! out, and of the child's host's answer before the tool server has it, and
//! so before the provider can end the turn the spawn was made in.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use agent_core::Spawn;
use agent_dir::agent_sock::{self, Spawned};
use tokio::sync::{mpsc, oneshot};
use wire::{
    AgentAnswer, AgentRefused, AgentSpec, AskApprovalRequest, AskApprovalResponse, RequestMade,
    agent_answer, agent_ask, spawn_ask,
};

use crate::local_socket::{LocalListener, LocalStream};
use crate::requests::Said;
use crate::{requests, tools};

/// What the process heard on its socket, on its way to the agent's core.
#[derive(Debug)]
pub enum Heard {
    /// Of a child its tool server asked for.
    Spawn {
        /// The child's agent id, which the tool server chose.
        child: Vec<u8>,
        heard: Spawn,
        /// Sent once the core has it. The spawn goes no further until then.
        taken: oneshot::Sender<()>,
    },
    /// A request for a key, and where its tool waits for what came of it.
    Request {
        made: Box<RequestMade>,
        answer: oneshot::Sender<Result<String, String>>,
    },
}

/// Serves the socket of the agent in `dir`, run by `spec`, that its tool
/// server asks on,
/// for the listener's life: a failed accept is logged and the next one
/// tried. Each spawn is told to the core through `heard`, made of the
/// child's host through the daemon (dialling retried over the window an
/// update's restart takes, the call itself made at most once), and
/// answered as that host answered it. An ask this build does not know is
/// refused in words.
pub async fn serve(
    mut listener: LocalListener,
    dir: PathBuf,
    spec: AgentSpec,
    heard: mpsc::UnboundedSender<Heard>,
) {
    let spec = Arc::new(spec);
    loop {
        match listener.accept().await {
            Ok(stream) => {
                tokio::spawn(carry(stream, dir.clone(), spec.clone(), heard.clone()));
            }
            Err(error) => {
                eprintln!("amux agent: accepting on the agent socket: {error}");
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
        }
    }
}

/// One ask and its answer. A spawn that the core could not be told of gets
/// none: the tool server finds its connection closed.
async fn carry(
    mut stream: LocalStream,
    dir: PathBuf,
    spec: Arc<AgentSpec>,
    heard: mpsc::UnboundedSender<Heard>,
) {
    let Ok(Some(ask)) = agent_sock::read_ask(&mut stream).await else {
        return;
    };
    let answer: AgentAnswer = match ask.of {
        Some(agent_ask::Of::Spawn(asked)) => {
            let Some(of) = asked.of else {
                let answer = AgentAnswer {
                    of: Some(agent_answer::Of::Refused(AgentRefused {
                        message: "a spawn ask must carry a create request".to_owned(),
                    })),
                };
                let _ = agent_sock::write_answer(&mut stream, &answer).await;
                return;
            };
            match spawn(&dir, &heard, &asked.host_id, of).await {
                Some(spawned) => spawned.into(),
                None => return,
            }
        }
        Some(agent_ask::Of::Approval(asked)) => AgentAnswer {
            of: Some(match request(&dir, &spec, &heard, asked).await {
                Ok(text) => agent_answer::Of::Approval(AskApprovalResponse { text }),
                Err(message) => agent_answer::Of::Refused(AgentRefused { message }),
            }),
        },
        None => AgentAnswer {
            of: Some(agent_answer::Of::Refused(AgentRefused {
                message: agent_sock::UNKNOWN_ASK.to_owned(),
            })),
        },
    };
    let _ = agent_sock::write_answer(&mut stream, &answer).await;
}

/// Something that takes a key, from the tool server to the core and back.
async fn request(
    dir: &Path,
    spec: &AgentSpec,
    heard: &mpsc::UnboundedSender<Heard>,
    asked: AskApprovalRequest,
) -> Said {
    let made = Box::new(requests::made(dir, spec, asked).await?);
    let (answer, said) = oneshot::channel();
    // Not taken, or dropped, where the process exits.
    let _ = heard.send(Heard::Request { made, answer });
    let gone = |_| Err("this agent's process ended before it answered".to_owned());
    said.await.unwrap_or_else(gone)
}

/// One spawn, from the tool server to the child's host and back. A core that is
/// gone takes nothing: the process is exiting and the request is not made.
async fn spawn(
    dir: &Path,
    heard: &mpsc::UnboundedSender<Heard>,
    host_id: &[u8],
    of: spawn_ask::Of,
) -> Option<Spawned> {
    let child = match &of {
        spawn_ask::Of::Request(request) => request.agent_id.clone(),
        spawn_ask::Of::Task(task) => task.agent.clone().unwrap_or_default().agent_id,
    };
    if !tell(heard, &child, Spawn::Requested).await {
        return None;
    }
    let (answer, outcome) = tools::create(dir, host_id, of).await;
    tell(heard, &child, outcome).await;
    Some(answer)
}

/// Tells the core, and waits until it has taken it.
async fn tell(heard: &mpsc::UnboundedSender<Heard>, child: &[u8], what: Spawn) -> bool {
    let (taken, waited) = oneshot::channel();
    heard
        .send(Heard::Spawn {
            child: child.to_vec(),
            heard: what,
            taken,
        })
        .is_ok()
        && waited.await.is_ok()
}

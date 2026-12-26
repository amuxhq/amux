//! Adding a machine with nobody at it, in one SSH session.
//!
//! This device runs `ssh`, which at the far end installs amux when it is
//! missing and becomes `amux internal ssh-add`
//! ([`link_layer::transport::spawn_ssh_add`]). The two then trade a few
//! messages: the far end says who it is, this one says who it is and what
//! is wanted, and the far end says each stage as it is done. It trusts this
//! device before this one trusts it, so a session cut short leaves nothing
//! here that the machine would refuse.
//!
//! SSH may have to ask its person something: a password, or whether the
//! machine's key is the right one. It runs a program to ask
//! (`SSH_ASKPASS`), which is `amux internal ssh-ask`; that hands the
//! question over a private socket to the client that is adding the machine,
//! and the reply back to SSH. No reply is kept.
//!
//! A client that lets go of its stream stops the session, the far end
//! finishing the stage it is in. Every stage may be done twice, so adding
//! the machine again picks up where it stopped.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use agent_dir::local_socket::{LocalListener, LocalStream};
use daemon_core::pairing::OverSsh;
use futures_util::{Stream, StreamExt as _};
use link_layer::pairing::ssh::{SshError, read_message, write_message};
use link_layer::transport::{Asking, CommandIo, CommandStderr, spawn_ssh_add};
use tokio::sync::mpsc;
use tonic::{Status, Streaming};
use wire::add_over_ssh_request::Of;
use wire::add_over_ssh_response::News;
use wire::{AddFailure, AddMachine, AddOverSshRequest, AddOverSshResponse, AddStage};

use crate::account_service::OverHttps;
use crate::edge::Edge;
use crate::pairing::{self, Pairs as _};

/// News a client has not read yet: there is a handful in all.
const ROOM: usize = 16;
/// How long ssh has to exit once the far end is done talking.
const EXIT_PATIENCE: Duration = Duration::from_secs(2);
/// What amux exits with when it has no such command, which one from before
/// `ssh-add` does.
const UNKNOWN_COMMAND: i32 = 2;

/// Why a machine was not added.
struct Failed {
    stage: AddStage,
    reason: AddFailure,
    message: String,
}

impl Failed {
    fn at(stage: AddStage, message: impl Into<String>) -> Failed {
        Failed {
            stage,
            reason: AddFailure::Unspecified,
            message: message.into(),
        }
    }
}

/// Adds the machine the first request names. The stream says how it goes
/// and ends with it added or not.
pub(crate) async fn add(
    edge: Arc<Edge>,
    mut requests: Streaming<AddOverSshRequest>,
) -> Result<impl Stream<Item = Result<AddOverSshResponse, Status>> + use<>, Status> {
    let Some(Of::Add(machine)) = requests.message().await?.and_then(|request| request.of) else {
        return Err(Status::invalid_argument("name the machine to add first"));
    };
    let name = match machine.name.as_str() {
        "" => None,
        name => Some(
            wire::HostName::parse(name)
                .map_err(|error| Status::invalid_argument(error.to_string()))?
                .into_string(),
        ),
    };
    let (news, told) = mpsc::channel(ROOM);
    let mut adding = Adding {
        edge,
        machine,
        name,
        news,
        stage: AddStage::Connect,
    };
    tokio::spawn(async move {
        if let Err(failed) = adding.run(requests).await {
            adding
                .tell(News::Failed(wire::AddFailed {
                    stage: failed.stage as i32,
                    reason: failed.reason as i32,
                    message: failed.message,
                }))
                .await;
        }
    });
    Ok(futures_util::stream::unfold(told, async |mut told| {
        told.recv().await.map(|news| (Ok(news), told))
    }))
}

struct Adding {
    edge: Arc<Edge>,
    machine: AddMachine,
    /// What to call it, when it has no name of its own.
    name: Option<String>,
    news: mpsc::Sender<AddOverSshResponse>,
    stage: AddStage,
}

impl Adding {
    async fn tell(&self, news: News) {
        // A client that let go is noticed between stages.
        let _ = self
            .news
            .send(AddOverSshResponse { news: Some(news) })
            .await;
    }

    async fn now(&mut self, stage: AddStage) {
        self.stage = stage;
        self.tell(News::Doing(stage as i32)).await;
    }

    async fn run(&mut self, replies: Streaming<AddOverSshRequest>) -> Result<(), Failed> {
        let news = self.news.clone();
        let (mut session, stderr, ready) = tokio::select! {
            // Nothing is decided yet, so there is nothing to finish.
            () = news.closed() => return Ok(()),
            reached = self.reach(replies) => reached?,
        };
        let mut peer = ready
            .identity
            .ok_or_else(|| Failed::at(self.stage, "the machine did not say who it is"))?;
        if peer.host_id == self.edge.host_id().as_bytes() {
            return Err(Failed {
                stage: self.stage,
                reason: AddFailure::ThisDevice,
                message: "that is this device".to_owned(),
            });
        }
        let host = peer.host_id.clone();
        self.tell(News::Found(wire::SshFound {
            version: ready.version,
            installed: ready.installed,
            account: ready.account.clone(),
        }))
        .await;
        self.now(AddStage::Start).await;
        // A ticket lasts a minute, so it is asked for once the machine is
        // there to use it. One that cannot be had does not keep the machine
        // from being paired.
        let ticket = match uuid::Uuid::from_slice(&host) {
            Ok(id) if self.machine.sign_in && ready.account.is_empty() => {
                Some(self.edge.account().mint_ticket(&OverHttps, id).await)
            }
            _ => None,
        };
        let sign_in = ticket
            .as_ref()
            .and_then(|ticket| ticket.as_ref().ok())
            .map(|ticket| wire::SignInWith {
                ticket: ticket.clone(),
                cloud_url: self.edge.account_service().unwrap_or_default(),
            });
        let signing_in = sign_in.is_some();
        let name = self.name.take().filter(|_| ready.unnamed);
        let adopt = wire::SshAdopt {
            identity: Some(self.edge.shown()),
            addrs: self.edge.listed().iter().map(ToString::to_string).collect(),
            name: name.clone().unwrap_or_default(),
            start_at_boot: self.machine.start_at_boot,
            sign_in,
        };
        if let Some(name) = name {
            peer.name = name;
        }
        if write_message(&mut session, &adopt).await.is_err() {
            return Err(self.cut_short(session, stderr).await);
        }
        let mut run_there = String::new();
        let mut peer = Some(peer);
        for stage in [AddStage::Start, AddStage::Pair, AddStage::SignIn] {
            if stage == AddStage::SignIn && !signing_in {
                break;
            }
            // A session that is gone says why as the stage is read.
            if stage != AddStage::Start {
                let _ = write_message(&mut session, &wire::SshNext {}).await;
            }
            let Ok(step) = read_message::<wire::SshStep>(&mut session).await else {
                return Err(self.cut_short(session, stderr).await);
            };
            if !step.error.is_empty() {
                return Err(Failed::at(stage, step.error));
            }
            match stage {
                AddStage::Start => {
                    run_there = step.run_there;
                    self.now(AddStage::Pair).await;
                }
                AddStage::Pair => {
                    let over = OverSsh {
                        target: Some(self.machine.target.clone()),
                        addrs: ready.addrs.clone(),
                        introduce: self.machine.introduce,
                    };
                    pairing::pair_over_ssh(&*self.edge, peer.take().expect("paired once"), over)
                        .await
                        .map_err(|error| Failed::at(stage, error.message))?;
                    if signing_in {
                        self.now(AddStage::SignIn).await;
                    }
                }
                _ => {}
            }
            if self.news.is_closed() {
                return Ok(());
            }
        }
        if let Some(Err(error)) = ticket {
            return Err(Failed::at(AddStage::SignIn, error.message));
        }
        let (peer, others): (Vec<_>, Vec<_>) = pairing::list_peers(&*self.edge)
            .into_iter()
            .partition(|peer| peer.host_id == host);
        let own = self.edge.shown();
        let called = |peer: wire::Peer| {
            let host = uuid::Uuid::from_slice(&peer.host_id).ok()?;
            pairing::Pairs::trusted(&*self.edge, |store| {
                store.device_name(host, &own.name, own.platform())
            })
        };
        self.tell(News::Added(wire::AddedMachine {
            peer: peer.into_iter().next(),
            run_there,
            others: others
                .into_iter()
                .filter(|_| self.machine.introduce)
                .filter_map(called)
                .collect(),
        }))
        .await;
        Ok(())
    }

    /// Runs ssh until amux answers at the far end, putting what ssh asks to
    /// the client and its replies to ssh.
    async fn reach(
        &mut self,
        mut replies: Streaming<AddOverSshRequest>,
    ) -> Result<(CommandIo, CommandStderr, wire::SshReady), Failed> {
        let connect = |error: String| Failed::at(AddStage::Connect, error);
        self.now(AddStage::Connect).await;
        let amux = self
            .edge
            .amux_program()
            .map_err(|error| connect(error.message().to_owned()))?;
        let hook = Hook::open(&amux).map_err(|error| connect(error.to_string()))?;
        let asking = Asking {
            program: hook.program.clone(),
            agent: self.machine.agent_socket.take().map(PathBuf::from),
        };
        let questions = questions(hook).fuse();
        tokio::pin!(questions);
        let mut session = spawn_ssh_add(&self.machine.target, &asking)
            .map_err(|error| connect(error.to_string()))?;
        let stderr = session.take_stderr().expect("a session's is piped");
        let mut waiting: Option<LocalStream> = None;
        let mut more_replies = true;
        let answered = {
            let answered = read_message::<wire::SshReady>(&mut session);
            tokio::pin!(answered);
            loop {
                tokio::select! {
                    ready = &mut answered => break ready,
                    () = stderr.installing(), if self.stage == AddStage::Connect => {
                        self.now(AddStage::Install).await;
                    }
                    Some((text, reply_to)) = questions.next(), if waiting.is_none() => {
                        waiting = Some(reply_to);
                        // ssh asks for an answer it would show in one place.
                        let secret = !text.contains("(yes/no");
                        self.tell(News::Question(wire::SshQuestion { text, secret })).await;
                    }
                    reply = replies.message(), if more_replies => match reply {
                        Ok(Some(reply)) => {
                            if let Some(mut to) = waiting.take() {
                                // ssh that gave up meanwhile says so itself.
                                let _ = write_message(&mut to, &reply).await;
                            }
                        }
                        _ => more_replies = false,
                    },
                }
            }
        };
        match answered {
            Ok(ready) => Ok((session, stderr, ready)),
            // What came was no message of amux's: the shell there wrote
            // something first.
            Err(SshError::TooLong { .. } | SshError::Decode(_)) => Err(Failed::at(
                self.stage,
                "The shell there prints something when SSH runs a command. Keep its startup \
                 files quiet for shells nobody types at, then try again.",
            )),
            Err(SshError::Io(_)) => Err(self.cut_short(session, stderr).await),
        }
    }

    /// Why the session ended before it was done.
    async fn cut_short(&self, mut session: CommandIo, stderr: CommandStderr) -> Failed {
        let ended = tokio::time::timeout(EXIT_PATIENCE, session.ended())
            .await
            .ok()
            .flatten();
        let mut message = stderr.last_line().await;
        if message.is_empty() {
            message = "the connection to it ended".to_owned();
        }
        Failed {
            stage: self.stage,
            reason: if ended == Some(UNKNOWN_COMMAND) {
                AddFailure::TooOld
            } else {
                AddFailure::Unspecified
            },
            message,
        }
    }
}

/// The program ssh runs to ask its person something, and the socket it
/// brings the question to, in a directory only this user can read.
struct Hook {
    dir: PathBuf,
    program: PathBuf,
    listener: LocalListener,
}

impl Hook {
    /// The ssh on Windows runs no shell script, so there a machine that
    /// wants a password refuses.
    fn open(amux: &Path) -> std::io::Result<Hook> {
        let dir = std::env::temp_dir().join(format!("amux-ask-{}", uuid::Uuid::new_v4().simple()));
        os::fs::create_private_dir(&dir)?;
        let socket = dir.join("ask.sock");
        let program = dir.join("ask");
        std::fs::write(
            &program,
            format!(
                "#!/bin/sh\nexec {} internal ssh-ask {} -- \"$1\"\n",
                quoted(amux),
                quoted(&socket)
            ),
        )?;
        os::fs::make_executable(&program)?;
        Ok(Hook {
            listener: LocalListener::bind(&socket)?,
            dir,
            program,
        })
    }
}

impl Drop for Hook {
    fn drop(&mut self) {
        agent_dir::local_socket::forget_short_addresses(&self.dir);
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// What ssh asks, each question with where its reply goes.
fn questions(hook: Hook) -> impl Stream<Item = (String, LocalStream)> {
    futures_util::stream::unfold(hook, async |mut hook| {
        loop {
            let Ok(mut stream) = hook.listener.accept().await else {
                continue;
            };
            // One that went away before it asked anything is not waiting.
            if let Ok(question) = read_message::<wire::SshQuestion>(&mut stream).await {
                return Some(((question.text.trim().to_owned(), stream), hook));
            }
        }
    })
}

/// `path` as one word of a shell's.
fn quoted(path: &Path) -> String {
    format!("'{}'", path.display().to_string().replace('\'', r"'\''"))
}

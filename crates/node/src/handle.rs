//! A host as the code behind its services sees it.
//!
//! A service's rules (whether opening a review takes a snapshot, what a
//! folder lists) ask little of the host they run on: its core, its store,
//! where its files are, and the time. [`Host`] is that much and no more. A
//! [`ProfileRuntime`] is one in the node; a test implements it over a core
//! it steps itself and calls the same functions the node's services call.
//!
//! So that such a test needs no runtime and no network, a function taking a
//! [`Host`] speaks `wire`'s types, its errors included, and finishes
//! without a tokio runtime as long as the host's answers do: it spawns and
//! times nothing itself, and hands blocking work to [`os::task`] and
//! programs to [`os::process::finished`], which do it on the calling thread
//! when no runtime is about. What belongs to a connection, who the caller
//! is and how far ahead of it an answer is made, stays with the service
//! (`crate::api`).

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;

use daemon_core::payload::{CallError, ClientRequest, Response, Status};
use futures_util::Stream;
use store::{Sqlite, StoreError};
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::HostId;
use crate::driver::{Ask, Delivered};
use crate::runtime::{AgentId, ProfileRuntime};

/// The host a call is answered on.
///
/// Its futures are not promised to be `Send`, since a test's host may be
/// used from one thread alone; the node's are.
pub trait Host {
    fn id(&self) -> HostId;

    /// The host `host` as a person knows it: this one by its own name,
    /// another by the name it was paired under.
    fn name_of(&self, host: HostId) -> String;

    /// Whether this host runs agents at all: a phone does not.
    fn runs_agents(&self) -> bool;

    fn roots(&self) -> &Roots;

    /// The time, in milliseconds since 1970.
    fn now_ms(&self) -> i64;

    /// An id nothing else has.
    fn new_id(&self) -> Uuid;

    /// Asks this host's core and waits for the one answer. None when the
    /// call ended cleanly without one, as a delete's does; an error once
    /// the core has stopped.
    fn ask(
        &self,
        request: ClientRequest,
    ) -> impl Future<Output = Result<Option<Response>, CallError>>;

    /// Reads the store between two of the core's steps.
    fn read<T: Send + 'static>(
        &self,
        read: impl FnOnce(&Sqlite) -> Result<T, StoreError> + Send + 'static,
    ) -> impl Future<Output = Result<T, StoreError>>;
}

/// Where a host's files are.
#[derive(Clone, Debug)]
pub struct Roots {
    /// Holds each own agent's directory, by its id: its journal, its specs,
    /// its blobs and its review's snapshots.
    pub agents: PathBuf,
    /// The person's home; none on a system with no home.
    pub home: Option<PathBuf>,
}

impl Roots {
    /// The directory of this host's own agent `id`.
    pub fn agent(&self, id: AgentId) -> PathBuf {
        self.agents.join(id.to_string())
    }
}

/// An answer that comes in parts. Nothing is worked out ahead of whoever
/// reads it, and dropping it ends the work.
pub type Parts<T> = Pin<Box<dyn Stream<Item = Result<T, wire::Error>> + Send>>;

/// The parts `make` sends, made as they are read.
pub(crate) fn parts<T, F>(
    make: impl FnOnce(mpsc::Sender<Result<T, wire::Error>>) -> F + 'static,
) -> Parts<T>
where
    T: Send + 'static,
    F: Future<Output = ()> + Send + 'static,
{
    Box::pin(worked_out(make))
}

/// [`parts`] for work that may stay on one thread, and whose parts then
/// must too.
pub fn worked_out<T, F: Future<Output = ()>>(
    make: impl FnOnce(mpsc::Sender<Result<T, wire::Error>>) -> F,
) -> impl Stream<Item = Result<T, wire::Error>> {
    let (send, mut sent) = mpsc::channel(1);
    let mut making = Some(Box::pin(make(send)));
    futures_util::stream::poll_fn(move |cx| {
        if let Some(work) = &mut making
            && work.as_mut().poll(cx).is_ready()
        {
            making = None;
        }
        sent.poll_recv(cx)
    })
}

impl Host for ProfileRuntime {
    fn id(&self) -> HostId {
        self.host()
    }

    fn name_of(&self, host: HostId) -> String {
        match self.edge() {
            Some(edge) if host == self.host() => edge.host_name(),
            None if host == self.host() => "this host".to_owned(),
            _ => self.host_name(host),
        }
    }

    fn runs_agents(&self) -> bool {
        self.edge().is_none_or(|edge| edge.runs_agents())
    }

    fn roots(&self) -> &Roots {
        self.own_roots()
    }

    fn now_ms(&self) -> i64 {
        self.clock().now_ms()
    }

    fn new_id(&self) -> Uuid {
        Uuid::new_v4()
    }

    async fn ask(&self, request: ClientRequest) -> Result<Option<Response>, CallError> {
        let mut answers = self.driver().call(Ask::Ready(request), 1).await;
        let answer = match answers.next().await {
            Some(Delivered::Answer(answer)) => answer,
            Some(Delivered::End(Status::Failed(error))) => return Err(error),
            Some(Delivered::End(Status::Ok)) => return Ok(None),
            None => {
                return Err(CallError::Store(
                    "the profile is no longer running".to_owned(),
                ));
            }
        };
        // Its end follows its answer at once; taken, so letting the call go
        // tells the core nothing.
        let _ = answers.next().await;
        Ok(Some(answer))
    }

    async fn read<T: Send + 'static>(
        &self,
        read: impl FnOnce(&Sqlite) -> Result<T, StoreError> + Send + 'static,
    ) -> Result<T, StoreError> {
        self.read_rows(read).await
    }
}

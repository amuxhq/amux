//! What the driver carries for the core's pairing and trust: the pairing
//! streams in both directions, the trust store and the asks as the core last
//! published them, and the work that follows a trust change on the
//! connections.
//!
//! Every decision is the core's. A carrier here reads a stream's messages
//! into [`Input::PairingMessage`], writes each [`Output::Pair`] to it, and
//! ends it as [`Output::PairEnded`] says.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use daemon_core::pairing::{Asking, Opened, PairFailure, PairingEvent, PairingStatus};
use daemon_core::payload::{CallError, ClientRequest, PairMessage, Response, Status};
use daemon_core::{Input, PairingId};
use futures_util::{Stream, stream};
use link_layer::trust::{Reachability, SharedTrustStore};
use tokio::sync::{mpsc, oneshot, watch};
use wire::pairing_error::Reason;

use super::calls::Delivered;
use super::{Ask, Driver};

/// One pairing stream the driver carries for the core.
pub(crate) enum Carrier {
    /// A device asking this host: the replies go back on its stream.
    Asked(mpsc::UnboundedSender<Result<PairMessage, tonic::Status>>),
    /// This host asking a device, and whoever waits to hear why it came to
    /// nothing.
    Asker {
        out: mpsc::UnboundedSender<PairMessage>,
        failed: oneshot::Sender<PairFailure>,
    },
}

/// The pairing streams under way, by conversation.
#[derive(Default)]
pub(crate) struct Carriers {
    next: AtomicU64,
    open: Mutex<HashMap<PairingId, Carrier>>,
}

impl Carriers {
    fn mint(&self) -> PairingId {
        PairingId(self.next.fetch_add(1, Ordering::Relaxed) + 1)
    }

    /// Carries `message` on the conversation's stream.
    pub(crate) fn send(&self, session: PairingId, message: PairMessage) {
        match self.open.lock().unwrap().get(&session) {
            Some(Carrier::Asked(out)) => {
                let _ = out.send(Ok(message));
            }
            Some(Carrier::Asker { out, .. }) => {
                let _ = out.send(message);
            }
            None => {}
        }
    }

    /// Ends the conversation's stream, with `failure` as its status.
    pub(crate) fn end(&self, session: PairingId, failure: Option<PairFailure>) {
        let Some(carrier) = self.open.lock().unwrap().remove(&session) else {
            return;
        };
        let Some(failure) = failure else {
            return;
        };
        match carrier {
            Carrier::Asked(out) => {
                let _ = out.send(Err(status(&failure)));
            }
            Carrier::Asker { failed, .. } => {
                let _ = failed.send(failure);
            }
        }
    }

    /// Lets go of every stream: the profile is stopping.
    pub(crate) fn end_all(&self) {
        self.open.lock().unwrap().clear();
    }
}

/// Why a pairing came to nothing, as a status says it, to the other device
/// and to this one's clients: its reason rides in the details as a
/// `PairingError`, so nobody reads the words to tell one from another.
pub(crate) fn status(failure: &PairFailure) -> tonic::Status {
    use wire::{ErrorCode, ErrorReason};
    let message = failure.detail.clone();
    let code = match failure.reason {
        Reason::Unreachable => {
            return with_reason(
                wire::Error::because(ErrorReason::HostUnreachable, message),
                failure,
            );
        }
        Reason::NeedsPro => {
            return with_reason(
                wire::Error::because(ErrorReason::PaymentRequired, message),
                failure,
            );
        }
        Reason::ProtocolViolation | Reason::SelfPairing => ErrorCode::InvalidArgument,
        Reason::Declined | Reason::BadInvitation | Reason::NotAdmitted => {
            ErrorCode::PermissionDenied
        }
        Reason::Busy | Reason::Resting => ErrorCode::ResourceExhausted,
        Reason::Crossed | Reason::Withdrawn => ErrorCode::Aborted,
        Reason::Timeout => ErrorCode::DeadlineExceeded,
        Reason::AlreadyPaired | Reason::TooOld => ErrorCode::FailedPrecondition,
        Reason::Unspecified => ErrorCode::Internal,
    };
    with_reason(wire::Error::new(code, message), failure)
}

fn with_reason(error: wire::Error, failure: &PairFailure) -> tonic::Status {
    crate::grpc::status(error.with_detail(&wire::PairingError {
        reason: failure.reason as i32,
        detail: failure.detail.clone(),
        wait_ms: failure.wait_ms,
    }))
}

/// A carrier's status, as the core reads a refusal. A status that says no
/// reason is the connection's own.
fn failure(status: &tonic::Status) -> PairFailure {
    link_layer::net_error::from_status(status)
        .and_then(|error| error.detail::<wire::PairingError>())
        .map_or_else(
            || PairFailure::new(Reason::Unspecified, status.message()),
            |error| PairFailure {
                reason: error.reason(),
                detail: error.detail,
                wait_ms: error.wait_ms,
            },
        )
}

/// A failure as analytics counts it.
pub(crate) fn counted_as(reason: Reason) -> analytics::PairingFailure {
    use analytics::PairingFailure as Counted;
    match reason {
        Reason::Declined => Counted::Declined,
        Reason::Busy | Reason::Resting | Reason::Crossed => Counted::Busy,
        Reason::Timeout => Counted::TimedOut,
        Reason::SelfPairing => Counted::SelfPairing,
        Reason::AlreadyPaired => Counted::AlreadyPaired,
        Reason::BadInvitation => Counted::BadInvitation,
        Reason::Withdrawn => Counted::Abandoned,
        Reason::Unreachable | Reason::NotAdmitted => Counted::Unreachable,
        Reason::NeedsPro => Counted::NeedsPro,
        Reason::TooOld => Counted::TooOld,
        Reason::Unspecified | Reason::ProtocolViolation => Counted::Other,
    }
}

/// What crosses a pairing stream, either way: the step it holds.
trait Holds {
    fn message(self) -> Option<PairMessage>;
}

impl Holds for wire::PairRequest {
    fn message(self) -> Option<PairMessage> {
        self.message
    }
}

impl Holds for wire::PairResponse {
    fn message(self) -> Option<PairMessage> {
        self.message
    }
}

/// Reads a pairing stream's messages into the core until it ends. A
/// message holding no step says nothing the core could read, and is dropped
/// as one it does not know would be.
fn read_into_core<T: Holds + Send + 'static>(
    inputs: super::WeakFeed,
    session: PairingId,
    mut inbound: tonic::Streaming<T>,
) {
    tokio::spawn(async move {
        let status = loop {
            match inbound.message().await {
                Ok(Some(held)) => {
                    if let Some(message) = held.message() {
                        super::feed(&inputs, Input::PairingMessage { session, message }).await
                    }
                }
                Ok(None) => break None,
                Err(status) => break Some(failure(&status)),
            }
        };
        super::feed(&inputs, Input::PairingClosed { session, status }).await;
    });
}

impl Driver {
    /// The trust store as the core last published it.
    pub(crate) fn trust(&self) -> SharedTrustStore {
        self.trust.clone()
    }

    /// The ask waiting here and whether a code is on show, now and on every
    /// change, as the core says it.
    pub(crate) fn pairing_status(&self) -> watch::Receiver<PairingStatus> {
        self.asks.subscribe()
    }

    /// Hands a unary call to the core and waits for its answer: what it
    /// answered, if anything, or why it failed.
    pub(crate) async fn ask(&self, request: ClientRequest) -> Result<Option<Response>, CallError> {
        let mut answers = self.call(Ask::Ready(request), 1).await;
        let answered = match answers.next().await {
            Some(Delivered::Answer(response)) => Some(response),
            Some(Delivered::End(Status::Ok)) => return Ok(None),
            Some(Delivered::End(Status::Failed(error))) => return Err(error),
            None => return Err(CallError::Store("the profile is no longer running".into())),
        };
        let _ = answers.next().await;
        Ok(answered)
    }

    /// Carries the stream of a device asking to pair: the core answers on the
    /// stream returned. `admitted` says whether asks are taken from where it
    /// comes from.
    pub(crate) async fn respond(
        &self,
        local: wire::PairingIdentity,
        reachability: Option<Reachability>,
        admitted: bool,
        inbound: tonic::Streaming<wire::PairRequest>,
    ) -> impl Stream<Item = Result<PairMessage, tonic::Status>> + Send + 'static {
        let session = self.pairings.mint();
        let (out, replies) = mpsc::unbounded_channel();
        self.pairings
            .open
            .lock()
            .unwrap()
            .insert(session, Carrier::Asked(out));
        self.feed(Input::PairingOpened {
            session,
            opened: Opened::Asked {
                local,
                reachability,
                admitted,
            },
        })
        .await;
        read_into_core(self.inputs.downgrade(), session, inbound);
        stream::unfold(replies, |mut replies| async move {
            replies.recv().await.map(|reply| (reply, replies))
        })
    }

    /// Asks the device at the far end of `channel` to pair, and returns only
    /// if that came to nothing, with why. What comes of it otherwise is told
    /// on the call the ask is made for; once it has told anything, this may
    /// be dropped and the conversation goes on.
    pub(crate) async fn ask_peer(
        &self,
        channel: tonic::transport::Channel,
        asking: Asking,
    ) -> PairFailure {
        let session = self.pairings.mint();
        let (out, outbound) = mpsc::unbounded_channel();
        let (failed, came_to) = oneshot::channel();
        self.pairings
            .open
            .lock()
            .unwrap()
            .insert(session, Carrier::Asker { out, failed });
        self.feed(Input::PairingOpened {
            session,
            opened: Opened::Asker(Box::new(asking)),
        })
        .await;
        let outbound = stream::unfold(outbound, |mut outbound| async move {
            outbound.recv().await.map(|message| {
                let request = wire::PairRequest {
                    message: Some(message),
                };
                (request, outbound)
            })
        });
        match wire::pairing_service_client::PairingServiceClient::new(channel)
            .pair(tonic::Request::new(outbound))
            .await
        {
            Ok(inbound) => read_into_core(self.inputs.downgrade(), session, inbound.into_inner()),
            Err(status) => {
                self.feed(Input::PairingClosed {
                    session,
                    status: Some(failure(&status)),
                })
                .await
            }
        }
        came_to.await.unwrap_or_else(|_| {
            PairFailure::new(Reason::Unspecified, "the profile is no longer running")
        })
    }
}

/// Records what a pairing did: one line in the daemon's log, and the
/// analytics events.
pub(crate) fn record(event: &PairingEvent, analytics: &analytics::Analytics) {
    use daemon_core::pairing::{Method, Outcome, Role};

    let method = match event.method {
        Method::Ask => analytics::Method::Ask,
        Method::Invitation => analytics::Method::Invitation,
        Method::Ssh => analytics::Method::Ssh,
        Method::Introduction => analytics::Method::Introduction,
    };
    let role = match event.role {
        Role::Asked => analytics::Role::Offerer,
        Role::Asker => analytics::Role::Joiner,
    };
    // The side that asks, and the one that shows a code, counted a start when
    // its person pressed the button. The side that is asked, the SSH one and
    // the one a device is introduced to hear of a pairing only as it
    // happens, so theirs is counted here.
    if matches!(
        (event.role, event.method),
        (Role::Asked, Method::Ask) | (_, Method::Ssh | Method::Introduction)
    ) {
        analytics.record(analytics::Event::PairingStarted { role, method });
    }
    match &event.outcome {
        Outcome::Failed(failure) => {
            tracing::warn!(
                role = ?event.role,
                method = ?event.method,
                reason = ?failure.reason,
                detail = %failure.detail,
                "a pairing failed"
            );
            analytics.record(analytics::Event::PairingFailed {
                role,
                method,
                reason: counted_as(failure.reason),
            });
        }
        Outcome::Succeeded { host } => {
            let remote_host = uuid::Uuid::from_bytes(host.0);
            tracing::info!(
                role = ?event.role,
                method = ?event.method,
                host = %remote_host,
                "paired"
            );
            analytics.record(analytics::Event::PairingSucceeded {
                role,
                method,
                remote_host,
            });
        }
    }
}

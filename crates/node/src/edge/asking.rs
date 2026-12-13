//! Asking a device to pair, and inviting one with a code: what a client
//! holds open while its person decides. The exchange, the number and every
//! trust change are the profile core's; what is here is dialling the device,
//! at its addresses and then through the hosts that reach it, and saying the
//! core's news on the client's stream. A client that lets go of its stream
//! withdraws what it started.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use daemon_core::pairing::{
    Asking, INVITATION_SECRET_LEN, PairFailure, PairNews, PairOthers, STEP_MS,
};
use daemon_core::payload::{CallError, ClientRequest, Response, Status as Ended};
use daemon_core::reach::PairingDial;
use futures_util::Stream;
use link_layer::trust::Reachability;
use tokio::sync::mpsc;
use tonic::Status;
use uuid::Uuid;
use wire::pairing_error::Reason;
use wire::{ask_to_pair_response, invite_response};

use super::Edge;
use super::admin::{core_status, host_from_bytes};
use crate::driver::{Answers, Ask, Delivered, pairing};
use crate::runtime::ProfileRuntime;
use crate::services::LocalPairingIdentity;

/// Answers a client has not yet read: an ask tells it a handful of things.
const ROOM: usize = 16;

/// The device an ask is for, as the client named it.
struct Target {
    host: Option<daemon_core::HostId>,
    addrs: Vec<SocketAddr>,
    secret: Option<Vec<u8>>,
}

impl Target {
    fn read(request: wire::AskToPairRequest) -> Result<Target, Status> {
        use wire::ask_to_pair_request::Of;
        match request.of {
            Some(Of::Link(link)) => {
                let invitation = link_layer::pairing::qr::parse_pair_link(&link)
                    .map_err(|error| Status::invalid_argument(error.to_string()))?;
                Ok(Target {
                    host: Some(daemon_core::HostId(*invitation.host_id.as_bytes())),
                    addrs: invitation.dial_addrs(),
                    secret: Some(invitation.secret.to_vec()),
                })
            }
            Some(Of::HostId(host)) => Ok(Target {
                host: Some(daemon_core::HostId(
                    *host_from_bytes("host_id", &host)?.as_bytes(),
                )),
                addrs: Vec::new(),
                secret: None,
            }),
            Some(Of::Addr(addr)) => Ok(Target {
                host: None,
                addrs: vec![addr.parse().map_err(|_| {
                    Status::invalid_argument(format!("{addr} is not an address and a port"))
                })?],
                secret: None,
            }),
            None => Err(Status::invalid_argument(
                "name a device, an address or a link",
            )),
        }
    }
}

/// What the core said next on a call.
enum News {
    Told(PairNews),
    Over(Result<(), PairFailure>),
}

async fn next(answers: &mut Answers) -> News {
    match answers.next().await {
        Some(Delivered::Answer(Response::Pairing(news))) => News::Told(news),
        Some(Delivered::End(Ended::Ok)) => News::Over(Ok(())),
        Some(Delivered::End(Ended::Failed(CallError::Pairing(failure)))) => {
            News::Over(Err(failure))
        }
        other => {
            tracing::warn!(
                ?other,
                "the core answered a pairing call with something else"
            );
            News::Over(Err(stopping()))
        }
    }
}

fn stopping() -> PairFailure {
    PairFailure::new(Reason::Unspecified, "the profile is stopping")
}

pub(crate) fn wire_others(others: PairOthers) -> wire::PairOthers {
    wire::PairOthers {
        names: others.names,
        on: others.on,
    }
}

fn wire_peer(identity: &wire::PairingIdentity) -> wire::PairPeer {
    wire::PairPeer {
        host_id: identity.host_id.clone(),
        name: identity.name.clone(),
        platform: identity.platform,
    }
}

impl Edge {
    /// Asks a device to pair: the number to compare once it answered, then
    /// the peer once both sides said yes; or why not, as the stream's end.
    pub async fn ask_to_pair(
        self: &Arc<Self>,
        request: wire::AskToPairRequest,
    ) -> Result<impl Stream<Item = Result<wire::AskToPairResponse, Status>> + use<>, Status> {
        let target = Target::read(request)?;
        let runtime = self.profile()?;
        let method = match target.secret {
            Some(_) => analytics::Method::Invitation,
            None => analytics::Method::Ask,
        };
        self.analytics.record(analytics::Event::PairingStarted {
            role: analytics::Role::Joiner,
            method,
        });
        let (events, received) = mpsc::channel(ROOM);
        let edge = self.clone();
        tokio::spawn(async move {
            let asked = async {
                if let Err((failure, counted)) = edge.run_ask(&runtime, target, &events).await {
                    if !counted {
                        edge.analytics.record(analytics::Event::PairingFailed {
                            role: analytics::Role::Joiner,
                            method,
                            reason: pairing::counted_as(failure.reason),
                        });
                    }
                    let _ = events.send(Err(pairing::status(&failure))).await;
                }
            };
            // The client letting go drops the core's call with it, which
            // withdraws the ask.
            tokio::select! {
                () = asked => {}
                () = events.closed() => {}
            }
        });
        Ok(receiving(received))
    }

    /// Runs one ask to its end. A failure says whether the core already
    /// counted it: it counts the ones people saw a number for.
    async fn run_ask(
        self: &Arc<Self>,
        runtime: &Arc<ProfileRuntime>,
        target: Target,
        events: &mpsc::Sender<Result<wire::AskToPairResponse, Status>>,
    ) -> Result<(), (PairFailure, bool)> {
        let unseen = |failure| (failure, false);
        if target.host == Some(daemon_core::HostId(*self.host_id().as_bytes())) {
            return Err(unseen(PairFailure::self_pairing()));
        }
        let mut answers = runtime
            .driver()
            .call(
                Ask::Ready(ClientRequest::AskToPair {
                    host: target.host,
                    addrs: target.addrs.clone(),
                }),
                ROOM,
            )
            .await;
        let call = answers.call();
        let mut told = match next(&mut answers).await {
            News::Told(PairNews::Dial(plan)) => self
                .dial_until_answered(runtime, call, &plan, &target, &mut answers)
                .await
                .map_err(unseen)?,
            told => told,
        };
        loop {
            let news = match told {
                News::Told(PairNews::Compare {
                    token,
                    peer,
                    number,
                    others,
                }) => ask_to_pair_response::News::Compare(wire::PairCompare {
                    token,
                    peer: Some(wire_peer(&peer)),
                    number,
                    others: Some(wire_others(others)),
                }),
                News::Told(PairNews::Paired(host)) => {
                    let peer = self.peer_entry(&host.0).map_err(|_| (stopping(), true))?;
                    ask_to_pair_response::News::Paired(peer)
                }
                News::Told(
                    PairNews::Dial(_)
                    | PairNews::Joining(_)
                    | PairNews::Left
                    | PairNews::Showing(_),
                ) => {
                    told = next(&mut answers).await;
                    continue;
                }
                News::Over(Ok(())) => return Ok(()),
                News::Over(Err(failure)) => return Err((failure, true)),
            };
            let _ = events
                .send(Ok(wire::AskToPairResponse { news: Some(news) }))
                .await;
            told = next(&mut answers).await;
        }
    }

    /// Dials the device until its ask is on both screens, on a connection of
    /// this host's or on one the device made meanwhile, asking here too.
    /// A device that has only just ended an ask says how long it rests, and
    /// that is waited out once; nothing else is tried twice.
    async fn dial_until_answered(
        self: &Arc<Self>,
        runtime: &Arc<ProfileRuntime>,
        call: daemon_core::CallId,
        plan: &PairingDial,
        target: &Target,
        answers: &mut Answers,
    ) -> Result<News, PairFailure> {
        let mut rested = false;
        loop {
            let failure = tokio::select! {
                biased;
                news = next(answers) => return Ok(news),
                failure = self.dial_once(runtime, call, plan, target) => failure,
            };
            let wait = match failure.reason {
                // Its ask stands, and is on its way here.
                Reason::Crossed => Duration::from_millis(STEP_MS),
                Reason::Resting if !rested => Duration::from_millis(failure.wait_ms),
                _ => return Err(failure),
            };
            if let Ok(news) = tokio::time::timeout(wait, next(answers)).await {
                return Ok(news);
            }
            if failure.reason == Reason::Crossed {
                return Err(PairFailure::new(
                    Reason::Unreachable,
                    "the device was asking too, and its ask did not arrive",
                ));
            }
            rested = true;
        }
    }

    /// Asks at each address that answers and then through each host that
    /// reaches the device, until one has an answer from it. Returns only
    /// when none has: why, in the words most worth a person's reading.
    async fn dial_once(
        self: &Arc<Self>,
        runtime: &Arc<ProfileRuntime>,
        call: daemon_core::CallId,
        plan: &PairingDial,
        target: &Target,
    ) -> PairFailure {
        let asking = |reachability| Asking {
            call,
            local: LocalPairingIdentity::from_device_identity(&self.identity)
                .named(&self.host_name()),
            secret: target.secret.clone().map(daemon_core::pairing::Secret),
            reachability,
        };
        let mut missed = Missed::default();
        let mut dials = PairingDials::start(&self.quic_endpoint, plan);
        while let Some((addr, dial)) = dials.next().await {
            let dial = match dial {
                Ok(dial) => dial,
                Err(failure) => {
                    missed.note(failure);
                    continue;
                }
            };
            let failure = runtime
                .driver()
                .ask_peer(
                    dial.channel.clone(),
                    asking(Some(Reachability::Direct { addrs: vec![addr] })),
                )
                .await;
            let failure = dial.refusal().as_ref().map_or(failure, dial_failure);
            if !Missed::may_try_elsewhere(&failure) {
                return failure;
            }
            missed.note(failure);
        }
        // No address answered: every neighbor announcing the host is tried,
        // paired hosts first, since they forward on any plan and the cloud
        // relay only on a paid one.
        let forwarders = target.host.map(|_| plan.forwarders.as_slice());
        for &(forwarder, relay) in forwarders.unwrap_or_default() {
            let host = Uuid::from_bytes(target.host.expect("forwarders are to a host").0);
            let forwarder = link_layer::routing::host_from_core(forwarder);
            let deadline = Duration::from_millis(plan.deadline_ms);
            let dial = match self
                .connections
                .pairing_channel_through(host, forwarder, deadline)
                .await
            {
                Ok(dial) => dial,
                Err(link_layer::link::ChannelError::Refused(
                    wire::ForwardRefusal::PaymentRequired,
                )) => {
                    missed.note(PairFailure::new(
                        Reason::NeedsPro,
                        "only the relay reaches the device, and this account's free plan \
                         carries no connection between devices",
                    ));
                    continue;
                }
                Err(error) => {
                    missed.note(PairFailure::new(Reason::Unreachable, error.to_string()));
                    continue;
                }
            };
            let failure = runtime
                .driver()
                .ask_peer(
                    dial.channel.clone(),
                    asking(relay.then_some(Reachability::Cloud)),
                )
                .await;
            let failure = dial.refusal().as_ref().map_or(failure, dial_failure);
            if !Missed::may_try_elsewhere(&failure) {
                return failure;
            }
            missed.note(failure);
        }
        missed.worst()
    }

    /// Shows a code: the link, then who scans it and who paired by it. The
    /// code works for as long as the stream is held, and once unless it is
    /// reusable.
    pub async fn invite(
        self: &Arc<Self>,
        request: wire::InviteRequest,
    ) -> Result<impl Stream<Item = Result<wire::InviteResponse, Status>> + use<>, Status> {
        let secret: [u8; INVITATION_SECRET_LEN] = match request.secret {
            None => crate::driver::entropy(),
            // A secret somebody keeps is for a link that must go on working
            // across restarts, and only as random as it was made.
            Some(_) if !request.reusable => {
                return Err(Status::invalid_argument(
                    "only a reusable invitation takes a secret of its own",
                ));
            }
            Some(secret) => secret.try_into().map_err(|_| {
                Status::invalid_argument(format!(
                    "an invitation's secret is {INVITATION_SECRET_LEN} random bytes"
                ))
            })?,
        };
        let runtime = self.profile()?;
        self.reachability.requery();
        let (port, addrs) = self.invitation_reach();
        let invitation = link_layer::pairing::qr::QrPairingPayload {
            host_id: self.host_id(),
            secret,
            port,
            addrs,
            name: self.host_name(),
        };
        let mut open = wire::Invitation {
            link: link_layer::pairing::qr::qr_link(&self.pairing_page_cloud(), &invitation),
            addrs: self
                .pairing_addrs()
                .iter()
                .map(ToString::to_string)
                .collect(),
            others: None,
        };
        let mut answers = runtime
            .driver()
            .call(
                Ask::Ready(ClientRequest::Invite {
                    secret: daemon_core::pairing::Secret(secret.to_vec()),
                    reusable: request.reusable,
                    introduce: request.introduce,
                }),
                ROOM,
            )
            .await;
        let News::Told(PairNews::Showing(others)) = next(&mut answers).await else {
            return Err(pairing::status(&stopping()));
        };
        open.others = Some(wire_others(others));
        self.analytics.record(analytics::Event::PairingStarted {
            role: analytics::Role::Offerer,
            method: analytics::Method::Invitation,
        });
        let (events, received) = mpsc::channel(ROOM);
        let edge = self.clone();
        tokio::spawn(async move {
            let showing = async {
                let mut news = invite_response::News::Open(open.clone());
                loop {
                    let _ = events
                        .send(Ok(wire::InviteResponse { news: Some(news) }))
                        .await;
                    news = loop {
                        match next(&mut answers).await {
                            News::Told(PairNews::Joining(peer)) => {
                                break invite_response::News::Joining(wire_peer(&peer));
                            }
                            // It is shown again, as it was.
                            News::Told(PairNews::Left) => {
                                break invite_response::News::Open(open.clone());
                            }
                            News::Told(PairNews::Paired(host)) => {
                                if let Ok(peer) = edge.peer_entry(&host.0) {
                                    break invite_response::News::Paired(peer);
                                }
                            }
                            News::Told(_) => {}
                            News::Over(Ok(())) => return,
                            News::Over(Err(failure)) => {
                                let _ = events.send(Err(pairing::status(&failure))).await;
                                return;
                            }
                        }
                    };
                }
            };
            tokio::select! {
                () = showing => {}
                () = events.closed() => {}
            }
        });
        Ok(receiving(received))
    }

    /// Answers the ask `token` names, on either side of it. A yes returns
    /// once the two are paired, or are not going to be.
    pub async fn answer_ask(
        &self,
        token: Vec<u8>,
        press: daemon_core::pairing::Press,
    ) -> Result<(), Status> {
        self.profile()?
            .driver()
            .ask(ClientRequest::AnswerAsk { token, press })
            .await
            .map_err(core_status)?;
        Ok(())
    }
}

/// What the ways to a device that came to nothing said.
#[derive(Default)]
struct Missed(Vec<PairFailure>);

impl Missed {
    /// Whether the next address or host may still reach the device: this one
    /// had no answer from it. Anything the device itself said is its answer.
    fn may_try_elsewhere(failure: &PairFailure) -> bool {
        matches!(
            failure.reason,
            Reason::Unspecified
                | Reason::Unreachable
                | Reason::NotAdmitted
                | Reason::BadInvitation
                | Reason::TooOld
        )
    }

    fn note(&mut self, failure: PairFailure) {
        tracing::info!(reason = ?failure.reason, detail = %failure.detail, "one way to a device to pair with failed");
        self.0.push(failure);
    }

    /// The failure a person can act on, if there is one.
    fn worst(self) -> PairFailure {
        let of = |reason| self.0.iter().find(|failure| failure.reason == reason);
        let telling = [Reason::BadInvitation, Reason::TooOld, Reason::NeedsPro]
            .into_iter()
            .find_map(of);
        telling.cloned().unwrap_or_else(|| {
            PairFailure::new(Reason::Unreachable, "nothing answered at any address")
        })
    }
}

/// What a dial that the device refused, or that failed, says of it.
fn dial_failure(error: &link_layer::transport::TransportError) -> PairFailure {
    use link_layer::transport::TransportError;
    let reason = match error {
        TransportError::AsksNotTakenHere => Reason::NotAdmitted,
        TransportError::TooOldToAsk => Reason::TooOld,
        TransportError::Io(_) | TransportError::Config(_) => Reason::Unreachable,
    };
    PairFailure::new(reason, error.to_string())
}

/// The pairing dials of one plan, all at once, handed out in the order the
/// plan prefers: an address that answered waits while any earlier one is
/// still within its short try.
struct PairingDials {
    dials: futures_util::stream::FuturesUnordered<
        futures_util::future::BoxFuture<
            'static,
            (
                usize,
                Result<link_layer::transport::PairingQuic, PairFailure>,
            ),
        >,
    >,
    addrs: Vec<SocketAddr>,
    /// What each dial came to, until it is handed out: none while it runs.
    ended: Vec<Option<Result<link_layer::transport::PairingQuic, PairFailure>>>,
    handed: Vec<bool>,
    preferred_until: tokio::time::Instant,
}

impl PairingDials {
    fn start(
        endpoint: &link_layer::link::LinkEndpoint,
        plan: &daemon_core::reach::PairingDial,
    ) -> Self {
        let deadline = Duration::from_millis(plan.deadline_ms);
        let dials = plan
            .addrs
            .iter()
            .enumerate()
            .map(|(index, &(addr, _))| {
                let endpoint = endpoint.clone();
                Box::pin(async move {
                    let dial = match tokio::time::timeout(
                        deadline,
                        link_layer::transport::pairing_quic_channel(&endpoint, addr),
                    )
                    .await
                    {
                        Ok(Ok(dial)) => Ok(dial),
                        Ok(Err(error)) => Err(dial_failure(&error)),
                        Err(_) => Err(PairFailure::new(
                            Reason::Unreachable,
                            format!("nothing answered at {addr}"),
                        )),
                    };
                    (index, dial)
                }) as futures_util::future::BoxFuture<'static, _>
            })
            .collect();
        let count = plan.addrs.len();
        Self {
            dials,
            addrs: plan.addrs.iter().map(|(addr, _)| *addr).collect(),
            ended: (0..count).map(|_| None).collect(),
            handed: vec![false; count],
            preferred_until: tokio::time::Instant::now() + Duration::from_millis(plan.short_try_ms),
        }
    }

    /// The next dial to take, with its address; none once every one is
    /// handed out.
    async fn next(
        &mut self,
    ) -> Option<(
        SocketAddr,
        Result<link_layer::transport::PairingQuic, PairFailure>,
    )> {
        use futures_util::StreamExt as _;
        loop {
            if let Some(index) = self.ready() {
                self.handed[index] = true;
                let dial = self.ended[index].take().expect("an ended dial");
                return Some((self.addrs[index], dial));
            }
            if self.handed.iter().all(|handed| *handed) {
                return None;
            }
            let preferring = tokio::time::sleep_until(self.preferred_until);
            tokio::select! {
                ended = self.dials.next() => {
                    let (index, dial) = ended?;
                    self.ended[index] = Some(dial);
                }
                () = preferring, if tokio::time::Instant::now() < self.preferred_until => {}
            }
        }
    }

    /// The first dial to hand out: the earliest that ended, once every
    /// earlier one has ended, failed, or had its short try.
    fn ready(&self) -> Option<usize> {
        let preferring = tokio::time::Instant::now() < self.preferred_until;
        for index in 0..self.addrs.len() {
            if self.handed[index] {
                continue;
            }
            match &self.ended[index] {
                // A failure is handed out at once: it says only that this
                // address is no way to the host.
                Some(_) => return Some(index),
                // Still dialling: a later answer waits for it while it is
                // within its short try.
                None if preferring => return None,
                None => continue,
            }
        }
        None
    }
}

/// A response stream of what arrives on `received`, ending when its sender
/// does.
fn receiving<T>(received: mpsc::Receiver<T>) -> impl Stream<Item = T> {
    futures_util::stream::unfold(received, |mut received| async move {
        received.recv().await.map(|item| (item, received))
    })
}

//! How two devices come to trust each other, and stop: what a client holds
//! open while its person decides, and what it asks of the devices a profile
//! is paired with.
//!
//! The exchange, the number and every trust change are the profile core's.
//! What is here is the order in which a device is dialled, at its addresses
//! and then through the hosts that reach it, what each way that failed is
//! worth telling a person, and the core's news as a client reads it. A
//! client that lets go of its stream withdraws what it started.
//!
//! It asks the device it runs on for a connection and for time to pass
//! ([`Pairs`]), and has neither of its own: the node's edge answers with
//! QUIC and tokio's clock, and a test with whatever it steps.

use std::future::{Future, poll_fn};
use std::net::{Ipv4Addr, SocketAddr};
use std::ops::Deref;
use std::pin::Pin;
use std::task::Poll;

use daemon_core::pairing::{
    Asking, INVITATION_SECRET_LEN, PairFailure, PairNews, PairOthers, Press, STEP_MS, Secret,
    WaitingAsk,
};
use daemon_core::payload::{CallError, ClientRequest, Response};
use daemon_core::reach::PairingDial;
use daemon_core::trust::{
    Reachability, Role, TrustChange, TrustChanged, TrustEntry, TrustError, TrustStore,
};
use daemon_core::{CallId, HostId};
use futures_util::future::MaybeDone;
use futures_util::{Stream, StreamExt as _};
use link_layer::pairing::qr::{QrPairingPayload, parse_pair_link, qr_link};
use tokio::sync::mpsc;
use uuid::Uuid;
use wire::pairing_error::Reason;
use wire::{ErrorCode, ErrorReason, ask_to_pair_response, invite_response};

use crate::grpc::wire_error;
use crate::handle::worked_out;
pub use crate::ssh_machines::Known;

/// A device that pairs with others, as the code here sees it.
///
/// Its futures are not promised to be `Send`, since a test's device may be
/// used from one thread alone; the node's are.
pub trait Pairs {
    /// What the core says to one call until it ends. Dropping it closes the
    /// call.
    type Answers: Stream<Item = Result<Response, CallError>> + Unpin;
    /// A connection to a device that is not paired yet, good for asking it.
    type Line;

    fn calls(&self, request: ClientRequest) -> impl Future<Output = (CallId, Self::Answers)>;

    /// Reads the devices it trusts, as its core last said them.
    fn trusted<R>(&self, read: impl FnOnce(&TrustStore) -> R) -> R;

    /// What a device that is being paired with is shown of this one.
    fn shown(&self) -> wire::PairingIdentity;

    /// Every address it tells the devices it pairs with.
    fn listed(&self) -> Vec<SocketAddr>;

    /// Where somebody who holds an invitation reaches it, looked up afresh.
    fn reached(&self) -> Reached;

    /// An invitation's secret nobody can guess.
    fn secret(&self) -> [u8; INVITATION_SECRET_LEN];

    fn dial(
        &self,
        addr: SocketAddr,
        within_ms: u64,
    ) -> impl Future<Output = Result<Self::Line, PairFailure>>;

    /// Reaches `host` through `forwarder`, which is linked with both.
    fn dial_through(
        &self,
        host: HostId,
        forwarder: HostId,
        within_ms: u64,
    ) -> impl Future<Output = Result<Self::Line, PairFailure>>;

    /// Asks the device at the far end of `line` to pair, and returns only
    /// if that came to nothing, with why. What comes of it otherwise is told
    /// on the call the ask is made for; once it has told anything, this may
    /// be dropped and the conversation goes on.
    fn ask_over(&self, line: Self::Line, asking: Asking) -> impl Future<Output = PairFailure>;

    /// The machines its person reaches over SSH, but for the ones `known`.
    fn over_ssh(&self, known: Known) -> impl Future<Output = Vec<wire::SshMachine>>;

    fn sleep(&self, ms: u64) -> impl Future<Output = ()>;

    /// Lets go of everything `host` has here now that it is unpaired: its
    /// links, each told why, and what its dials were given.
    fn let_go(&self, host: HostId) -> impl Future<Output = ()>;

    fn count(&self, _event: analytics::Event) {}
}

/// Where a device is reached by who holds its invitation.
pub struct Reached {
    /// The cloud whose pairing page a link opens.
    pub page: String,
    /// What the link itself names to dial.
    pub port: u16,
    pub addrs: Vec<Ipv4Addr>,
    /// What a person may type instead of following the link.
    pub typed: Vec<SocketAddr>,
}

// --- errors --------------------------------------------------------------

/// Why a pairing came to nothing, to the other device and to this one's
/// clients: its reason rides in the details as a `PairingError`, so nobody
/// reads the words to tell one from another.
pub(crate) fn error(failure: &PairFailure) -> wire::Error {
    let message = failure.detail.clone();
    let error = match failure.reason {
        Reason::Unreachable => wire::Error::because(ErrorReason::HostUnreachable, message),
        Reason::NeedsPro => wire::Error::because(ErrorReason::PaymentRequired, message),
        Reason::ProtocolViolation | Reason::SelfPairing => {
            wire_error(ErrorCode::InvalidArgument, message)
        }
        Reason::Declined | Reason::BadInvitation | Reason::NotAdmitted => {
            wire_error(ErrorCode::PermissionDenied, message)
        }
        Reason::Busy | Reason::Resting => wire_error(ErrorCode::ResourceExhausted, message),
        Reason::Crossed | Reason::Withdrawn => wire_error(ErrorCode::Aborted, message),
        Reason::Timeout => wire_error(ErrorCode::DeadlineExceeded, message),
        Reason::AlreadyPaired => wire_error(ErrorCode::FailedPrecondition, message),
        Reason::Unspecified => wire_error(ErrorCode::Internal, message),
    };
    error.with_detail(&wire::PairingError {
        reason: failure.reason as i32,
        detail: failure.detail.clone(),
        wait_ms: failure.wait_ms,
    })
}

/// A call the core refused, as a client reads it.
pub(crate) fn refused(refusal: CallError) -> wire::Error {
    match refusal {
        CallError::Pairing(failure) => error(&failure),
        CallError::Trust(TrustError::NotTrusted(host)) => not_trusted(host),
        CallError::Trust(TrustError::DuplicatePubkey(_)) => wire_error(
            ErrorCode::InvalidArgument,
            "PROTOCOL_VIOLATION: pubkey is already trusted",
        ),
        CallError::Trust(error) => wire_error(ErrorCode::Internal, error.to_string()),
        CallError::Store(_) => wire_error(ErrorCode::FailedPrecondition, "profile is unavailable"),
        other => wire_error(ErrorCode::Internal, format!("{other:?}")),
    }
}

fn not_trusted(host: Uuid) -> wire::Error {
    wire_error(ErrorCode::NotFound, format!("peer {host} is not trusted"))
}

fn stopping() -> PairFailure {
    PairFailure::new(Reason::Unspecified, "the profile is stopping")
}

/// A host's id as a request gives it.
pub(crate) fn named_host(bytes: &[u8]) -> Result<Uuid, wire::Error> {
    Uuid::from_slice(bytes).map_err(|error| {
        wire_error(
            ErrorCode::InvalidArgument,
            format!("host_id is invalid: {error}"),
        )
    })
}

// --- what clients read ---------------------------------------------------

fn wire_others(others: PairOthers) -> wire::PairOthers {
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

/// An ask waiting in the profile `id`, as every client shows it.
pub fn waiting_ask(id: Uuid, ask: WaitingAsk) -> wire::WaitingAsk {
    wire::WaitingAsk {
        profile_id: id.as_bytes().to_vec(),
        token: ask.token,
        peer: Some(wire::PairPeer {
            host_id: ask.host.0.to_vec(),
            name: ask.name,
            platform: ask.platform,
        }),
        number: ask.number,
        answered: ask.answered,
        until_ms: ask.until_ms as i64,
        others: Some(wire_others(ask.others)),
    }
}

fn peer(host: Uuid, entry: &TrustEntry) -> wire::Peer {
    wire::Peer {
        host_id: host.as_bytes().to_vec(),
        name: entry.name.clone(),
        pubkey: entry.pubkey.clone(),
        ssh_target: entry.ssh.clone().map(|target| wire::SshTarget { target }),
    }
}

/// The paired host `host_id` names.
fn peer_entry(here: &impl Pairs, host_id: &[u8]) -> Result<(Uuid, wire::Peer), wire::Error> {
    let host = named_host(host_id)?;
    here.trusted(|store| store.entry(host).map(|entry| (host, peer(host, entry))))
        .ok_or_else(|| not_trusted(host))
}

/// What a person paired, or was paired by. A sandbox is trusted as well, but
/// nobody pairs or unpairs one, and it has the name of what it runs on.
fn paired(store: &TrustStore) -> impl Iterator<Item = (Uuid, &TrustEntry)> {
    let entries = store.entries();
    entries.filter(|(_, entry)| !matches!(entry.role, Role::Sandbox { .. }))
}

/// Paired hosts, by name.
pub fn list_peers(here: &impl Pairs) -> Vec<wire::Peer> {
    let mut peers: Vec<wire::Peer> = here.trusted(|store| {
        paired(store)
            .map(|(host, entry)| peer(host, entry))
            .collect()
    });
    peers.sort_unstable_by(|left, right| {
        (&left.name, &left.host_id).cmp(&(&right.name, &right.host_id))
    });
    peers
}

/// The device as the person at it, or at one it is to pair with, is shown
/// it.
pub fn device_identity(here: &impl Pairs) -> wire::DeviceIdentity {
    let wire::PairingIdentity {
        host_id,
        pubkey,
        name,
        ..
    } = here.shown();
    wire::DeviceIdentity {
        host_id,
        name,
        pubkey,
        addrs: here.listed().iter().map(ToString::to_string).collect(),
    }
}

// --- what a person does to what is paired --------------------------------

/// Asks the core for one answer; none for a call that ends without.
pub(crate) async fn ask(
    here: &impl Pairs,
    request: ClientRequest,
) -> Result<Option<Response>, wire::Error> {
    let (_call, mut answers) = here.calls(request).await;
    let Some(answer) = answers.next().await.transpose().map_err(refused)? else {
        return Ok(None);
    };
    // Its end follows its answer at once; taken, so letting the call go
    // tells the core nothing.
    answers.next().await.transpose().map_err(refused)?;
    Ok(Some(answer))
}

/// Answers the ask a token names, on either side of it. A yes returns once
/// the two are paired, or are not going to be.
pub async fn answer_ask(
    here: &impl Pairs,
    request: wire::AnswerAskRequest,
) -> Result<wire::AnswerAskResponse, wire::Error> {
    use wire::answer_ask_request::Answer;
    let press = match request.answer {
        Some(Answer::Pair(wire::PairYes { introduce })) => Press::Pair { introduce },
        Some(Answer::No(wire::PairNo { ignore })) => Press::No { ignore },
        None => return Err(wire_error(ErrorCode::InvalidArgument, "say yes or no")),
    };
    let token = request.token;
    ask(here, ClientRequest::AnswerAsk { token, press }).await?;
    Ok(wire::AnswerAskResponse {})
}

/// Trusts a peer whose identity an SSH session carried: SSH already
/// authenticated both machines, so no number is compared.
pub async fn pair_over_ssh(
    here: &impl Pairs,
    peer: wire::PairingIdentity,
    over: daemon_core::pairing::OverSsh,
) -> Result<(), wire::Error> {
    let local = here.shown();
    ask(here, ClientRequest::PairOverSsh { local, peer, over }).await?;
    Ok(())
}

/// Forgets a paired host: its key leaves the trust store, its links close
/// with USER_REVOKED, and every connection it holds here ends. With
/// `others_too`, every other paired host is told to forget it as well, each
/// when it is next linked.
pub async fn unpair(
    here: &impl Pairs,
    request: wire::UnpairRequest,
) -> Result<wire::UnpairResponse, wire::Error> {
    let others_too = request.others_too;
    let (host, _) = peer_entry(here, &request.host_id)?;
    let removed = remove(here, host, TrustChange::Remove { host, others_too })
        .await?
        .ok_or_else(|| wire_error(ErrorCode::Internal, "the core unpaired nothing"))?;
    Ok(wire::UnpairResponse {
        peer: Some(peer(host, &removed)),
        ..Default::default()
    })
}

/// Unpairs a host the paired host `by` says to forget, when its pairing
/// here is the one meant.
pub(crate) async fn forget(
    here: &impl Pairs,
    by: Uuid,
    host_id: &[u8],
    unpaired_at_ms: Option<i64>,
) -> Result<(), wire::Error> {
    let host = named_host(host_id)?;
    let change = TrustChange::Forget {
        host,
        by: HostId(*by.as_bytes()),
        unpaired_at_ms,
    };
    remove(here, host, change).await.map(drop)
}

/// Has the core make `change`, and lets go of everything `host` had here
/// when that unpaired it.
async fn remove(
    here: &impl Pairs,
    host: Uuid,
    change: TrustChange,
) -> Result<Option<TrustEntry>, wire::Error> {
    let changed = ask(here, ClientRequest::ChangeTrust(change)).await?;
    let Some(Response::Trust(TrustChanged::Removed(entry))) = changed else {
        return Ok(None);
    };
    here.let_go(HostId(*host.as_bytes())).await;
    Ok(Some(*entry))
}

/// Keeps a device this profile is not paired with out of what its device
/// list offers, or offers it again.
pub async fn set_ignored(
    here: &impl Pairs,
    request: wire::SetIgnoredRequest,
) -> Result<wire::SetIgnoredResponse, wire::Error> {
    let host = HostId(*named_host(&request.host_id)?.as_bytes());
    let ignored = request.ignored;
    ask(here, ClientRequest::SetIgnored { host, ignored }).await?;
    Ok(wire::SetIgnoredResponse {})
}

/// The person looked at the device list: nothing on it is new now.
pub async fn devices_seen(here: &impl Pairs) -> Result<wire::DevicesSeenResponse, wire::Error> {
    ask(here, ClientRequest::DevicesSeen).await?;
    Ok(wire::DevicesSeenResponse {})
}

/// The machines its person reaches over SSH that this profile is not paired
/// with, and the devices one would be introduced to.
pub async fn ssh_machines(here: &impl Pairs) -> wire::ListSshMachinesResponse {
    let own = here.shown();
    let mut known = Known {
        names: vec![own.name.clone()],
        addrs: Vec::new(),
    };
    let others = here.trusted(|store| {
        let mut others = Vec::new();
        for (host, entry) in paired(store) {
            others.extend(store.device_name(host, &own.name, own.platform()));
            known.names.push(entry.name.clone());
            known.names.extend(entry.ssh.clone());
            known.addrs.extend(entry.direct.iter().map(|at| at.ip()));
            let listed = entry.listed.iter().map(|at| at.addr.ip());
            known.addrs.extend(listed);
        }
        others.sort_unstable();
        others
    });
    wire::ListSshMachinesResponse {
        machines: here.over_ssh(known).await,
        others,
    }
}

// --- asking --------------------------------------------------------------

/// The device an ask is for, as the client named it.
struct Target {
    host: Option<HostId>,
    addrs: Vec<SocketAddr>,
    secret: Option<Secret>,
}

impl Target {
    fn read(request: wire::AskToPairRequest) -> Result<Target, wire::Error> {
        use wire::ask_to_pair_request::Of;
        let invalid = |why: String| wire_error(ErrorCode::InvalidArgument, why);
        match request.of {
            Some(Of::Link(link)) => {
                let invitation =
                    parse_pair_link(&link).map_err(|error| invalid(error.to_string()))?;
                Ok(Target {
                    host: Some(HostId(*invitation.host_id.as_bytes())),
                    addrs: invitation.dial_addrs(),
                    secret: Some(Secret(invitation.secret.to_vec())),
                })
            }
            Some(Of::HostId(host)) => Ok(Target {
                host: Some(HostId(*named_host(&host)?.as_bytes())),
                addrs: Vec::new(),
                secret: None,
            }),
            Some(Of::Addr(addr)) => Ok(Target {
                host: None,
                addrs: vec![
                    addr.parse()
                        .map_err(|_| invalid(format!("{addr} is not an address and a port")))?,
                ],
                secret: None,
            }),
            None => Err(invalid("name a device, an address or a link".to_owned())),
        }
    }
}

/// What the core said next on a call.
enum News {
    Told(PairNews),
    Over(Result<(), PairFailure>),
}

async fn next(answers: &mut (impl Stream<Item = Result<Response, CallError>> + Unpin)) -> News {
    match answers.next().await {
        Some(Ok(Response::Pairing(news))) => News::Told(news),
        None => News::Over(Ok(())),
        Some(Err(CallError::Pairing(failure))) => News::Over(Err(failure)),
        Some(other) => {
            tracing::warn!(
                ?other,
                "the core answered a pairing call with something else"
            );
            News::Over(Err(stopping()))
        }
    }
}

type Says<T> = mpsc::Sender<Result<T, wire::Error>>;

/// Asks a device to pair: the number to compare once it answered, then the
/// peer once both sides said yes; or why not, as the stream's end.
pub fn ask_to_pair<P: Pairs>(
    here: impl Deref<Target = P> + 'static,
    request: wire::AskToPairRequest,
) -> Result<impl Stream<Item = Result<wire::AskToPairResponse, wire::Error>>, wire::Error> {
    let target = Target::read(request)?;
    Ok(worked_out(async move |events| {
        let method = match target.secret {
            Some(_) => analytics::Method::Invitation,
            None => analytics::Method::Ask,
        };
        let role = analytics::Role::Joiner;
        here.count(analytics::Event::PairingStarted { role, method });
        if let Err((failure, counted)) = run_ask(&*here, target, &events).await {
            if !counted {
                let reason = crate::driver::pairing::counted_as(failure.reason);
                here.count(analytics::Event::PairingFailed {
                    role,
                    method,
                    reason,
                });
            }
            let _ = events.send(Err(error(&failure))).await;
        }
    }))
}

/// Runs one ask to its end. A failure says whether the core already counted
/// it: it counts the ones people saw a number for.
async fn run_ask(
    here: &impl Pairs,
    target: Target,
    events: &Says<wire::AskToPairResponse>,
) -> Result<(), (PairFailure, bool)> {
    let unseen = |failure| (failure, false);
    if target.host.map(|host| host.0.to_vec()) == Some(here.shown().host_id) {
        return Err(unseen(PairFailure::self_pairing()));
    }
    let asks = ClientRequest::AskToPair {
        host: target.host,
        addrs: target.addrs.clone(),
    };
    // The client letting go drops the core's call with it, which withdraws
    // the ask.
    let (call, mut answers) = here.calls(asks).await;
    let mut told = match next(&mut answers).await {
        News::Told(PairNews::Dial(plan)) => {
            dial_until_answered(here, call, &plan, &target, &mut answers)
                .await
                .map_err(unseen)?
        }
        told => told,
    };
    loop {
        let news = match told {
            News::Told(PairNews::Compare {
                token,
                peer,
                number,
                others,
            }) => Some(ask_to_pair_response::News::Compare(wire::PairCompare {
                token,
                peer: Some(wire_peer(&peer)),
                number,
                others: Some(wire_others(others)),
            })),
            News::Told(PairNews::Paired(host)) => {
                let (_, peer) = peer_entry(here, &host.0).map_err(|_| (stopping(), true))?;
                Some(ask_to_pair_response::News::Paired(peer))
            }
            News::Told(
                PairNews::Dial(_) | PairNews::Joining(_) | PairNews::Left | PairNews::Showing(_),
            ) => None,
            News::Over(Ok(())) => return Ok(()),
            News::Over(Err(failure)) => return Err((failure, true)),
        };
        if let Some(news) = news {
            let news = Some(news);
            let _ = events.send(Ok(wire::AskToPairResponse { news })).await;
        }
        told = next(&mut answers).await;
    }
}

/// Dials the device until its ask is on both screens, on a connection of
/// this host's or on one the device made meanwhile, asking here too. A
/// device that has only just ended an ask says how long it rests, and that
/// is waited out once; nothing else is tried twice.
async fn dial_until_answered<P: Pairs>(
    here: &P,
    call: CallId,
    plan: &PairingDial,
    target: &Target,
    answers: &mut P::Answers,
) -> Result<News, PairFailure> {
    let mut rested = false;
    loop {
        let failure = tokio::select! {
            biased;
            news = next(answers) => return Ok(news),
            failure = dial_once(here, call, plan, target) => failure,
        };
        let wait_ms = match failure.reason {
            // Its ask stands, and is on its way here.
            Reason::Crossed => STEP_MS,
            Reason::Resting if !rested => failure.wait_ms,
            _ => return Err(failure),
        };
        tokio::select! {
            biased;
            news = next(answers) => return Ok(news),
            () = here.sleep(wait_ms) => {}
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
/// reaches the device, until one has an answer from it. Returns only when
/// none has: why, in the words most worth a person's reading.
async fn dial_once(
    here: &impl Pairs,
    call: CallId,
    plan: &PairingDial,
    target: &Target,
) -> PairFailure {
    let asking = |reachability| Asking {
        call,
        local: here.shown(),
        secret: target.secret.clone(),
        reachability,
    };
    let mut missed = Missed::default();
    let mut dials = dial_all(here, plan);
    while let Some((addr, line)) = dials.next().await {
        let failure = match line {
            Ok(line) => {
                let kept = Reachability::Direct { addrs: vec![addr] };
                here.ask_over(line, asking(Some(kept))).await
            }
            Err(failure) => failure,
        };
        if !Missed::may_try_elsewhere(&failure) {
            return failure;
        }
        missed.note(failure);
    }
    // No address answered: every neighbor announcing the host is tried,
    // paired hosts first, since they forward on any plan and the cloud
    // relay only on a paid one.
    let Some(host) = target.host else {
        return missed.worst();
    };
    for &(forwarder, relay) in &plan.forwarders {
        let failure = match here.dial_through(host, forwarder, plan.deadline_ms).await {
            Ok(line) => {
                let kept = relay.then_some(Reachability::Cloud);
                here.ask_over(line, asking(kept)).await
            }
            Err(failure) => failure,
        };
        if !Missed::may_try_elsewhere(&failure) {
            return failure;
        }
        missed.note(failure);
    }
    missed.worst()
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
                // What only the relay's plan refuses, another host may carry.
                | Reason::NeedsPro
        )
    }

    fn note(&mut self, failure: PairFailure) {
        tracing::info!(reason = ?failure.reason, detail = %failure.detail, "one way to a device to pair with failed");
        self.0.push(failure);
    }

    /// The failure a person can act on, if there is one.
    fn worst(self) -> PairFailure {
        let of = |reason| self.0.iter().find(|failure| failure.reason == reason);
        let telling = [Reason::BadInvitation, Reason::NeedsPro]
            .into_iter()
            .find_map(of);
        telling.cloned().unwrap_or_else(|| {
            PairFailure::new(Reason::Unreachable, "nothing answered at any address")
        })
    }
}

/// The dials at a plan's addresses, all at once, handed out in the order
/// the plan prefers: an address that answered waits while any earlier one
/// is still within its short try.
struct Dials<D: Future, S> {
    dials: Vec<(SocketAddr, MaybeDone<Pin<Box<D>>>)>,
    /// None once the earlier ones have had their short try.
    preferring: Option<Pin<Box<S>>>,
}

fn dial_all<'a, P: Pairs>(
    here: &'a P,
    plan: &PairingDial,
) -> Dials<
    impl Future<Output = Result<P::Line, PairFailure>> + use<'a, P>,
    impl Future<Output = ()> + use<'a, P>,
> {
    let dials = plan.addrs.iter().map(|&(addr, _)| {
        let dial = Box::pin(here.dial(addr, plan.deadline_ms));
        (addr, MaybeDone::Future(dial))
    });
    Dials {
        dials: dials.collect(),
        preferring: Some(Box::pin(here.sleep(plan.short_try_ms))),
    }
}

impl<D: Future, S: Future<Output = ()>> Dials<D, S> {
    /// The next dial to take, with its address; none once every one is
    /// handed out.
    async fn next(&mut self) -> Option<(SocketAddr, D::Output)> {
        poll_fn(|cx| {
            for (_, dial) in &mut self.dials {
                if matches!(dial, MaybeDone::Future(_)) {
                    let _ = Pin::new(dial).poll(cx);
                }
            }
            let tried = |short: &mut Pin<Box<S>>| short.as_mut().poll(cx).is_ready();
            if self.preferring.as_mut().is_some_and(tried) {
                self.preferring = None;
            }
            let mut over = true;
            for (addr, dial) in &mut self.dials {
                // A failure is handed out at once: it says only that this
                // address is no way to the host.
                if let Some(came) = Pin::new(&mut *dial).take_output() {
                    return Poll::Ready(Some((*addr, came)));
                }
                if matches!(dial, MaybeDone::Future(_)) {
                    over = false;
                    if self.preferring.is_some() {
                        break;
                    }
                }
            }
            match over {
                true => Poll::Ready(None),
                false => Poll::Pending,
            }
        })
        .await
    }
}

// --- inviting ------------------------------------------------------------

/// Shows a code: the link, then who scans it and who paired by it. The code
/// works for as long as the stream is held, and once unless it is reusable.
pub fn invite<P: Pairs>(
    here: impl Deref<Target = P> + 'static,
    request: wire::InviteRequest,
) -> Result<impl Stream<Item = Result<wire::InviteResponse, wire::Error>>, wire::Error> {
    let secret: [u8; INVITATION_SECRET_LEN] = match &request.secret {
        None => here.secret(),
        // A secret somebody keeps is for a link that must go on working
        // across restarts, and only as random as it was made.
        Some(_) if !request.reusable => {
            return Err(wire_error(
                ErrorCode::InvalidArgument,
                "only a reusable invitation takes a secret of its own",
            ));
        }
        Some(secret) => secret.as_slice().try_into().map_err(|_| {
            wire_error(
                ErrorCode::InvalidArgument,
                format!("an invitation's secret is {INVITATION_SECRET_LEN} random bytes"),
            )
        })?,
    };
    Ok(worked_out(async move |events| {
        if let Err(error) = show(&*here, secret, request, &events).await {
            let _ = events.send(Err(error)).await;
        }
    }))
}

async fn show(
    here: &impl Pairs,
    secret: [u8; INVITATION_SECRET_LEN],
    request: wire::InviteRequest,
    events: &Says<wire::InviteResponse>,
) -> Result<(), wire::Error> {
    let (shown, reached) = (here.shown(), here.reached());
    let invitation = QrPairingPayload {
        host_id: named_host(&shown.host_id)?,
        secret,
        port: reached.port,
        addrs: reached.addrs,
        name: shown.name,
    };
    let mut open = wire::Invitation {
        link: qr_link(&reached.page, &invitation),
        addrs: reached.typed.iter().map(ToString::to_string).collect(),
        others: None,
    };
    let shows = ClientRequest::Invite {
        secret: Secret(secret.to_vec()),
        reusable: request.reusable,
        introduce: request.introduce,
    };
    let (_call, mut answers) = here.calls(shows).await;
    let News::Told(PairNews::Showing(others)) = next(&mut answers).await else {
        return Err(error(&stopping()));
    };
    open.others = Some(wire_others(others));
    here.count(analytics::Event::PairingStarted {
        role: analytics::Role::Offerer,
        method: analytics::Method::Invitation,
    });
    let mut news = Some(invite_response::News::Open(open.clone()));
    loop {
        if news.is_some() {
            let _ = events.send(Ok(wire::InviteResponse { news })).await;
        }
        news = match next(&mut answers).await {
            News::Told(PairNews::Joining(peer)) => {
                Some(invite_response::News::Joining(wire_peer(&peer)))
            }
            // It is shown again, as it was.
            News::Told(PairNews::Left) => Some(invite_response::News::Open(open.clone())),
            News::Told(PairNews::Paired(host)) => peer_entry(here, &host.0)
                .ok()
                .map(|(_, peer)| invite_response::News::Paired(peer)),
            News::Told(_) => None,
            News::Over(Ok(())) => return Ok(()),
            News::Over(Err(failure)) => return Err(error(&failure)),
        };
    }
}

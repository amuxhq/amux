//! Pairing: how two hosts come to trust each other.
//!
//! One exchange serves every way in. The asker sends who it is and a
//! commitment to a random value; the asked side answers with who it is and
//! a value of its own; the asker reveals. Both then hold the same three
//! messages, show the six digits they come to, and each person says whether
//! the other device shows them too. Neither side stores a key before its own
//! person agreed and the other side said its person did.
//!
//! An invitation (a QR code or a link) carries a secret, and the same
//! exchange with a proof of it in each of the first two messages needs no
//! number: the inviting side agreed by showing the code, so only the asker's
//! person is asked.
//!
//! What keeps guessing hopeless: the commitment means nobody in the middle
//! can pick a value that makes two numbers match, so they have one chance in
//! a million an ask. One ask with a number is taken at a time, and after one
//! that did not end in a pairing this host rests before it takes another, so
//! dropping the exchange and starting again buys a dozen guesses before the
//! person in front of the other screen has run out of time.
//!
//! Every message is an [`Input::PairingMessage`](crate::Input) and every
//! reply an [`Output::Pair`]: the carrier and its stream are the driver's,
//! as is dialling. What a person waits on is a call: [`AskToPair`] and
//! [`Invite`] are streams of [`PairNews`], and closing one withdraws what it
//! started. Each conversation's deadline is a timer, and a commit goes
//! through the trust store's one-at-a-time writes.
//!
//! SSH pairing is the same commit over another carrier: SSH authenticated
//! the identities, so there is nothing to compare.
//!
//! [`AskToPair`]: crate::payload::ClientRequest::AskToPair
//! [`Invite`]: crate::payload::ClientRequest::Invite

pub(crate) mod exchange;

use std::collections::BTreeMap;
use std::net::SocketAddr;

pub use core_ring::{PairOthers, PairingStatus, WaitingAsk};
use exchange::{Entropy, RANDOM_LEN};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use wire::pair_message::Body;
use wire::pairing_error::Reason;
use wire::{PairAccept, PairAnswer, PairAsk, PairReveal, PairingIdentity};

pub use crate::codec::Secret;
use crate::ids::{CallId, HostId, PairingId, TimerId};
use crate::io::{Output, ShellWork};
use crate::payload::{CallError, PairMessage, Response, Status};
use crate::reach::PairingDial;
use crate::serve::answered;
use crate::trust::{PUBKEY_LEN, Reachability, TrustChange, TrustChanged, TrustError, Waiter};
use crate::{Daemon, codec};

/// How long either side waits for the other's next message.
pub const STEP_MS: u64 = 10_000;
/// How long two people have to compare a number, or to say yes to an
/// invitation.
pub const COMPARING_MS: u64 = 120_000;
/// How long this host takes no ask after one that did not end in a pairing.
pub const REST_MS: u64 = 10_000;
/// The bytes of an invitation's secret.
pub const INVITATION_SECRET_LEN: usize = RANDOM_LEN;
const HOST_ID_LEN: usize = 16;
const TOKEN_LEN: usize = 16;

/// How two devices paired, as analytics and the reason log count it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Method {
    /// Two people compared a number.
    Ask,
    /// A QR code or a link.
    Invitation,
    Ssh,
    /// A paired device's word, which its person gave.
    Introduction,
}

/// What two hosts pairing over SSH said beside their identities.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct OverSsh {
    /// Where SSH reached the peer, on the host that dialled it.
    pub target: Option<String>,
    /// Where the peer says it answers.
    pub addrs: Vec<String>,
    /// The peer is paired with this host's others too.
    pub introduce: bool,
}

/// Which side of a pairing this host was.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Role {
    /// The host that was asked, showed the invitation, or was dialled over
    /// SSH.
    Asked,
    /// The host that asked, or dialled.
    Asker,
}

/// What a pairing came to, for the reason log and analytics.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Outcome {
    Failed(PairFailure),
    Succeeded { host: HostId },
}

/// One thing a pairing did that the shell records.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PairingEvent {
    pub role: Role,
    pub method: Method,
    pub outcome: Outcome,
}

/// Why a pairing ended unpaired. Both sides and every client tell one from
/// another by its reason; the detail is a sentence for the log, or for the
/// person where the reason says it needs one.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PairFailure {
    #[serde(with = "codec::numbered")]
    pub reason: Reason,
    pub detail: String,
    /// How long until the other side takes an ask again, when it is resting.
    pub wait_ms: u64,
}

impl PairFailure {
    pub fn new(reason: Reason, detail: impl Into<String>) -> PairFailure {
        PairFailure {
            reason,
            detail: detail.into(),
            wait_ms: 0,
        }
    }

    fn violation(detail: &str) -> PairFailure {
        PairFailure::new(Reason::ProtocolViolation, detail)
    }

    /// Both sides of the pairing are this host.
    pub fn self_pairing() -> PairFailure {
        PairFailure::new(Reason::SelfPairing, "a device cannot pair with itself")
    }

    /// A peer claims a host this one already trusts under another key: never
    /// a silent replacement, which would cut the real host off and show the
    /// newcomer under its name.
    fn already_paired(name: &str) -> PairFailure {
        PairFailure::new(
            Reason::AlreadyPaired,
            format!("Already paired with {name}. Unpair it first."),
        )
    }

    /// The ask `token` named has ended.
    fn over() -> PairFailure {
        PairFailure::new(Reason::Withdrawn, "this ask is over")
    }

    fn lost() -> PairFailure {
        PairFailure::new(Reason::Unreachable, "the connection was lost")
    }

    /// A trust commit's refusal, as the conversation reports it.
    fn from_trust(error: &TrustError) -> PairFailure {
        match error {
            TrustError::DuplicatePubkey(_) => {
                PairFailure::violation("this key is already trusted under another device id")
            }
            TrustError::PairedUnderAnotherKey { name, .. } => PairFailure::already_paired(name),
            other => PairFailure::new(Reason::Unspecified, other.to_string()),
        }
    }
}

/// What a person waiting on an ask or an invitation is told next.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum PairNews {
    /// The invitation works from now on, and can pair whoever pairs by it
    /// with these too.
    Showing(PairOthers),
    /// Dial the host here to ask it: nothing of it is waiting on this host.
    Dial(PairingDial),
    /// Somebody scanned the invitation, and their person is deciding.
    Joining(#[serde(with = "codec::message")] PairingIdentity),
    /// They went without pairing, and the invitation still works.
    Left,
    /// The other side answered: is this the device, and does it show this
    /// number? `token` is what answers it.
    Compare {
        token: Vec<u8>,
        #[serde(with = "codec::message")]
        peer: PairingIdentity,
        /// None for an invitation, whose secret already proved the device.
        number: Option<u32>,
        /// What a yes can pair it with too.
        others: PairOthers,
    },
    /// The two are paired.
    Paired(HostId),
}

/// What a person answers an ask with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Press {
    /// The numbers match, or yes to an invitation's device; and with
    /// `introduce`, pair it with the others offered too.
    Pair { introduce: bool },
    /// Not now; and with `ignore`, not again either.
    No { ignore: bool },
}

/// How a pairing conversation opened.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Opened {
    /// A peer dialled this host to ask.
    Asked {
        #[serde(with = "codec::message")]
        local: PairingIdentity,
        /// How this host can reach it again, when the carrier says.
        reachability: Option<Reachability>,
        /// Whether it comes from where asks are taken from. Elsewhere, only
        /// an invitation's proof is answered.
        admitted: bool,
    },
    /// This host dialled a peer, for a call that asked to pair.
    Asker(Box<Asking>),
}

/// What an ask this host makes starts from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Asking {
    /// The [`AskToPair`](crate::payload::ClientRequest::AskToPair) call it is
    /// made for.
    pub call: CallId,
    #[serde(with = "codec::message")]
    pub local: PairingIdentity,
    /// The invitation's secret, when the call holds one.
    pub secret: Option<Secret>,
    /// How the peer is reached once paired: the route this carrier took,
    /// when that is something to keep. Through a paired host forwarding for
    /// both there is none: that host announcing the peer is the route.
    pub reachability: Option<Reachability>,
}

/// A call that asked to pair, until it ends.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
struct Wanted {
    /// The host the person pressed Pair on; none for a bare address.
    host: Option<HostId>,
    /// The conversation it watches: its own, or the other side's ask.
    session: Option<PairingId>,
}

/// A code or link being shown.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
struct Invitation {
    secret: Secret,
    /// It outlives the pairings it makes.
    reusable: bool,
    /// The paired hosts each that pairs by it is introduced to.
    introduce: Vec<HostId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
enum Stage {
    /// The asked side: the other's ask, then its nonce.
    AwaitAsk,
    AwaitReveal,
    /// The asking side: the other's answer.
    AwaitAnswer,
    /// Two people are comparing, or one is deciding on an invitation.
    Comparing,
    /// The asking side, both having said yes: the other is storing this
    /// host's key.
    Finishing,
    /// The peer's key is being written here.
    Committing,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Session {
    role: Role,
    stage: Stage,
    #[serde(with = "codec::message")]
    local: PairingIdentity,
    reachability: Option<Reachability>,
    admitted: bool,
    /// The asker's nonce, until it is revealed, and the secret it asks
    /// under.
    nonce: Vec<u8>,
    secret: Option<Secret>,
    #[serde(with = "codec::message")]
    ask: PairAsk,
    #[serde(with = "codec::message")]
    answer: PairAnswer,
    /// The invitation the asker proved it holds.
    invitation: Option<CallId>,
    token: Vec<u8>,
    number: u32,
    ours: bool,
    theirs: bool,
    /// When the two people run out of time.
    until_ms: u64,
    /// The other paired hosts the person here is offered to bring along,
    /// and whether they said to.
    others: Vec<HostId>,
    introduce: bool,
    /// The calls that pressed yes and wait to hear what it came to.
    presses: Vec<CallId>,
}

impl Session {
    fn new(role: Role, stage: Stage, local: PairingIdentity) -> Session {
        Session {
            role,
            stage,
            local,
            reachability: None,
            admitted: false,
            nonce: Vec::new(),
            secret: None,
            ask: PairAsk::default(),
            answer: PairAnswer::default(),
            invitation: None,
            token: Vec::new(),
            number: 0,
            ours: false,
            theirs: false,
            until_ms: 0,
            others: Vec::new(),
            introduce: false,
            presses: Vec::new(),
        }
    }

    /// Who is on the other side, as far as it said.
    fn peer(&self) -> Option<&PairingIdentity> {
        match self.role {
            Role::Asked => self.ask.identity.as_ref(),
            Role::Asker => self.answer.identity.as_ref(),
        }
    }

    fn peer_host(&self) -> Option<HostId> {
        HostId::from_slice(&self.peer()?.host_id)
    }

    /// Whether its people compare a number, rather than one of them having
    /// agreed by showing an invitation.
    fn numbered(&self) -> bool {
        self.invitation.is_none() && self.secret.is_none()
    }

    /// Whether it is an ask this host is being asked, that holds the one
    /// place for those: the other side has this host's nonce.
    fn holds_the_place(&self) -> bool {
        self.role == Role::Asked && self.numbered() && self.stage != Stage::AwaitAsk
    }

    fn method(&self) -> Method {
        match self.numbered() {
            true => Method::Ask,
            false => Method::Invitation,
        }
    }
}

/// The asks and invitations in progress.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PairingState {
    entropy: Entropy,
    wanted: BTreeMap<CallId, Wanted>,
    invitations: BTreeMap<CallId, Invitation>,
    sessions: BTreeMap<PairingId, Session>,
    /// Until when no ask with a number is taken.
    rest_until_ms: u64,
    /// What the shell was last told.
    published: PairingStatus,
}

impl PairingState {
    /// What everything outside the core was last told: whether an
    /// invitation is open, and the ask waiting on this host's person.
    pub fn status(&self) -> &PairingStatus {
        &self.published
    }

    /// The conversation with `host` whose people are comparing.
    fn comparing(&self, host: HostId) -> Option<PairingId> {
        self.sessions
            .iter()
            .find(|(_, session)| {
                session.stage == Stage::Comparing
                    && session.numbered()
                    && session.peer_host() == Some(host)
            })
            .map(|(id, _)| *id)
    }

    fn watchers(&self, session: PairingId) -> Vec<CallId> {
        self.wanted
            .iter()
            .filter(|(_, wanted)| wanted.session == Some(session))
            .map(|(call, _)| *call)
            .collect()
    }
}

fn message(body: Body) -> PairMessage {
    PairMessage { body: Some(body) }
}

/// The host a pairing identity names, if it is well formed.
pub fn validate_identity(identity: &PairingIdentity) -> Result<HostId, &'static str> {
    if identity.host_id.len() != HOST_ID_LEN {
        return Err("host_id must be 16 bytes");
    }
    if identity.pubkey.len() != PUBKEY_LEN {
        return Err("pubkey is not an ML-DSA-65 public key");
    }
    if wire::HostName::parse(&identity.name).is_err() {
        return Err("name is not a host name");
    }
    Ok(HostId::from_slice(&identity.host_id).expect("16 bytes"))
}

fn is_self(local: &PairingIdentity, peer: &PairingIdentity) -> bool {
    peer.host_id == local.host_id || peer.pubkey == local.pubkey
}

fn fails(call: CallId, failure: PairFailure, out: &mut Vec<Output>) {
    out.push(Output::EndCall {
        call,
        status: Status::Failed(CallError::Pairing(failure)),
    });
}

fn tells(call: CallId, news: PairNews, out: &mut Vec<Output>) {
    out.push(Output::Answer {
        call,
        response: Response::Pairing(news),
    });
}

impl Daemon {
    /// 64 random bytes from the entropy the core was given; none before
    /// any arrived.
    pub(crate) fn draw_entropy(&mut self) -> Option<[u8; 64]> {
        self.pairing.entropy.draw()
    }

    pub(crate) fn entropy(&mut self, fresh: [u8; 32]) {
        self.pairing.entropy.add(fresh);
    }

    /// The asks and invitations in progress, for reading.
    pub fn pairing(&self) -> &PairingState {
        &self.pairing
    }

    /// Tells the shell what moved of the asks and invitations, after every
    /// step that may have moved them.
    pub(crate) fn publish_pairing(&mut self, out: &mut Vec<Output>) {
        let now = PairingStatus {
            inviting: !self.pairing.invitations.is_empty(),
            ask: self.waiting_ask(),
        };
        if self.pairing.published != now {
            self.pairing.published = now.clone();
            out.push(Output::Shell(ShellWork::PairingStatus(now)));
        }
    }

    fn waiting_ask(&self) -> Option<WaitingAsk> {
        let session = self
            .pairing
            .sessions
            .values()
            // Until the key is stored, so one gone from here that paired is
            // in the trust store.
            .find(|session| {
                session.holds_the_place()
                    && matches!(session.stage, Stage::Comparing | Stage::Committing)
            })?;
        let peer = session.peer()?;
        Some(WaitingAsk {
            token: session.token.clone(),
            host: session.peer_host()?,
            name: peer.name.clone(),
            platform: peer.platform,
            number: session.number,
            answered: session.ours,
            until_ms: session.until_ms,
            others: self.offered(Some(peer), &session.others),
        })
    }

    /// What a call waiting on the conversation is shown.
    fn pair_news(&self, session: &Session) -> PairNews {
        PairNews::Compare {
            token: session.token.clone(),
            peer: session.peer().cloned().unwrap_or_default(),
            number: session.numbered().then_some(session.number),
            others: self.offered(session.peer(), &session.others),
        }
    }

    // --- what a person starts ---------------------------------------------

    /// A person pressed Pair on `host`, or gave an address or a link. A call
    /// that watches an ask already on screen is told its number; any other
    /// is told where to dial.
    pub(crate) fn ask_to_pair(
        &mut self,
        call: CallId,
        host: Option<HostId>,
        addrs: &[SocketAddr],
        out: &mut Vec<Output>,
    ) {
        if let Some(host) = host
            && let Some(session) = self.pairing.comparing(host)
        {
            tells(call, self.pair_news(&self.pairing.sessions[&session]), out);
            let wanted = Wanted {
                host: Some(host),
                session: Some(session),
            };
            self.pairing.wanted.insert(call, wanted);
            return;
        }
        // The same device asked again from here: the last press is the one
        // that counts.
        let earlier: Vec<CallId> = self
            .pairing
            .wanted
            .iter()
            .filter(|(_, wanted)| host.is_some() && wanted.host == host)
            .map(|(call, _)| *call)
            .collect();
        for earlier in earlier {
            self.pairing_call_closed(earlier, out);
            fails(earlier, PairFailure::over(), out);
        }
        self.pairing.wanted.insert(
            call,
            Wanted {
                host,
                session: None,
            },
        );
        tells(call, PairNews::Dial(self.pairing_dial(host, addrs)), out);
    }

    /// A code or link is on show for as long as `call` is held.
    /// Who pairs by it may be a phone, so no phone is among the others it is
    /// paired with.
    pub(crate) fn invite(
        &mut self,
        call: CallId,
        secret: Secret,
        reusable: bool,
        introduce: bool,
        out: &mut Vec<Output>,
    ) {
        let others = self.others(None, wire::Platform::Ios);
        let offered = PairOthers {
            on: introduce,
            ..self.offered(None, &others)
        };
        tells(call, PairNews::Showing(offered), out);
        self.pairing.invitations.insert(
            call,
            Invitation {
                secret,
                reusable,
                introduce: if introduce { others } else { Vec::new() },
            },
        );
    }

    /// The client behind a call let go of it: its ask is withdrawn, or its
    /// code no longer works.
    pub(crate) fn pairing_call_closed(&mut self, call: CallId, out: &mut Vec<Output>) {
        if let Some(wanted) = self.pairing.wanted.remove(&call)
            && let Some(session) = wanted.session
            && self.pairing.watchers(session).is_empty()
            && let Some(current) = self.pairing.sessions.get(&session)
            && current.role == Role::Asker
            && !matches!(current.stage, Stage::Finishing | Stage::Committing)
        {
            self.session_fails(
                session,
                PairFailure::new(Reason::Withdrawn, "the ask was withdrawn here"),
                out,
            );
        }
        if self.pairing.invitations.remove(&call).is_some() {
            let joining: Vec<PairingId> = self
                .pairing
                .sessions
                .iter()
                .filter(|(_, session)| {
                    session.invitation == Some(call) && session.stage != Stage::Committing
                })
                .map(|(id, _)| *id)
                .collect();
            for session in joining {
                self.session_fails(
                    session,
                    PairFailure::new(Reason::BadInvitation, "the code is no longer shown"),
                    out,
                );
            }
        }
    }

    /// A person answered the ask `token` names, on either side of it. A yes
    /// is answered once the pairing finished or failed; the first answer
    /// counts, and a no ends it for everyone.
    pub(crate) fn answer_ask(
        &mut self,
        call: CallId,
        token: &[u8],
        press: Press,
        out: &mut Vec<Output>,
    ) -> Result<(), CallError> {
        let found = self
            .pairing
            .sessions
            .iter()
            .find(|(_, session)| session.stage != Stage::AwaitAsk && session.token == token)
            .map(|(id, session)| (*id, session.stage));
        let Some((session, stage)) = found.filter(|_| !token.is_empty()) else {
            return Err(CallError::Pairing(PairFailure::over()));
        };
        match press {
            Press::Pair { introduce } => {
                let current = self.pairing.sessions.get_mut(&session).expect("found");
                current.presses.push(call);
                if stage == Stage::Comparing && !current.ours {
                    current.ours = true;
                    current.introduce = introduce;
                    out.push(Output::Pair {
                        session,
                        message: message(Body::Accept(PairAccept {})),
                    });
                    self.settle(session, out);
                }
                Ok(())
            }
            Press::No { .. } if stage != Stage::Comparing => {
                Err(CallError::Pairing(PairFailure::over()))
            }
            Press::No { ignore } => {
                let current = &self.pairing.sessions[&session];
                if ignore
                    && let (Some(host), Some(peer)) = (current.peer_host(), current.peer().cloned())
                    && self.trust().entry(Uuid::from_bytes(host.0)).is_none()
                {
                    self.know(host, peer.name.clone(), peer.platform(), true)?;
                }
                self.session_fails(
                    session,
                    PairFailure::new(Reason::Declined, "the answer was no"),
                    out,
                );
                out.push(Output::EndCall {
                    call,
                    status: Status::Ok,
                });
                Ok(())
            }
        }
    }

    // --- the conversation ---------------------------------------------------

    /// A pairing conversation's carrier opened.
    pub(crate) fn pairing_opened(
        &mut self,
        session: PairingId,
        opened: Opened,
        out: &mut Vec<Output>,
    ) {
        match opened {
            Opened::Asked {
                local,
                reachability,
                admitted,
            } => {
                let mut asked = Session::new(Role::Asked, Stage::AwaitAsk, local);
                asked.reachability = reachability;
                asked.admitted = admitted;
                self.pairing.sessions.insert(session, asked);
                self.arm_pairing(session, STEP_MS, out);
            }
            Opened::Asker(asking) => self.asker_opened(session, *asking, out),
        }
    }

    fn asker_opened(&mut self, session: PairingId, asking: Asking, out: &mut Vec<Output>) {
        // The call went, or the other side's own ask arrived meanwhile: its
        // number is the one both screens show, so this side asks nothing.
        let asked: Vec<HostId> = self
            .pairing
            .sessions
            .values()
            .filter(|session| session.holds_the_place())
            .filter_map(Session::peer_host)
            .collect();
        let Some(wanted) = self
            .pairing
            .wanted
            .get_mut(&asking.call)
            .filter(|wanted| wanted.session.is_none())
            .filter(|wanted| {
                asking.secret.is_some() || wanted.host.is_none_or(|host| !asked.contains(&host))
            })
        else {
            return Self::end_pairing(
                session,
                Some(PairFailure::new(
                    Reason::Crossed,
                    "this ask is no longer needed",
                )),
                out,
            );
        };
        let Some(random) = self.pairing.entropy.draw() else {
            return Self::end_pairing(
                session,
                Some(PairFailure::new(Reason::Unspecified, "no entropy yet")),
                out,
            );
        };
        wanted.session = Some(session);
        let nonce = random[..RANDOM_LEN].to_vec();
        let mut ask = PairAsk {
            identity: Some(asking.local.clone()),
            commitment: exchange::commitment(&nonce),
            invitation_proof: None,
        };
        if let Some(secret) = &asking.secret {
            ask.invitation_proof = Some(exchange::prove_ask(&secret.0, &ask));
        }
        let mut asker = Session::new(Role::Asker, Stage::AwaitAnswer, asking.local);
        asker.reachability = asking.reachability;
        asker.nonce = nonce;
        asker.secret = asking.secret;
        asker.ask = ask.clone();
        self.pairing.sessions.insert(session, asker);
        out.push(Output::Pair {
            session,
            message: message(Body::Ask(ask)),
        });
        self.arm_pairing(session, STEP_MS, out);
    }

    fn arm_pairing(&self, session: PairingId, after_ms: u64, out: &mut Vec<Output>) {
        out.push(Output::ArmTimer {
            id: TimerId::Pairing(session),
            at_ms: self.timers.now_ms.saturating_add(after_ms),
        });
    }

    /// Ends a conversation's carrier: cleanly, or with `failure` as its
    /// status.
    fn end_pairing(session: PairingId, failure: Option<PairFailure>, out: &mut Vec<Output>) {
        out.push(Output::CancelTimer {
            id: TimerId::Pairing(session),
        });
        out.push(Output::PairEnded { session, failure });
    }

    /// A message of a pairing conversation.
    pub(crate) fn pairing_message(
        &mut self,
        session: PairingId,
        message: PairMessage,
        out: &mut Vec<Output>,
    ) {
        let Some(current) = self.pairing.sessions.get(&session) else {
            return;
        };
        match (current.role, current.stage, message.body) {
            (Role::Asked, Stage::AwaitAsk, Some(Body::Ask(ask))) => self.asked(session, ask, out),
            (Role::Asked, Stage::AwaitReveal, Some(Body::Reveal(reveal))) => {
                self.revealed(session, reveal, out)
            }
            (Role::Asker, Stage::AwaitAnswer, Some(Body::Answer(answer))) => {
                self.answered_ask(session, answer, out)
            }
            (_, Stage::Comparing, Some(Body::Accept(_))) => {
                self.pairing
                    .sessions
                    .get_mut(&session)
                    .expect("found")
                    .theirs = true;
                self.settle(session, out);
            }
            _ => self.session_fails(
                session,
                PairFailure::violation("a message out of turn"),
                out,
            ),
        }
    }

    /// The asked side heard who asks: the checks a refusal needs nobody for,
    /// then this side's half of the exchange.
    fn asked(&mut self, session: PairingId, ask: PairAsk, out: &mut Vec<Output>) {
        let mut answering = self.pairing.sessions[&session].clone();
        let refusal = match self.refusal(&answering.local, answering.admitted, &ask, out) {
            Ok(invitation) => {
                answering.invitation = invitation;
                None
            }
            Err(refusal) => Some(refusal),
        };
        let random = self.pairing.entropy.draw();
        let (None, Some(random)) = (&refusal, random) else {
            // Nothing was told yet, so there is nothing to rest after.
            self.pairing.sessions.remove(&session);
            let refusal =
                refusal.unwrap_or_else(|| PairFailure::new(Reason::Unspecified, "no entropy yet"));
            return Self::end_pairing(session, Some(refusal), out);
        };
        let mut answer = PairAnswer {
            identity: Some(answering.local.clone()),
            nonce: random[..RANDOM_LEN].to_vec(),
            invitation_proof: None,
        };
        if let Some(invitation) = answering.invitation {
            let secret = &self.pairing.invitations[&invitation].secret.0;
            answer.invitation_proof = Some(exchange::prove_answer(secret, &ask, &answer));
        }
        answering.stage = Stage::AwaitReveal;
        answering.token = random[RANDOM_LEN..RANDOM_LEN + TOKEN_LEN].to_vec();
        answering.ask = ask;
        answering.answer = answer.clone();
        self.pairing.sessions.insert(session, answering);
        out.push(Output::Pair {
            session,
            message: message(Body::Answer(answer)),
        });
        self.arm_pairing(session, STEP_MS, out);
    }

    /// Why `ask` is not taken, or the invitation it proved, if it holds one.
    fn refusal(
        &mut self,
        local: &PairingIdentity,
        admitted: bool,
        ask: &PairAsk,
        out: &mut Vec<Output>,
    ) -> Result<Option<CallId>, PairFailure> {
        let nobody = || PairFailure::new(Reason::NotAdmitted, "this device takes no asks here");
        let invitation = match ask.invitation_proof {
            // A phone asks; nothing on it answers an ask.
            None if !admitted || local.platform().is_phone() => return Err(nobody()),
            None => None,
            Some(_) => Some(
                self.pairing
                    .invitations
                    .iter()
                    .find(|(_, invitation)| exchange::ask_proved(&invitation.secret.0, ask))
                    .map(|(call, _)| *call)
                    .ok_or_else(|| {
                        PairFailure::new(Reason::BadInvitation, "no code with this secret is shown")
                    })?,
            ),
        };
        let peer = ask.identity.clone().unwrap_or_default();
        let host = validate_identity(&peer).map_err(PairFailure::violation)?;
        if ask.commitment.len() != RANDOM_LEN {
            return Err(PairFailure::violation("commitment must be 32 bytes"));
        }
        if is_self(local, &peer) {
            return Err(PairFailure::self_pairing());
        }
        self.paired_under_another_key(host, &peer)?;
        if invitation.is_some() {
            return Ok(invitation);
        }
        // Read the same as a person's no: the other side is not told it is
        // ignored.
        if self.ignores(host) {
            return Err(PairFailure::new(Reason::Declined, "the answer was no"));
        }
        // Before this host's own ask gives way to one it could not take.
        self.no_room(host, out)?;
        self.crossing(local, host, out)?;
        Ok(None)
    }

    /// Both pressed Pair and the asks crossed on the way: the one from the
    /// lower id stands, so both screens show one number. The other side's
    /// asker moves to it when it arrives.
    fn crossing(
        &mut self,
        local: &PairingIdentity,
        host: HostId,
        out: &mut Vec<Output>,
    ) -> Result<(), PairFailure> {
        let ours: Vec<PairingId> = self
            .pairing
            .wanted
            .values()
            .filter(|wanted| wanted.host == Some(host))
            .filter_map(|wanted| wanted.session)
            .filter(|session| {
                self.pairing.sessions.get(session).is_some_and(|session| {
                    session.stage == Stage::AwaitAnswer && session.numbered()
                })
            })
            .collect();
        let crossed = || PairFailure::new(Reason::Crossed, "this device is asking too");
        for session in ours {
            if local.host_id.as_slice() < host.0.as_slice() {
                return Err(crossed());
            }
            self.pairing.sessions.remove(&session);
            for wanted in self.pairing.wanted.values_mut() {
                if wanted.session == Some(session) {
                    wanted.session = None;
                }
            }
            Self::end_pairing(session, Some(crossed()), out);
        }
        Ok(())
    }

    /// One ask with a number at a time, and none while this host rests.
    fn no_room(&mut self, host: HostId, out: &mut Vec<Output>) -> Result<(), PairFailure> {
        let held = self
            .pairing
            .sessions
            .iter()
            .find(|(_, session)| session.holds_the_place())
            .map(|(id, session)| (*id, session.stage, session.peer_host()));
        if let Some((session, stage, asking)) = held {
            if asking != Some(host) || stage == Stage::Committing {
                return Err(PairFailure::new(
                    Reason::Busy,
                    "another device is asking to pair",
                ));
            }
            // It asked again, so its first ask is nobody's: an app that
            // quit, or a connection that broke unnoticed. It waits like any
            // ask after one that came to nothing.
            self.session_fails(
                session,
                PairFailure::new(Reason::Withdrawn, "the device asked again"),
                out,
            );
        }
        let wait_ms = self
            .pairing
            .rest_until_ms
            .saturating_sub(self.timers.now_ms);
        if wait_ms > 0 {
            return Err(PairFailure {
                wait_ms,
                ..PairFailure::new(Reason::Resting, "the last ask has only just ended")
            });
        }
        Ok(())
    }

    /// The refusal for a peer that names a host this one trusts under
    /// another key. Pairing never replaces a key: the person unpairs the
    /// old host first.
    fn paired_under_another_key(
        &self,
        host: HostId,
        peer: &PairingIdentity,
    ) -> Result<(), PairFailure> {
        match self.trust().entry(Uuid::from_bytes(host.0)) {
            Some(entry) if entry.pubkey != peer.pubkey => {
                Err(PairFailure::already_paired(&entry.name))
            }
            _ => Ok(()),
        }
    }

    /// The asked side holds all three messages: the number is settled.
    fn revealed(&mut self, session: PairingId, reveal: PairReveal, out: &mut Vec<Output>) {
        let current = self.pairing.sessions.get_mut(&session).expect("a session");
        if exchange::commitment(&reveal.nonce) != current.ask.commitment {
            return self.session_fails(
                session,
                PairFailure::violation("the value does not fit what was committed to"),
                out,
            );
        }
        current.number = exchange::number(&current.ask, &current.answer, &reveal.nonce);
        let peer = current.peer().cloned().unwrap_or_default();
        let invitation = current.invitation;
        if let Some(invitation) = invitation {
            // Showing the code was this side's yes.
            current.ours = true;
            current.introduce = true;
            out.push(Output::Pair {
                session,
                message: message(Body::Accept(PairAccept {})),
            });
            tells(invitation, PairNews::Joining(peer), out);
        }
        self.compare(session, out);
    }

    /// The asking side heard who answered: it reveals its value, and the
    /// number is settled.
    fn answered_ask(&mut self, session: PairingId, answer: PairAnswer, out: &mut Vec<Output>) {
        let current = &self.pairing.sessions[&session];
        let wanted = self
            .pairing
            .wanted
            .values()
            .find(|wanted| wanted.session == Some(session))
            .and_then(|wanted| wanted.host);
        let peer = answer.identity.clone().unwrap_or_default();
        let checked = || {
            let host = validate_identity(&peer).map_err(PairFailure::violation)?;
            if answer.nonce.len() != RANDOM_LEN {
                return Err(PairFailure::violation("nonce must be 32 bytes"));
            }
            if is_self(&current.local, &peer) {
                return Err(PairFailure::self_pairing());
            }
            // Some other machine answers where this one was: a miss for the
            // address, not an answer from the device.
            if wanted.is_some_and(|wanted| wanted != host) {
                return Err(PairFailure::new(
                    Reason::Unreachable,
                    "another device answered at this address",
                ));
            }
            if let Some(secret) = &current.secret
                && !exchange::answer_proved(&secret.0, &current.ask, &answer)
            {
                return Err(PairFailure::new(
                    Reason::BadInvitation,
                    "the device does not hold the code's secret",
                ));
            }
            self.paired_under_another_key(host, &peer)
        };
        if let Err(failure) = checked() {
            return self.session_fails(session, failure, out);
        }
        let Some(random) = self.pairing.entropy.draw() else {
            return self.session_fails(
                session,
                PairFailure::new(Reason::Unspecified, "no entropy yet"),
                out,
            );
        };
        let current = self.pairing.sessions.get_mut(&session).expect("a session");
        current.token = random[..TOKEN_LEN].to_vec();
        current.number = exchange::number(&current.ask, &answer, &current.nonce);
        current.answer = answer;
        let nonce = std::mem::take(&mut current.nonce);
        out.push(Output::Pair {
            session,
            message: message(Body::Reveal(PairReveal { nonce })),
        });
        self.compare(session, out);
    }

    /// The people have until the deadline to say yes; every call waiting on
    /// this device is shown the number.
    fn compare(&mut self, session: PairingId, out: &mut Vec<Output>) {
        let until_ms = self.timers.now_ms.saturating_add(COMPARING_MS);
        let current = &self.pairing.sessions[&session];
        let others = match current.invitation {
            Some(call) => self
                .pairing
                .invitations
                .get(&call)
                .map(|invitation| invitation.introduce.clone())
                .unwrap_or_default(),
            None => self.others(
                current.peer_host(),
                current
                    .peer()
                    .map(PairingIdentity::platform)
                    .unwrap_or_default(),
            ),
        };
        let current = self.pairing.sessions.get_mut(&session).expect("a session");
        current.stage = Stage::Comparing;
        current.until_ms = until_ms;
        current.others = others;
        let current = &self.pairing.sessions[&session];
        let (host, news, numbered) = (
            current.peer_host(),
            self.pair_news(current),
            current.numbered(),
        );
        if numbered {
            for wanted in self.pairing.wanted.values_mut() {
                if wanted.session.is_none() && wanted.host.is_some() && wanted.host == host {
                    wanted.session = Some(session);
                }
            }
        }
        for call in self.pairing.watchers(session) {
            tells(call, news.clone(), out);
        }
        self.arm_pairing(session, COMPARING_MS, out);
    }

    /// Moves on once both sides said yes. The asked side stores first; the
    /// asker stores once it hears that, or once the connection is gone, for
    /// the other side may then have stored it.
    fn settle(&mut self, session: PairingId, out: &mut Vec<Output>) {
        let current = self.pairing.sessions.get_mut(&session).expect("a session");
        if !(current.ours && current.theirs) {
            return;
        }
        match current.role {
            Role::Asker => {
                current.stage = Stage::Finishing;
                self.arm_pairing(session, STEP_MS, out);
            }
            Role::Asked => {
                // Two phones may hold one code: the first to finish uses it.
                let gone = current
                    .invitation
                    .is_some_and(|call| !self.pairing.invitations.contains_key(&call));
                match gone {
                    true => self.session_fails(
                        session,
                        PairFailure::new(Reason::BadInvitation, "the code was used"),
                        out,
                    ),
                    false => self.commit_peer(session, out),
                }
            }
        }
    }

    /// Writes the peer's key.
    fn commit_peer(&mut self, session: PairingId, out: &mut Vec<Output>) {
        let current = self.pairing.sessions.get_mut(&session).expect("a session");
        current.stage = Stage::Committing;
        let (Some(host), Some(peer)) = (current.peer_host(), current.peer().cloned()) else {
            return;
        };
        let reachability = current.reachability.clone();
        out.push(Output::CancelTimer {
            id: TimerId::Pairing(session),
        });
        // The asker dials once both have stored.
        if current.role == Role::Asked {
            self.expect_link(host, out);
        }
        self.change_trust(
            TrustChange::Pair {
                host: Uuid::from_bytes(host.0),
                platform: peer.platform(),
                pubkey: peer.pubkey,
                name: peer.name,
                reachability,
                introduced_by: None,
            },
            Some(Waiter::Pairing(session)),
            out,
        );
    }

    /// A pairing's commit is on the drive, or was refused.
    pub(crate) fn pairing_committed(
        &mut self,
        session: PairingId,
        result: Result<TrustChanged, TrustError>,
        out: &mut Vec<Output>,
    ) {
        if let Err(error) = &result {
            return self.session_fails(session, PairFailure::from_trust(error), out);
        }
        let Some(done) = self.pairing.sessions.remove(&session) else {
            return;
        };
        let Some(host) = done.peer_host() else {
            return;
        };
        out.push(Output::Shell(ShellWork::Pairing(PairingEvent {
            role: done.role,
            method: done.method(),
            outcome: Outcome::Succeeded { host },
        })));
        if done.introduce {
            self.introduce(host, &done.others);
        }
        Self::end_pairing(session, None, out);
        for call in self.pairing.watchers(session) {
            self.pairing.wanted.remove(&call);
            answered(call, Response::Pairing(PairNews::Paired(host)), out);
        }
        for call in done.presses {
            answered(call, Response::Pairing(PairNews::Paired(host)), out);
        }
        if let Some(call) = done.invitation
            && let Some(invitation) = self.pairing.invitations.get(&call)
        {
            if invitation.reusable {
                tells(call, PairNews::Paired(host), out);
            } else {
                answered(call, Response::Pairing(PairNews::Paired(host)), out);
                self.pairing_call_closed(call, out);
            }
        }
    }

    /// The carrier ended from the other side, with the status it ended
    /// with, if any.
    pub(crate) fn pairing_closed(
        &mut self,
        session: PairingId,
        status: Option<PairFailure>,
        out: &mut Vec<Output>,
    ) {
        let Some(current) = self.pairing.sessions.get(&session) else {
            return;
        };
        let refused = status.filter(|status| status.reason != Reason::Unspecified);
        match (current.role, current.stage) {
            (_, Stage::Committing) => {}
            (Role::Asker, Stage::Finishing) if refused.is_none() => self.commit_peer(session, out),
            (Role::Asker, _) => {
                self.session_fails(session, refused.unwrap_or_else(PairFailure::lost), out)
            }
            (Role::Asked, _) => self.session_fails(
                session,
                PairFailure::new(Reason::Withdrawn, "the device stopped asking"),
                out,
            ),
        }
    }

    /// A conversation's deadline ran out.
    pub(crate) fn pairing_timer(&mut self, session: PairingId, out: &mut Vec<Output>) {
        let Some(current) = self.pairing.sessions.get(&session) else {
            return;
        };
        match current.stage {
            Stage::Committing => {}
            Stage::Finishing => self.commit_peer(session, out),
            Stage::Comparing => self.session_fails(
                session,
                PairFailure::new(Reason::Timeout, "nobody answered in time"),
                out,
            ),
            Stage::AwaitAsk | Stage::AwaitReveal | Stage::AwaitAnswer => {
                self.session_fails(session, PairFailure::lost(), out)
            }
        }
    }

    /// A conversation came to nothing: the carrier ends with why, and so do
    /// the calls that were shown its number. An attempt that failed before
    /// any number leaves its call waiting: the driver has other addresses to
    /// try, and says when it has none.
    fn session_fails(&mut self, session: PairingId, failure: PairFailure, out: &mut Vec<Output>) {
        let Some(failed) = self.pairing.sessions.remove(&session) else {
            return;
        };
        if failed.holds_the_place() {
            self.pairing.rest_until_ms = self.timers.now_ms.saturating_add(REST_MS);
        }
        let shown = !matches!(
            failed.stage,
            Stage::AwaitAsk | Stage::AwaitReveal | Stage::AwaitAnswer
        );
        for call in self.pairing.watchers(session) {
            if shown {
                self.pairing.wanted.remove(&call);
                fails(call, failure.clone(), out);
            } else if let Some(wanted) = self.pairing.wanted.get_mut(&call) {
                wanted.session = None;
            }
        }
        for call in failed.presses.iter().copied() {
            fails(call, failure.clone(), out);
        }
        if shown
            && let Some(code) = failed.invitation
            && self.pairing.invitations.contains_key(&code)
            && !self
                .pairing
                .sessions
                .values()
                .any(|session| session.invitation == Some(code) && session.ours)
        {
            tells(code, PairNews::Left, out);
        }
        if shown {
            out.push(Output::Shell(ShellWork::Pairing(PairingEvent {
                role: failed.role,
                method: failed.method(),
                outcome: Outcome::Failed(failure.clone()),
            })));
        }
        Self::end_pairing(session, Some(failure), out);
    }

    // --- pairing over SSH -----------------------------------------------

    /// Trusts a peer whose identity an SSH exchange carried.
    pub(crate) fn pair_over_ssh(
        &mut self,
        call: CallId,
        local: &PairingIdentity,
        peer: PairingIdentity,
        over: OverSsh,
        out: &mut Vec<Output>,
    ) {
        let checked = validate_identity(&peer)
            .map_err(PairFailure::violation)
            .and_then(|host| {
                if is_self(local, &peer) {
                    return Err(PairFailure::self_pairing());
                }
                self.paired_under_another_key(host, &peer)?;
                Ok(host)
            });
        let host = match checked {
            Ok(host) => host,
            Err(failure) => return fails(call, failure, out),
        };
        // The side with the SSH destination dials.
        if over.target.is_none() {
            self.expect_link(host, out);
        }
        self.change_trust(
            TrustChange::Pair {
                host: Uuid::from_bytes(host.0),
                platform: peer.platform(),
                pubkey: peer.pubkey,
                name: peer.name,
                reachability: Some(Reachability::Ssh {
                    target: over.target.clone(),
                    addrs: over.addrs.iter().flat_map(|addr| addr.parse()).collect(),
                }),
                introduced_by: None,
            },
            Some(Waiter::Ssh { call, host, over }),
            out,
        );
    }

    /// An SSH pairing's commit is on the drive, or was refused.
    pub(crate) fn ssh_committed(
        &mut self,
        call: CallId,
        host: HostId,
        over: &OverSsh,
        result: Result<TrustChanged, TrustError>,
        out: &mut Vec<Output>,
    ) {
        if let Err(error) = &result {
            return fails(call, PairFailure::from_trust(error), out);
        }
        if over.introduce {
            let platform = self
                .trust()
                .entry(Uuid::from_bytes(host.0))
                .map_or(wire::Platform::Unspecified, |entry| entry.platform);
            let others = self.others(Some(host), platform);
            self.introduce(host, &others);
        }
        out.push(Output::Shell(ShellWork::Pairing(PairingEvent {
            role: if over.target.is_some() {
                Role::Asker
            } else {
                Role::Asked
            },
            method: Method::Ssh,
            outcome: Outcome::Succeeded { host },
        })));
        answered(call, Response::Pairing(PairNews::Paired(host)), out);
    }
}

#[cfg(test)]
mod tests;

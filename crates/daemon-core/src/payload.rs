//! What the core's inputs and outputs carry beyond names.
//!
//! Every payload is decoded: the driver turns bytes into these values on the
//! way in and these values into bytes on the way out, so the core never
//! sees a stream. Where the protocol already defines the message, the
//! payload is the generated message type. The rest are the core's own.

use std::sync::Arc;

pub use core_ring::{CarrierKind, ChannelError, PeerAddress, PublicKey, Source, TRUST_REVOKED};
use serde::{Deserialize, Serialize};

use crate::codec;
use crate::families::{Create, Refusal, Resume};
use crate::ids::{AgentId, HostId};

/// A link control frame: the hello, its acknowledgement, a neighbor coming
/// up or going down.
pub type LinkFrame = wire::LinkMessage;
/// Why a link closed, as the link protocol states it.
pub type LinkCloseReason = wire::LinkCloseReason;
/// One message of a pairing conversation.
pub type PairMessage = wire::PairMessage;
/// A frame to an agent process's control socket.
pub type ControlFrame = wire::CtlFrame;
/// What an agent is started with.
pub type AgentSpec = wire::AgentSpec;
/// Why a forwarder will not carry a link's packets to a destination.
pub type ForwardRefusal = wire::ForwardRefusal;

/// What a push carries: the notice as the outbox holds it, so producing it
/// interprets nothing, and who gets it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Push {
    pub host_id: Vec<u8>,
    pub agent_id: Vec<u8>,
    /// The revision that raised it.
    pub revision: u64,
    pub name: String,
    /// An encoded `amux.v1.Notice`; empty for a push of the node's own.
    pub notice: Vec<u8>,
    /// A finished terminal command, which a push says in place of a
    /// notice: under the terminals experiment, raised by the node rather
    /// than the core.
    pub terminal: Option<TerminalFinished>,
    /// The setup an agent in a sandbox proposes to its person, also in place
    /// of a notice.
    pub set_up: Option<SetUpProposed>,
    /// What an agent asks its person to allow because it takes a key, in
    /// place of a notice too.
    pub key: Option<KeyWanted>,
    pub recipients: Vec<PushRecipient>,
}

/// A setup that waits for its person's answer.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SetUpProposed {
    /// As its person calls it: `shop`.
    pub repository: String,
    /// It changes the setup there is.
    pub changes: bool,
}

/// A key that waits to be allowed: what whoever asks calls it, and the website
/// it would change something at or the command it would run, where it would.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct KeyWanted {
    pub key: String,
    pub changes: String,
    pub command: String,
}

/// A long command that finished in a terminal nobody watched.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TerminalFinished {
    pub terminal: String,
    pub command: String,
    pub exit_code: Option<i32>,
    pub duration_ms: u64,
}

/// A paired host that wants notifications.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PushRecipient {
    pub host_id: Vec<u8>,
    /// The public key a push to it is sealed to.
    pub push_key: Vec<u8>,
}

/// Where a Subscribe stream starts. The tail and the cap count outline
/// entries: a finished turn is one `turn` event with the items it draws
/// folded.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct Opening {
    /// How many of the newest entries a tail holds.
    pub(crate) tail: u32,
    /// A peer source's cursor, when it holds a block. With one, the
    /// stream opens with the outline records revised since where it can;
    /// without, and for every client, with a tail.
    pub(crate) cursor: Option<Cursor>,
}

/// What a peer source holds: everything through `revision`, taken under
/// `generation` of this origin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct Cursor {
    pub(crate) revision: u64,
    pub(crate) generation: u64,
}

/// A client's decoded request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ClientRequest {
    /// Opens a stream of an agent's session events: the opening cut, then
    /// every change.
    SubscribeSession {
        agent_id: Vec<u8>,
        /// How many of the newest outline entries it opens with.
        tail: u32,
    },
    /// A page of older outline entries.
    ListEntries(#[serde(with = "codec::message")] wire::ListEntriesRequest),
    /// A page of one turn's items.
    ListItems(#[serde(with = "codec::message")] wire::ListItemsRequest),
    /// Previews of a few of the person's messages.
    ListMessages(#[serde(with = "codec::message")] wire::ListMessagesRequest),
    /// One item in full.
    GetItem(#[serde(with = "codec::message")] wire::GetItemRequest),
    /// Opens a stream of the fleet: hosts and agent rows, CaughtUp, then
    /// every change.
    SubscribeInventory,
    /// Creates one of this host's agents and starts its process; answered
    /// with its row once the process said Hello, or ended. One in a new
    /// workspace is answered as soon as its row is written, its workspace
    /// still being made.
    CreateAgent(Box<Create>),
    /// Starts an exited agent's next incarnation; answered as a create is.
    ResumeAgent(Box<Resume>),
    /// Files the agent as the person asked; answered with its row. A
    /// settle of a live agent stops its process first and answers once it
    /// ended.
    SetFiling {
        agent: AgentId,
        filing: crate::Filing,
    },
    /// The person has seen the agent's finished turns up to `turn`;
    /// answered with nothing.
    MarkSeen {
        agent: AgentId,
        turn: u64,
    },
    /// What the agent asked its person to allow, whole, in place of what its
    /// row says of that; answered with nothing.
    SetApprovals {
        agent: AgentId,
        #[serde(with = "codec::message")]
        approvals: wire::AgentApprovals,
    },
    /// Kills the agent's process at once, as the stop deadline does.
    KillAgent {
        agent: AgentId,
    },
    /// Stops the agent and removes its rows and its directory; answered
    /// with nothing. `discard`: the person agreed to lose the uncommitted
    /// changes of a workspace the delete removes.
    DeleteAgent {
        agent: AgentId,
        discard: bool,
    },
    /// Renames the agent; answered with its row.
    RenameAgent {
        agent: AgentId,
        name: String,
    },
    /// A client's upload into one of this host's agents, with the hash of
    /// its bytes. The bytes travel apart from the request, which carries
    /// none, so the record keeps their length and not a copy.
    PutBlob {
        #[serde(with = "codec::message")]
        request: wire::PutBlobRequest,
        #[serde(with = "codec::hash")]
        hash: Vec<u8>,
        #[serde(with = "codec::sized")]
        bytes: Vec<u8>,
    },
    /// A replica's blob its origin sent, kept for the next reader.
    KeepBlob {
        agent_id: Vec<u8>,
        #[serde(with = "codec::hash")]
        hash: Vec<u8>,
        #[serde(with = "codec::sized")]
        bytes: Vec<u8>,
    },
    GetBlob(#[serde(with = "codec::message")] wire::GetBlobRequest),
    /// A write to one of this host's agents' reviews, under the reviews
    /// experiment.
    Review(Box<crate::reviews::Write>),
    /// Keep this machine's client's unsent draft of the agent.
    UpdateDraft {
        agent_id: Vec<u8>,
        #[serde(with = "codec::message")]
        draft: wire::Draft,
    },
    GetDraft {
        agent_id: Vec<u8>,
    },
    ListDrafts,
    /// A person started something from a folder that is no agent's here.
    KeepFolder {
        path: String,
    },
    /// Take a folder off the recent ones this host offers, until an agent
    /// starts there again.
    RemoveFolder {
        path: String,
    },
    /// A message for one of this host's agents, answered once the
    /// recipient accepted it. Its envelope id is set, and its sender is the
    /// caller as the host that took the call built it: a person, one of
    /// this host's agents, or a paired host's agent, a child's report
    /// included, which comes from the link's peer.
    SendMessage {
        #[serde(with = "codec::boxed")]
        envelope: Box<wire::Envelope>,
    },
    /// An agent, of this host or of a paired one, is calling on one of this
    /// host's agents, and its host states it is incarnation `incarnation`:
    /// a message, input or a resume the node passes on next. When the
    /// caller is the agent's parent, the agent's row records the newest
    /// incarnation of its parent heard from: its reports are for it.
    /// Anyone else's call records nothing. Answered once it is written.
    HeardFromCaller {
        agent: AgentId,
        caller: (HostId, AgentId),
        incarnation: u32,
    },
    /// A change of the trust store, answered once it is on the drive.
    ChangeTrust(crate::trust::TrustChange),
    /// Ignores a host not paired, or stops ignoring it; answered with
    /// nothing once it is kept.
    SetIgnored {
        host: crate::HostId,
        ignored: bool,
    },
    /// Lists a sandbox's chat as this device's person's other devices have
    /// it, until the sandbox is heard from: its own word replaces this one.
    /// Answered with nothing once it is kept.
    AwaitChat(#[serde(with = "codec::boxed")] Box<wire::Agent>),
    /// Writes nothing more to the store, for a machine about to sleep;
    /// answered with nothing, or [`CallError::Busy`] with an agent at work.
    Rest,
    /// Writes again; answered with nothing.
    Rouse,
    /// The person looked at the device list; answered with nothing.
    DevicesSeen,
    /// Asks a host to pair, named by its id or found at an address: a
    /// stream of [`PairNews`](crate::pairing::PairNews) that closing
    /// withdraws the ask.
    AskToPair {
        host: Option<HostId>,
        addrs: Vec<std::net::SocketAddr>,
    },
    /// Shows a code or link with this secret for as long as the call is
    /// held: a stream of [`PairNews`](crate::pairing::PairNews). It works
    /// once unless `reusable`.
    Invite {
        secret: crate::codec::Secret,
        reusable: bool,
        /// Whoever pairs by it is paired with this host's others too.
        introduce: bool,
    },
    /// Answers the ask `token` names, on either side of it: a yes is
    /// answered with the peer once the two are paired, a no with nothing.
    AnswerAsk {
        token: Vec<u8>,
        press: crate::pairing::Press,
    },
    /// Trusts a peer whose identity an SSH exchange carried.
    PairOverSsh {
        #[serde(with = "codec::message")]
        local: wire::PairingIdentity,
        #[serde(with = "codec::message")]
        peer: wire::PairingIdentity,
        over: crate::pairing::OverSsh,
    },
}

/// Why a message was not accepted.
#[derive(Clone, Debug, PartialEq)]
pub enum MessageRefusal {
    /// No agent with that id.
    NoAgent,
    /// The recipient lives on another host.
    OtherHost,
    /// The recipient's process was not connected in time.
    Unavailable,
    /// The recipient's answer was lost; the message may or may not have
    /// arrived.
    Lost,
    /// The recipient refused it.
    Rejected(wire::Rejected),
    /// The recipient's incarnation the message was for has ended.
    Stale,
    /// Resuming the recipient with it failed.
    Resume(Refusal),
    /// The store failed, in its own words.
    Store(String),
}

/// What a daemon asks a paired daemon for itself, on its PeerService,
/// decoded, as this host makes it of a paired host. A call a client makes
/// of another host's services is carried there unread and never passes
/// through the core.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum PeerRequest {
    /// PeerService.FollowAgents: a stream of this host's entry and its own
    /// agents, then every change.
    FollowAgents,
    /// PeerService.FollowSession: a stream of one of this host's agents'
    /// session events, from what came after the revision the peer's copy
    /// holds, or a tail.
    FollowSession(#[serde(with = "codec::message")] wire::FollowSessionRequest),
    /// PeerService.DeliverReport: a child's report to its parent on the
    /// called host. The host it reaches hands it on as a message from the
    /// child, as [`report_envelope`] spells it.
    DeliverReport(#[serde(with = "codec::message")] wire::DeliverReportRequest),
    /// PeerService.FetchItems: a page of one turn of one of this host's
    /// agents, whose request is this one field for field.
    ListItems(#[serde(with = "codec::message")] wire::ListItemsRequest),
    /// PeerService.FetchEntries: a page of one of this host's agents' older
    /// outline entries, whose request is this one field for field.
    ListEntries(#[serde(with = "codec::message")] wire::ListEntriesRequest),
    /// PeerService.FetchMessages: previews of a person's messages to one of
    /// this host's agents, whose request is this one field for field.
    ListMessages(#[serde(with = "codec::message")] wire::ListMessagesRequest),
    /// PeerService.Introduce: pair with this device too.
    Introduce(#[serde(with = "codec::message")] wire::PairingIdentity),
    /// PeerService.UnpairPeer: forget this device.
    UnpairPeer {
        host: HostId,
        /// When the person unpaired it; none to undo an introduction.
        unpaired_at_ms: Option<i64>,
    },
}

/// A paired host's call as it reaches this host's core: its reads, and
/// what it introduces. A device it has this host forget is unpaired as a
/// person's own unpairing is, links and all, which is the shell's.
/// A report it delivers reaches the core as a message from the child
/// ([`report_envelope`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum PeerRead {
    /// PeerService.FollowAgents.
    FollowAgents,
    /// PeerService.FollowSession.
    FollowSession(#[serde(with = "codec::message")] wire::FollowSessionRequest),
    /// PeerService.FetchItems.
    ListItems(#[serde(with = "codec::message")] wire::ListItemsRequest),
    /// PeerService.FetchEntries.
    ListEntries(#[serde(with = "codec::message")] wire::ListEntriesRequest),
    /// PeerService.FetchMessages.
    ListMessages(#[serde(with = "codec::message")] wire::ListMessagesRequest),
    /// PeerService.Introduce.
    Introduce(#[serde(with = "codec::message")] wire::PairingIdentity),
}

/// What a paired host's call is to this host's core when it is none of
/// [`PeerRead`]'s.
#[derive(Clone, Debug, PartialEq)]
pub enum PeerWrite {
    /// A child's report, handed on as a message.
    Report(Box<wire::DeliverReportRequest>),
    /// A device to unpair, as [`TrustChange::Forget`] says.
    Unpair {
        host: HostId,
        unpaired_at_ms: Option<i64>,
    },
}

impl PeerRequest {
    /// The request as the called host's core takes it.
    pub fn read(self) -> Result<PeerRead, PeerWrite> {
        match self {
            PeerRequest::FollowAgents => Ok(PeerRead::FollowAgents),
            PeerRequest::FollowSession(request) => Ok(PeerRead::FollowSession(request)),
            PeerRequest::ListItems(request) => Ok(PeerRead::ListItems(request)),
            PeerRequest::ListEntries(request) => Ok(PeerRead::ListEntries(request)),
            PeerRequest::ListMessages(request) => Ok(PeerRead::ListMessages(request)),
            PeerRequest::Introduce(device) => Ok(PeerRead::Introduce(device)),
            PeerRequest::DeliverReport(report) => Err(PeerWrite::Report(Box::new(report))),
            PeerRequest::UnpairPeer {
                host,
                unpaired_at_ms,
            } => Err(PeerWrite::Unpair {
                host,
                unpaired_at_ms,
            }),
        }
    }
}

/// A child's report as the parent's host hands it on to the parent: a
/// message from the child, one of the agents of `from`, the host whose
/// daemon delivered it, to the parent, one of `here`'s. The sender is the
/// calling host's, whoever its link authenticated, so a daemon reports only
/// for its own agents.
pub fn report_envelope(
    from: &[u8],
    here: &[u8],
    report: wire::DeliverReportRequest,
) -> wire::Envelope {
    wire::Envelope {
        id: report.id,
        from: Some(wire::Sender {
            value: Some(wire::sender::Value::Agent(wire::AgentSender {
                agent: Some(wire::AgentRef {
                    host_id: from.to_vec(),
                    agent_id: report.child_agent_id,
                }),
                name: report.child_name,
            })),
        }),
        to: Some(wire::AgentRef {
            host_id: here.to_vec(),
            agent_id: report.parent_agent_id,
        }),
        body: report.report.map(wire::envelope::Body::Report),
    }
}

/// A peer's whole reply to one of its unary calls.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum PeerReply {
    /// A page, for ListItems.
    Fetched(#[serde(with = "codec::message")] wire::ListItemsResponse),
    /// A page of entries, for ListEntries.
    Entries(#[serde(with = "codec::message")] wire::ListEntriesResponse),
    /// Previews, for ListMessages.
    Messages(#[serde(with = "codec::message")] wire::ListMessagesResponse),
    /// What the host made of an introduction.
    Introduced(#[serde(with = "codec::numbered")] wire::introduce_response::Outcome),
    /// DeliverReport and UnpairPeer answer with nothing.
    Done,
}

/// How a call this host made of a peer came back: its whole reply, one
/// event of the stream it opened, that stream's end, or why there is no
/// more. A unary call has one answer; a stream has an answer per event and
/// then [`Answer::Ended`] or [`Answer::Failed`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Answer {
    Reply(Box<PeerReply>),
    Session(#[serde(with = "codec::message")] wire::SessionEvent),
    Inventory(#[serde(with = "codec::message")] wire::InventoryEvent),
    Ended,
    Failed(PeerFailure),
}

impl Answer {
    /// Whether nothing more comes back of the call after this.
    pub fn is_last(&self) -> bool {
        !matches!(self, Answer::Session(_) | Answer::Inventory(_))
    }
}

/// Why a call made of a peer has no reply. Whether it went out is what a
/// caller decides on: one that never left may be tried again or held, one
/// that left may have been acted on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum PeerFailure {
    /// It never left: no link to the peer, the peer is not trusted, or no
    /// channel to it opened in time.
    NotSent,
    /// It never left: the relay carries no calls between hosts on the
    /// account's lapsed plan.
    Lapsed,
    /// It went out and no answer came back in time, or the link failed
    /// under it.
    Uncertain,
    /// The peer refused it, in its own words.
    Refused(#[serde(with = "codec::message")] wire::Error),
}

/// One reply, or one item of a streamed reply, to a call. Stream items are
/// shared, since the same event goes to every subscriber.
#[derive(Clone, Debug, PartialEq)]
pub enum Response {
    Session(Arc<wire::SessionEvent>),
    Inventory(Arc<wire::InventoryEvent>),
    Fetched(wire::ListItemsResponse),
    Entries(wire::ListEntriesResponse),
    Messages(wire::ListMessagesResponse),
    Item(wire::Item),
    /// A blob written, for PutBlob.
    Written(wire::BlobRef),
    /// A blob's bytes, for GetBlob: the shell reads them off the drive.
    Bytes(Vec<u8>),
    /// One of this host's agents' rows, as a registry call left it.
    Agent(Box<wire::Agent>),
    Draft(wire::Draft),
    /// The agents a draft is kept for.
    Drafted(Vec<Vec<u8>>),
    /// What a trust change did, once it is on the drive.
    Trust(crate::trust::TrustChanged),
    /// What an ask to pair or an invitation did next.
    Pairing(crate::pairing::PairNews),
    /// What became of a device a paired host introduced.
    Introduced(wire::IntroduceResponse),
    /// What a write to a review left.
    Review(Box<crate::reviews::Written>),
}

/// How a call ended.
#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    /// Answered in full; a stream ends here.
    Ok,
    Failed(CallError),
}

/// Why a call was refused or could not be answered.
#[derive(Clone, Debug, PartialEq)]
pub enum CallError {
    /// No agent with that id.
    NoAgent,
    /// The agent holds no item with this key.
    NoItem(String),
    /// The agent has no turn with this id.
    NoTurn(u64),
    /// An agent is at work, so the host does not rest.
    Busy,
    /// The caller's copy goes further than this host's own record, so the
    /// host lost what it had told of. It raises its generation, and the
    /// caller asks again.
    Behind,
    /// Older history is held by the agent's host, which cannot be reached.
    OriginUnreachable,
    /// The store failed, in its own words.
    Store(String),
    /// The registry refused the call or could not finish it.
    Registry(Refusal),
    /// The agent holds no blob with this hash, in hex.
    NoBlob(String),
    /// A blob could not be written or read.
    Blob(BlobRefusal),
    /// A message was not accepted.
    Message(MessageRefusal),
    /// A trust change was refused or could not be saved.
    Trust(crate::trust::TrustError),
    /// A pairing did not finish.
    Pairing(crate::pairing::PairFailure),
    /// A write to a review was refused.
    Review(crate::reviews::Refusal),
}

/// Why a blob call failed.
#[derive(Clone, Debug, PartialEq)]
pub enum BlobRefusal {
    /// A blob is written only into an agent this host runs.
    NotOwn,
    /// A blob hash is 32 bytes, not this many.
    BadHash(usize),
    /// The blob is over the attachment limit.
    TooLarge { name: String, size: u64 },
    /// Writing it failed; `full` when the drive is.
    Write { full: bool, words: String },
    /// Reading it failed.
    Read(String),
}

impl From<store::StoreError> for CallError {
    fn from(error: store::StoreError) -> Self {
        CallError::Store(error.to_string())
    }
}

/// What a job produced.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum JobResult {
    /// It did what it was asked.
    Done,
    /// It could not, in the driver's words.
    Failed(String),
    /// It was refused, as the driver said it to the caller.
    Refused(#[serde(with = "codec::message")] wire::Error),
    /// The next spec a resume starts from; none when the agent has none.
    Spec(#[serde(with = "codec::optional_boxed")] Option<Box<wire::AgentSpec>>),
    /// What a workspace job came to.
    Workspace(crate::workspaces::WorkspaceDone),
    /// What a reviews job came to.
    Review(crate::reviews::Done),
}

//! What a net is made of, and the drivers between its cores, as a value.
//!
//! Every host is a real `daemon_core::Daemon` over a real in-memory store,
//! held as its checkpoint and its store's dump, and every agent process a
//! real `agent_core::Agent` over the test kind's interpreter, held as its
//! value; an agent's journal is bytes on its host. A step restores the one
//! core it feeds over this thread's store and directories, steps it, and
//! takes it back, so a net clones, hashes and compares like any model's
//! state. A net that is none of a checker's keeps its cores alive instead
//! (see [`Cores`]).
//!
//! Everything the drivers do between the cores is a delivery waiting in a
//! lane: a peer's call on its way, the answers coming back, a timer that
//! fell due, a job's result, a dial reaching an agent's process, a control
//! frame, what a provider says. Each lane delivers in order, as one stream
//! or socket does; lanes interleave freely, as streams and sockets do.
//! Delivering one lane's first delivery is the one thing that moves the net
//! on its own; which lane goes next is the explorer's choice, a checker's
//! or a seed's. A call's message may be lost on its way, which breaks the
//! call as a reset stream does.
//!
//! Every host trusts the hosts it is linked with at an address of its own
//! in the net, and its core decides when to dial them, as on a real
//! network: a dial is answered with a link when the link between the two
//! is whole and both ends run, and is silence otherwise, until the link
//! can carry it or the core gives up on it. Nothing brings a link up but a
//! dial. A host that unpaired another lets go of its links and refuses it
//! from then on, and the other hears that it did.
//!
//! Two hosts pair over a connection of their own, as one asks the other
//! ([`Net::ask_peer`]): what their cores say goes from one to the other in
//! order, until either ends it or the link between them is cut.
//!
//! Time is the net's clock and moves only when it is advanced: a timer
//! armed for now is a delivery at once, one armed for later fires when the
//! clock passes it. Jobs are carried out by fakes, unless the net's cores
//! stand on a [`Ground`](super::Ground): nothing outside the agents' journals
//! is written, a kill ends the process at once, git reads find no
//! repository. A core asking for a dump, which every step whose
//! invariants break does, fails the net.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::fmt::{self, Debug};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use agent_core::{Agent, AgentValue, ConnId, Resumed};
use daemon_core::blobs::BLOBS;
use daemon_core::pairing::{Asking, Opened, PairFailure};
use daemon_core::payload::{
    Answer, CallError, CarrierKind, ClientRequest, JobResult, MessageRefusal, PairMessage,
    PeerFailure, PeerReply, PeerRequest, PeerWrite, Response, Status, report_envelope,
};
use daemon_core::reach::{AttemptOutcome, Dialling};
use daemon_core::trust::{Reachability, TrustChange, TrustChanged};
use daemon_core::{
    AgentId, AttemptId, CallId, Daemon, Ended, Fingerprint, HostId, Input, Job, JobId, LinkId,
    Output, PairingId, Presence, Settings, ShellWork, StartOptions, StepBudget, TimerId,
};
use interpret::testkind::TestKind;
use prost::Message as _;
use provider_script::Step;
use store::Sqlite;
use wire::{CtlFrame, Lifecycle, ctl_frame};

use super::cores::{AsValues, Cores};
use super::provider::{Provider, flatten, is_turn_end};
use crate::held::{Held, Slot};
use crate::lifecycle::{
    EXIT_CAUSE_LAST_STEP, EXITS_AT_TURN_END, cause_on_last_step, decided_in_its_time,
};
use crate::presence::{PRESENCE_FROM_LINKS, reads_by_links};
use crate::single_daemon::{
    COMMIT_BEFORE_BROADCAST, GENERATION_BUMPS_AFTER_UNCLEAN, GENERATION_BUMPS_ONLY_AFTER_UNCLEAN,
    answered_unheld, bumps_after_unclean, bumps_only_after_unclean,
};

type Kind = TestKind;

/// Where a net's clock starts.
pub const START_MS: u64 = 1_000_000;
/// The segment size the agents' journals rotate at.
const SEGMENT_BYTES: u64 = 1 << 20;

/// A value hashed by how it reads, for the core's messages that are not
/// hashable themselves; two that compare equal read alike.
#[derive(Clone, PartialEq)]
pub struct Dbg<T>(pub T);

impl<T: Debug> Hash for Dbg<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        format!("{:?}", self.0).hash(state);
    }
}

impl<T: PartialEq> Eq for Dbg<T> {}

impl<T: Debug> Debug for Dbg<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// An agent's lifecycle and interpreter, as the agent core gives them.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct Core(pub(super) AgentValue);

impl Debug for Core {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("agent core")
    }
}

use crate::held::Dir;
pub use crate::held::{Journal, journal_end};

/// Appends a framed step as the journal writer does: an empty step writes
/// nothing, and a frame that would take a non-empty segment past its size
/// starts the next. Returns the segment written to, by its start, and the
/// frame.
fn append(journal: &mut Journal, step: &wire::Step) -> Option<(u64, Vec<u8>)> {
    if step.encoded_len() == 0 {
        return None;
    }
    let frame = journal::encode_frame(step);
    let end = journal_end(journal);
    match journal.last_entry() {
        Some(mut last)
            if last.get().is_empty()
                || last.get().len() as u64 + frame.len() as u64 <= SEGMENT_BYTES =>
        {
            last.get_mut().extend_from_slice(&frame);
            Some((*last.key(), frame))
        }
        _ => {
            journal.insert(end, frame.clone());
            Some((end, frame))
        }
    }
}

/// What a host's step broke of the promises judged as it steps, if it
/// broke one: what it answered that its store does not hold, and how it
/// reads another host against the links up to it.
fn judge_step(
    daemon: &Daemon,
    out: &[Output],
    kind: &str,
    name: &str,
    others: &[(HostId, &str)],
) -> Option<(&'static str, String)> {
    if let Some(row) = answered_unheld(daemon, out) {
        let what = format!("{name} answered {row} on {kind} before its store held it");
        return Some((COMMIT_BEFORE_BROADCAST, what));
    }
    if let Some(broken) = crate::subagents::judge(daemon, out) {
        let what = format!("{name} after {kind}: {}", broken.detail);
        return Some((broken.promise, what));
    }
    for &(other, other_name) in others {
        let now = daemon.presence().view(other);
        // No relay in the net refuses a host for the account's plan.
        if !reads_by_links(&now, false) {
            let what = format!(
                "{name} read {other_name} {:?} over {:?} after {kind}",
                now.presence, now.routes
            );
            return Some((PRESENCE_FROM_LINKS, what));
        }
    }
    None
}

/// Whether the process plays a recorded journal with steps still to write.
fn plays_on(plan: &Plan, w: &World, p: usize) -> bool {
    let agent = w.processes[p].agent;
    plan.recorded
        .get(&agent)
        .is_some_and(|journal| w.played.get(&agent).copied().unwrap_or(0) < journal.len())
}

/// The incarnation end the journal's newest step records, if it records
/// one: its cause and detail.
fn last_end(journal: &Journal) -> Option<(i32, Option<String>)> {
    let (_, bytes) = journal.iter().rev().find(|(_, bytes)| !bytes.is_empty())?;
    let mut newest = None;
    let mut at = 0;
    while let journal::Frame::Whole(step, length) = journal::decode_frame(&bytes[at..]) {
        newest = Some(step);
        at += length;
    }
    let end = newest?.incarnation_end?;
    Some((end.cause, end.detail))
}

/// Why a net failed: what its cores reported, or what its drivers could
/// not do.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Failure {
    /// A core asked for a dump: a broken invariant its own step checks.
    Dump(String),
    /// The drivers met something no driver should: a spec naming no agent.
    Driver(String),
    /// A promise a machine's own model checks, judged here as the net
    /// steps, broke: the promise, and what broke it.
    Broke(&'static str, String),
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failure::Dump(what) | Failure::Driver(what) => f.write_str(what),
            Failure::Broke(promise, what) => write!(f, "{what}, breaking \"{promise}\""),
        }
    }
}

/// What does not change as a net runs: who its hosts are, and its agents'
/// names and scripts, or the recorded journals they play.
#[derive(Clone, Debug, Default)]
struct Plan {
    hosts: Vec<HostPlan>,
    names: BTreeMap<AgentId, String>,
    scripts: BTreeMap<AgentId, Vec<Step>>,
    /// The steps of a recorded journal an agent's process writes as its
    /// own, one at a time, in place of its core's.
    recorded: BTreeMap<AgentId, Vec<wire::Step>>,
    /// Whether deliveries are written down as they are made.
    tracing: bool,
}

#[derive(Clone, Debug)]
struct HostPlan {
    name: String,
    id: HostId,
    /// The hosts it trusts: the ones the topology links it to.
    trusted: Vec<HostId>,
    /// What its daemon is configured with at every start.
    settings: Settings,
}

/// One host: its core while it runs and its store, its agents' journals,
/// and what its driver holds.
#[derive(Clone, Debug)]
pub struct HostState {
    /// The core as its checkpoint, empty while the daemon is down, and the
    /// store as its dump: what reached the drive. Empty in a net that keeps
    /// its cores alive, which holds them itself.
    pub(super) held: Held,
    /// The core as a checker tells it apart, while it runs.
    pub(super) print: Option<Fingerprint>,
    up: bool,
    /// The machine's boot: a new one after each unclean reboot.
    boot: u32,
    /// What the last start recorded of its run, as the installation keeps
    /// it beside the store, synced.
    run: Option<RunRecord>,
    /// The clocks its core was last told: the net's and link time.
    ticked: Option<(u64, u64)>,
    /// Timers its core armed for later, by when they fall due on the
    /// net's clock.
    timers: BTreeMap<TimerId, u64>,
    /// The ids its driver gives calls arriving from clients and peers.
    next_call: u64,
    next_link: u64,
    next_pairing: u64,
    pub(super) journals: BTreeMap<AgentId, Journal>,
}

/// The installation's record of its last run: the boot it started under,
/// whether it shut down cleanly, and the generation it ran under.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct RunRecord {
    boot: u32,
    clean: bool,
    counter: u64,
}

impl HostState {
    /// The generation the host runs under, or ran under last.
    fn generation(&self) -> u64 {
        self.run.map_or(1, |run| run.counter)
    }
}

/// A link between two hosts, and each end's id for it while it is up.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Link {
    a: usize,
    b: usize,
    severed: bool,
    live: Option<(LinkId, LinkId)>,
}

/// One agent process: its core, its provider and its connection to its
/// daemon.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Process {
    pub host: usize,
    pub agent: AgentId,
    /// Its core while it runs, in a net held as a value.
    pub(super) core: Option<Core>,
    provider: Provider,
    pub running: bool,
    /// The connection to its daemon, as both ends know it.
    pub conn: Option<ConnId>,
    conns: u64,
    /// Agent messages the daemon wrote on the connection, awaiting their
    /// verdict.
    written: BTreeSet<Vec<u8>>,
    /// A person's inputs the shell relayed to it, by input id, with the
    /// verdict once it came.
    relayed: BTreeMap<Vec<u8>, Option<Dbg<wire::SendInputResponse>>>,
    timers: BTreeMap<agent_core::TimerId, u64>,
}

/// A call a host made of a peer, as the drivers between them carry it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Outgoing {
    to: usize,
    /// The id the serving host's driver gave it.
    served: CallId,
    stream: bool,
    /// The serving host has stepped the request.
    arrived: bool,
    /// A unary call's reply, held until the call ends.
    reply: Option<Dbg<PeerReply>>,
    /// The reply a call that ends well with nothing said answers with.
    silent: Option<Dbg<PeerReply>>,
}

/// A client's call on a host: what came back, and how it ended.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ClientCall {
    responses: Vec<Dbg<Response>>,
    ended: Option<Dbg<Status>>,
}

impl ClientCall {
    /// What the host answered, in order.
    pub fn responses(&self) -> impl Iterator<Item = &Response> {
        self.responses.iter().map(|response| &response.0)
    }

    pub fn response_count(&self) -> usize {
        self.responses.len()
    }

    /// How the call ended, once it has.
    pub fn ended(&self) -> Option<&Status> {
        self.ended.as_ref().map(|status| &status.0)
    }
}

/// One ordered way deliveries travel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Lane {
    /// A timer of a host's core that fell due.
    Timer(usize, TimerId),
    /// A job a host's core asked for, and its result.
    Job(usize, JobId),
    /// What a host's driver hears of its link to another host, in order.
    Link(usize, usize),
    /// What a pairing conversation brings a host from its other side.
    Pairing(usize, PairingId),
    /// A host's own driver telling its core what it saw at once.
    Local(usize),
    /// A call a host made, on its way to the host it went to.
    Request(usize, CallId),
    /// What comes back of that call.
    Answer(usize, CallId),
    /// A daemon dialling a process.
    Dial(usize),
    /// A daemon's frames to a process on one connection.
    ToAgent(usize, ConnId),
    /// A process's frames to its daemon on one connection, then its close.
    FromAgent(usize, ConnId),
    AgentTimer(usize, agent_core::TimerId),
    AgentJob(usize, agent_core::JobId),
    /// What a process's provider says, one fact at a time, whenever it has
    /// something to say.
    Provider(usize),
}

// A host's input is held inline, as the core holds it: boxing it would add
// an allocation to every clone of every state the checker explores.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Delivery {
    Host(usize, Dbg<Input>),
    /// A paired host's call of host `h`'s peer service, as it went on the
    /// link: node's peer edge hands its reads to the core, and a child's
    /// report as the message from the child [`report_envelope`] spells.
    Peer(usize, HostId, CallId, Dbg<PeerRequest>),
    Agent(usize, Dbg<agent_core::Input>),
    /// The job runs when it is delivered, then its host hears its result.
    Job(usize, JobId, Dbg<Job>),
    /// The daemon's dial reaches the process: it connects, or finds it
    /// gone.
    Dial(usize),
    /// The process's frame reaches its daemon.
    Frame(usize, ConnId, Dbg<CtlFrame>),
    /// The process's end reaches its daemon as the connection closing.
    Closed(usize, ConnId),
}

fn host(h: usize, input: Input) -> Delivery {
    Delivery::Host(h, Dbg(input))
}

fn agent(p: usize, input: agent_core::Input) -> Delivery {
    Delivery::Agent(p, Dbg(input))
}

/// Everything that changes as a net runs.
#[derive(Clone, Debug)]
struct World {
    now_ms: u64,
    /// How far link time runs ahead of the net's clock: it runs with it,
    /// and on by itself while a cut link goes unnoticed.
    link_ahead_ms: u64,
    hosts: Vec<HostState>,
    links: Vec<Link>,
    processes: Vec<Process>,
    /// Each agent's running process.
    running: BTreeMap<AgentId, usize>,
    /// Each agent's newest spec, for the next incarnation's.
    specs: BTreeMap<AgentId, Dbg<wire::AgentSpec>>,
    /// Where each agent's interpreter stood when its last process ended.
    resumes: BTreeMap<AgentId, Vec<u8>>,
    lanes: BTreeMap<Lane, VecDeque<Delivery>>,
    /// The dials out, from a host to the host it dials, each under its
    /// core's attempt; a core has one out to a host at a time.
    dialling: BTreeMap<(usize, usize), AttemptId>,
    /// The hosts each host has unpaired and not paired with since: it
    /// refuses their dials, and says why.
    unpaired: BTreeSet<(usize, usize)>,
    /// The other side of each pairing conversation, by the side that has
    /// not ended its own.
    pairings: BTreeMap<(usize, PairingId), (usize, PairingId)>,
    /// How each conversation that came to nothing did, until who asked
    /// takes it.
    fell_through: BTreeMap<(usize, PairingId), PairFailure>,
    outgoing: BTreeMap<(usize, CallId), Outgoing>,
    /// Calls a host serves for a peer: the caller and its id for each.
    served: BTreeMap<(usize, CallId), (usize, CallId)>,
    clients: BTreeMap<(usize, CallId), ClientCall>,
    /// Waits for an agent's directory to come free: its host, the job, the
    /// agent, and when its patience runs out.
    unlocking: Vec<(usize, JobId, AgentId, u64)>,
    gates: BTreeSet<String>,
    /// How many steps of its recorded journal each agent playing one has
    /// written, in any of its processes.
    played: BTreeMap<AgentId, usize>,
    /// How much of its script each agent told its as it goes
    /// ([`Net::go_on`]) had played when its last process ended: its next
    /// one goes on from there, where a scripted agent's begins again.
    told: BTreeMap<AgentId, usize>,
    /// What each host announces of itself as a link to it comes up, as its
    /// driver's handshake does: only for the hosts whose own entry was fed
    /// from outside, so a net that never feeds one runs as it did.
    announced: BTreeMap<usize, wire::Host>,
    failure: Option<Failure>,
}

/// A topology's daemons and agents as cores, and what is on its way
/// between them: with its cores [`AsValues`] a value, compared and hashed by
/// what changes as it runs.
#[derive(Clone)]
pub struct Net<C = AsValues> {
    plan: Arc<Plan>,
    cores: C,
    w: World,
    /// One line per delivery, when tracing.
    trace: Vec<String>,
    /// What the agents wrote to their providers, when tracing.
    written: Vec<(AgentId, Vec<u8>)>,
    /// Deliveries made.
    steps: u64,
}

/// What tells two nets apart: the cores by their fingerprints, the calls
/// a core made under the ids its fingerprint gives them wherever the
/// drivers hold them, and everything else as it is but the counters the
/// drivers mint ids from, since an id is only ever compared with the ids in
/// use.
#[derive(PartialEq, Eq, Hash)]
struct Canon<'a> {
    now_ms: u64,
    link_ahead_ms: u64,
    hosts: Vec<HostCanon<'a>>,
    links: &'a [Link],
    processes: Vec<ProcessCanon<'a>>,
    running: &'a BTreeMap<AgentId, usize>,
    specs: &'a BTreeMap<AgentId, Dbg<wire::AgentSpec>>,
    resumes: &'a BTreeMap<AgentId, Vec<u8>>,
    lanes: Vec<(Lane, Vec<DeliveryCanon<'a>>)>,
    /// Without the attempts: each is the one its core has out to the host.
    dialling: Vec<(usize, usize)>,
    unpaired: &'a BTreeSet<(usize, usize)>,
    pairings: &'a BTreeMap<(usize, PairingId), (usize, PairingId)>,
    fell_through: &'a BTreeMap<(usize, PairingId), PairFailure>,
    outgoing: Vec<((usize, CallId), &'a Outgoing)>,
    served: Vec<((usize, CallId), (usize, CallId))>,
    clients: &'a BTreeMap<(usize, CallId), ClientCall>,
    unlocking: Vec<(usize, JobId, AgentId, u64)>,
    gates: &'a BTreeSet<String>,
    played: &'a BTreeMap<AgentId, usize>,
    failure: &'a Option<Failure>,
}

#[derive(PartialEq, Eq, Hash)]
struct HostCanon<'a> {
    print: Option<&'a [u8]>,
    store: &'a store::Dump,
    up: bool,
    boot: u32,
    run: Option<RunRecord>,
    ticked: Option<(u64, u64)>,
    timers: &'a BTreeMap<TimerId, u64>,
    journals: &'a BTreeMap<AgentId, Journal>,
}

#[derive(PartialEq, Eq, Hash)]
struct ProcessCanon<'a> {
    host: usize,
    agent: AgentId,
    core: Option<&'a Core>,
    provider: &'a Provider,
    running: bool,
    conn: Option<ConnId>,
    written: &'a BTreeSet<Vec<u8>>,
    relayed: &'a BTreeMap<Vec<u8>, Option<Dbg<wire::SendInputResponse>>>,
    timers: &'a BTreeMap<agent_core::TimerId, u64>,
}

#[derive(PartialEq, Eq, Hash, Debug)]
enum DeliveryCanon<'a> {
    As(&'a Delivery),
    /// An answer to a call its host made, under the call's canonical id.
    Answer(usize, CallId, DbgRef<'a, Answer>),
    /// A job its host asked for, under the job's canonical id.
    Job(usize, JobId, &'a Dbg<Job>),
    /// A job's result, under the job's canonical id.
    JobDone(usize, JobId, DbgRef<'a, JobResult>),
    /// How a dial ended, under the attempt's canonical id.
    AttemptEnded(usize, HostId, AttemptId, DbgRef<'a, AttemptOutcome>),
}

/// A borrowed value hashed by how it reads.
#[derive(PartialEq, Debug)]
struct DbgRef<'a, T>(&'a T);

impl<T: Debug> Hash for DbgRef<'_, T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        format!("{:?}", self.0).hash(state);
    }
}

impl<T: PartialEq> Eq for DbgRef<'_, T> {}

impl World {
    fn canon(&self) -> Canon<'_> {
        let calls = |h: usize| self.hosts[h].print.as_ref().map(|print| &print.calls);
        let call = |h: usize, call: CallId| {
            calls(h).map_or(call, |calls| {
                calls.get(&call).copied().unwrap_or(CallId(u64::MAX))
            })
        };
        let job = |h: usize, job: JobId| {
            self.hosts[h].print.as_ref().map_or(job, |print| {
                print.jobs.get(&job).copied().unwrap_or(JobId(u64::MAX))
            })
        };
        let attempt = |h: usize, attempt: AttemptId| {
            self.hosts[h].print.as_ref().map_or(attempt, |print| {
                print
                    .attempts
                    .get(&attempt)
                    .copied()
                    .unwrap_or(AttemptId(u64::MAX))
            })
        };
        let lane = |lane: Lane| match lane {
            Lane::Request(h, c) => Lane::Request(h, call(h, c)),
            Lane::Answer(h, c) => Lane::Answer(h, call(h, c)),
            Lane::Job(h, j) => Lane::Job(h, job(h, j)),
            other => other,
        };
        let mut lanes: Vec<(Lane, Vec<DeliveryCanon<'_>>)> = self
            .lanes
            .iter()
            .map(|(&at, queue)| {
                let queue = queue
                    .iter()
                    .map(|delivery| match delivery {
                        Delivery::Host(h, Dbg(Input::PeerAnswer { call: c, answer })) => {
                            DeliveryCanon::Answer(*h, call(*h, *c), DbgRef(answer))
                        }
                        Delivery::Job(h, j, op) => DeliveryCanon::Job(*h, job(*h, *j), op),
                        Delivery::Host(h, Dbg(Input::JobDone { job: j, result })) => {
                            DeliveryCanon::JobDone(*h, job(*h, *j), DbgRef(result))
                        }
                        Delivery::Host(
                            h,
                            Dbg(Input::AttemptEnded {
                                host,
                                attempt: a,
                                outcome,
                            }),
                        ) => {
                            DeliveryCanon::AttemptEnded(*h, *host, attempt(*h, *a), DbgRef(outcome))
                        }
                        other => DeliveryCanon::As(other),
                    })
                    .collect();
                (lane(at), queue)
            })
            .collect();
        lanes.sort_by_key(|(lane, _)| *lane);
        let mut outgoing: Vec<((usize, CallId), &Outgoing)> = self
            .outgoing
            .iter()
            .map(|(&(h, c), outgoing)| ((h, call(h, c)), outgoing))
            .collect();
        outgoing.sort_by_key(|(key, _)| *key);
        Canon {
            now_ms: self.now_ms,
            link_ahead_ms: self.link_ahead_ms,
            hosts: self
                .hosts
                .iter()
                .map(|host| HostCanon {
                    print: host.print.as_ref().map(|print| print.state.as_slice()),
                    store: &host.held.store,
                    up: host.up,
                    boot: host.boot,
                    run: host.run,
                    ticked: host.ticked,
                    timers: &host.timers,
                    journals: &host.journals,
                })
                .collect(),
            links: &self.links,
            processes: self
                .processes
                .iter()
                .map(|process| ProcessCanon {
                    host: process.host,
                    agent: process.agent,
                    core: process.core.as_ref(),
                    provider: &process.provider,
                    running: process.running,
                    conn: process.conn,
                    written: &process.written,
                    relayed: &process.relayed,
                    timers: &process.timers,
                })
                .collect(),
            running: &self.running,
            specs: &self.specs,
            resumes: &self.resumes,
            lanes,
            dialling: self.dialling.keys().copied().collect(),
            unpaired: &self.unpaired,
            pairings: &self.pairings,
            fell_through: &self.fell_through,
            outgoing,
            served: self
                .served
                .iter()
                .map(|(&key, &(caller, c))| (key, (caller, call(caller, c))))
                .collect(),
            clients: &self.clients,
            unlocking: self
                .unlocking
                .iter()
                .map(|&(h, j, agent, until)| (h, job(h, j), agent, until))
                .collect(),
            gates: &self.gates,
            played: &self.played,
            failure: &self.failure,
        }
    }
}

impl PartialEq for Net {
    fn eq(&self, other: &Self) -> bool {
        self.w.canon() == other.w.canon()
    }
}

impl Eq for Net {}

impl Hash for Net {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.w.canon().hash(state);
    }
}

impl<C> Debug for Net<C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let lanes: Vec<String> = self
            .w
            .lanes
            .iter()
            .map(|(lane, queue)| format!("{lane:?} x{}", queue.len()))
            .collect();
        f.debug_struct("Net")
            .field("now_ms", &self.w.now_ms)
            .field(
                "up",
                &self.w.hosts.iter().map(|host| host.up).collect::<Vec<_>>(),
            )
            .field(
                "links",
                &self
                    .w
                    .links
                    .iter()
                    .map(|link| (link.severed, link.live.is_some()))
                    .collect::<Vec<_>>(),
            )
            .field(
                "processes",
                &self
                    .w
                    .processes
                    .iter()
                    .map(|process| (process.running, process.conn))
                    .collect::<Vec<_>>(),
            )
            .field("lanes", &lanes)
            .field(
                "timers",
                &self
                    .w
                    .hosts
                    .iter()
                    .map(|host| &host.timers)
                    .collect::<Vec<_>>(),
            )
            .field("failure", &self.w.failure)
            .finish()
    }
}

impl Net {
    /// An empty net; `tracing` writes each delivery down as it is made.
    pub fn new(tracing: bool) -> Self {
        Self::of(AsValues, tracing)
    }

    /// Reads two hosts' stores side by side, as their drives hold them.
    pub fn read_two<R>(&self, a: usize, b: usize, read: impl FnOnce(&Sqlite, &Sqlite) -> R) -> R {
        let (ia, ib) = (self.plan.hosts[a].id, self.plan.hosts[b].id);
        assert_ne!(ia, ib, "two hosts read side by side are two");
        with_scratch(|scratch| {
            scratch.of(ia);
            let (mut slot_a, dir_a) = scratch.hosts.remove(&ia).expect("just made");
            let result = scratch
                .of(ib)
                .0
                .read(&self.w.hosts[b].held.store, |store_b| {
                    slot_a.read(&self.w.hosts[a].held.store, |store_a| {
                        read(store_a, store_b)
                    })
                });
            scratch.hosts.insert(ia, (slot_a, dir_a));
            result
        })
    }
}

impl<C: Cores> Net<C> {
    /// An empty net whose cores `cores` holds.
    pub fn of(cores: C, tracing: bool) -> Self {
        crate::share_sqlite_across_threads();
        Self {
            plan: Arc::new(Plan {
                tracing,
                ..Plan::default()
            }),
            cores,
            w: World {
                now_ms: START_MS,
                link_ahead_ms: 0,
                hosts: Vec::new(),
                links: Vec::new(),
                processes: Vec::new(),
                running: BTreeMap::new(),
                specs: BTreeMap::new(),
                resumes: BTreeMap::new(),
                played: BTreeMap::new(),
                told: BTreeMap::new(),
                lanes: BTreeMap::new(),
                dialling: BTreeMap::new(),
                unpaired: BTreeSet::new(),
                pairings: BTreeMap::new(),
                fell_through: BTreeMap::new(),
                outgoing: BTreeMap::new(),
                served: BTreeMap::new(),
                clients: BTreeMap::new(),
                unlocking: Vec::new(),
                gates: BTreeSet::new(),
                announced: BTreeMap::new(),
                failure: None,
            },
            trace: Vec::new(),
            written: Vec::new(),
            steps: 0,
        }
    }

    /// Adds a host, its daemon not yet started, trusting `trusted`.
    pub fn add_host(&mut self, name: &str, id: HostId, trusted: Vec<HostId>) -> usize {
        Arc::make_mut(&mut self.plan).hosts.push(HostPlan {
            name: name.to_owned(),
            id,
            trusted,
            settings: Settings::default(),
        });
        let held = self.cores.added(id);
        self.w.hosts.push(HostState {
            held,
            print: None,
            up: false,
            boot: 0,
            run: None,
            ticked: None,
            timers: BTreeMap::new(),
            next_call: 0,
            next_link: 0,
            next_pairing: 0,
            journals: BTreeMap::new(),
        });
        self.w.hosts.len() - 1
    }

    /// Configures the host's daemon with `settings` from its next start
    /// on, where a story needs other than the product's.
    pub fn configure(&mut self, h: usize, settings: Settings) {
        Arc::make_mut(&mut self.plan).hosts[h].settings = settings;
    }

    /// Adds a link between two hosts, down until both ends run.
    pub fn add_link(&mut self, a: usize, b: usize) -> usize {
        self.w.links.push(Link {
            a,
            b,
            severed: false,
            live: None,
        });
        self.w.links.len() - 1
    }

    /// Names an agent and gives it the script its provider plays.
    pub fn add_agent(&mut self, agent: AgentId, name: &str, script: &[Step]) {
        let plan = Arc::make_mut(&mut self.plan);
        plan.names.insert(agent, name.to_owned());
        plan.scripts.insert(agent, flatten(script));
    }

    /// The agent's provider goes on to `steps` at once: in the turn that
    /// runs, once it has played what it has left, or in one it starts by
    /// itself.
    pub fn go_on(&mut self, agent: AgentId, steps: &[Step]) {
        let plan = Arc::make_mut(&mut self.plan);
        let script = plan.scripts.entry(agent).or_default();
        script.extend(flatten(steps));
        self.w.told.entry(agent).or_default();
        if let Some(&p) = self.w.running.get(&agent) {
            self.w.processes[p].provider.go_on(script);
        }
    }

    /// The agent's provider says this now, whatever its script is at.
    pub fn provider_says(&mut self, agent: AgentId, fact: &serde_json::Value) {
        let p = self.w.running[&agent];
        self.w.processes[p].provider.says(fact);
    }

    /// Takes what has been written to the agents' providers, oldest first,
    /// when tracing.
    pub fn take_written(&mut self) -> Vec<(AgentId, Vec<u8>)> {
        std::mem::take(&mut self.written)
    }

    /// Names an agent whose process plays a recorded journal: on its
    /// provider's lane it writes the journal's next step and nudges its
    /// daemon, as a process whose provider said that much would, while its
    /// core keeps the control protocol and writes nothing of its own. The
    /// steps are the journal's from its initial snapshot on; its daemon
    /// reads them as the agent's whatever its core has heard.
    pub fn add_agent_playing(&mut self, agent: AgentId, name: &str, journal: Vec<wire::Step>) {
        let plan = Arc::make_mut(&mut self.plan);
        plan.names.insert(agent, name.to_owned());
        plan.recorded.insert(agent, journal);
    }

    pub fn hosts(&self) -> usize {
        self.w.hosts.len()
    }

    pub fn host_id(&self, h: usize) -> HostId {
        self.plan.hosts[h].id
    }

    pub fn host_name(&self, h: usize) -> &str {
        &self.plan.hosts[h].name
    }

    pub fn host_index(&self, id: HostId) -> Option<usize> {
        self.plan.hosts.iter().position(|host| host.id == id)
    }

    pub fn is_up(&self, h: usize) -> bool {
        self.w.hosts[h].up
    }

    pub fn generation(&self, h: usize) -> u64 {
        self.w.hosts[h].generation()
    }

    pub fn now_ms(&self) -> u64 {
        self.w.now_ms
    }

    /// Whether the net failed by breaking `promise`.
    pub fn broke(&self, promise: &str) -> bool {
        matches!(self.failure(), Some(Failure::Broke(broke, _)) if *broke == promise)
    }

    pub fn failure(&self) -> Option<&Failure> {
        self.w.failure.as_ref()
    }

    /// The trace since it was last taken.
    pub fn take_trace(&mut self) -> Vec<String> {
        std::mem::take(&mut self.trace)
    }

    /// Every delivery made so far, one line each, when tracing.
    pub fn trace(&self) -> &[String] {
        &self.trace
    }

    pub fn steps(&self) -> u64 {
        self.steps
    }

    pub fn links(&self) -> usize {
        self.w.links.len()
    }

    /// The link's two hosts.
    pub fn link_ends(&self, l: usize) -> (usize, usize) {
        (self.w.links[l].a, self.w.links[l].b)
    }

    pub fn is_severed(&self, l: usize) -> bool {
        self.w.links[l].severed
    }

    /// Whether both ends of the link have heard everything their drivers
    /// had to tell them of it.
    pub fn link_heard(&self, l: usize) -> bool {
        let Link { a, b, .. } = self.w.links[l];
        !self.w.lanes.contains_key(&Lane::Link(a, b))
            && !self.w.lanes.contains_key(&Lane::Link(b, a))
    }

    pub fn is_live(&self, l: usize) -> bool {
        self.w.links[l].live.is_some()
    }

    pub fn processes(&self) -> &[Process] {
        &self.w.processes
    }

    /// The agent's running process.
    pub fn process_of(&self, agent: AgentId) -> Option<usize> {
        self.w.running.get(&agent).copied()
    }

    pub fn client(&self, h: usize, call: CallId) -> Option<&ClientCall> {
        self.w.clients.get(&(h, call))
    }

    /// The client's call, taken from the net once its client is done
    /// reading it.
    pub fn take_client(&mut self, h: usize, call: CallId) -> Option<ClientCall> {
        self.w.clients.remove(&(h, call))
    }

    /// What the host answered the client since this was last asked, taken
    /// from the net; how the call ended stays to be read.
    pub fn hear_client(&mut self, h: usize, call: CallId) -> Vec<Response> {
        let Some(client) = self.w.clients.get_mut(&(h, call)) else {
            return Vec::new();
        };
        let said = std::mem::take(&mut client.responses);
        said.into_iter().map(|response| response.0).collect()
    }

    /// The verdict on a person's input relayed to the process, once it
    /// came.
    pub fn verdict(&self, p: usize, input_id: &[u8]) -> Option<&wire::SendInputResponse> {
        self.w.processes[p]
            .relayed
            .get(input_id)?
            .as_ref()
            .map(|verdict| &verdict.0)
    }

    /// The person's input ids relayed to the process, each with whether
    /// its verdict came.
    pub fn relayed(
        &self,
        p: usize,
    ) -> impl Iterator<Item = (&[u8], Option<&wire::SendInputResponse>)> {
        self.w.processes[p]
            .relayed
            .iter()
            .map(|(id, verdict)| (id.as_slice(), verdict.as_ref().map(|verdict| &verdict.0)))
    }

    /// Forgets a relayed input once its verdict has been read.
    pub fn forget_relayed(&mut self, p: usize, input_id: &[u8]) {
        self.w.processes[p].relayed.remove(input_id);
    }

    pub fn open_gate(&mut self, name: &str) {
        self.w.gates.insert(name.to_owned());
    }

    /// The agent's journal on its host, as the drive holds it.
    pub fn journal(&self, h: usize, agent: AgentId) -> Option<&Journal> {
        self.w.hosts[h].journals.get(&agent)
    }

    /// Reads a host's store while its daemon runs.
    pub fn read<R>(&self, h: usize, read: impl FnOnce(&Sqlite) -> R) -> Option<R> {
        self.w.hosts[h].up.then(|| self.read_held(h, read))
    }

    /// Reads a host's store as the drive holds it, whether its daemon runs
    /// or not.
    pub fn read_held<R>(&self, h: usize, read: impl FnOnce(&Sqlite) -> R) -> R {
        let id = self.plan.hosts[h].id;
        self.cores.read_store(id, &self.w.hosts[h], read)
    }

    /// Writes a host's store while its daemon is down.
    pub fn write_held<R>(&mut self, h: usize, write: impl FnOnce(&mut Sqlite) -> R) -> R {
        assert!(
            !self.w.hosts[h].up,
            "a running host's store is its daemon's"
        );
        let id = self.plan.hosts[h].id;
        self.cores.write_store(id, &mut self.w.hosts[h], write)
    }

    /// Whether `near` reads `far` online over a link of its own.
    pub fn reads_direct(&self, near: usize, far: usize) -> bool {
        let far = self.plan.hosts[far].id;
        self.with_daemon(near, |daemon| {
            let view = daemon.presence().view(far);
            view.presence == Presence::Online && view.route().is_some_and(|route| route.is_direct())
        })
        .unwrap_or(false)
    }

    /// Whether `near` reads `far` offline, or is down itself.
    pub fn reads_offline(&self, near: usize, far: usize) -> bool {
        let far = self.plan.hosts[far].id;
        self.with_daemon(near, |daemon| {
            daemon.presence().view(far).presence == Presence::Offline
        })
        .unwrap_or(true)
    }

    /// Reads a running host's core, restored for the reading.
    pub fn with_daemon<R>(&self, h: usize, read: impl FnOnce(&Daemon) -> R) -> Option<R> {
        if !self.w.hosts[h].up {
            return None;
        }
        let id = self.plan.hosts[h].id;
        Some(self.cores.read_core(id, &self.w.hosts[h], read))
    }

    /// Every lane with a delivery waiting, in a fixed order: the choices of
    /// what happens next.
    pub fn deliverable(&self) -> Vec<Lane> {
        let mut lanes: Vec<Lane> = self.w.lanes.keys().copied().collect();
        for (p, process) in self.w.processes.iter().enumerate() {
            let says = match self.plan.recorded.contains_key(&process.agent) {
                true => plays_on(&self.plan, &self.w, p),
                false => process.provider.can_say(&self.w.gates),
            };
            if process.running && says {
                lanes.push(Lane::Provider(p));
            }
        }
        lanes
    }

    /// Whether the lane's first delivery is a call's message that may be
    /// lost on its way.
    pub fn can_lose(&self, lane: Lane) -> bool {
        let (Lane::Request(caller, call) | Lane::Answer(caller, call)) = lane else {
            return false;
        };
        self.w.outgoing.contains_key(&(caller, call))
            && self
                .w
                .lanes
                .get(&lane)
                .and_then(VecDeque::front)
                .is_some_and(|delivery| {
                    matches!(
                        delivery,
                        Delivery::Peer(..) | Delivery::Host(_, Dbg(Input::PeerAnswer { .. }))
                    )
                })
    }

    /// Whether the lane's first delivery is what host `of` tells a host
    /// that follows it of its agents.
    pub fn tells_agents(&self, lane: Lane, of: usize) -> bool {
        let Lane::Answer(caller, call) = lane else {
            return false;
        };
        let to_of = self.w.outgoing.get(&(caller, call));
        to_of.is_some_and(|outgoing| outgoing.to == of)
            && self
                .w
                .lanes
                .get(&lane)
                .and_then(VecDeque::front)
                .is_some_and(|delivery| {
                    matches!(
                        delivery,
                        Delivery::Host(
                            _,
                            Dbg(Input::PeerAnswer {
                                answer: Answer::Inventory(_),
                                ..
                            })
                        )
                    )
                })
    }

    /// Makes the lane's first delivery; false when it has none, or the net
    /// has failed.
    pub fn deliver(&mut self, lane: Lane) -> bool {
        if self.w.failure.is_some() {
            return false;
        }
        self.steps += 1;
        self.transition(|t| t.deliver(lane))
    }

    /// Loses the call's message at the lane's front, breaking the call.
    pub fn lose(&mut self, lane: Lane) {
        let (Lane::Request(caller, call) | Lane::Answer(caller, call)) = lane else {
            return;
        };
        self.steps += 1;
        self.transition(|t| {
            if t.plan.tracing {
                let line = format!("{}'s call {} lost a message", t.name(caller), call.0);
                t.trace.push(line);
            }
            t.break_call(caller, call);
        });
    }

    /// Starts the host's daemon over what its store holds.
    pub fn start_host(&mut self, h: usize, entropy: [u8; 32]) {
        self.transition(|t| t.start_host(h, entropy, false));
    }

    /// The host's daemon dies; its store stays as it was.
    pub fn stop_host(&mut self, h: usize) {
        self.transition(|t| t.stop_host(h));
    }

    /// The host's machine reboots under its daemon, which never shuts down
    /// cleanly: the daemon and the agent processes go with the machine,
    /// and the daemon starts again on the new boot, under the generation
    /// the installation's record then decides.
    pub fn reboot_unclean(&mut self, h: usize, entropy: [u8; 32]) {
        self.transition(|t| {
            t.stop_host(h);
            for p in 0..t.w.processes.len() {
                if t.w.processes[p].host == h && t.w.processes[p].running {
                    t.w.processes[p].provider.kill();
                    t.exited(p);
                }
            }
            t.w.hosts[h].boot += 1;
            t.start_host(h, entropy, true);
        });
    }

    /// Cuts the link: both ends hear it go once its keepalives have gone
    /// unanswered, and it stays down.
    pub fn sever(&mut self, l: usize) {
        self.transition(|t| {
            t.w.links[l].severed = true;
            t.pass_link_time(NOTICED_AFTER_MS);
            t.link_down(l, wire::LinkCloseReason::Unspecified);
            let (a, b) = (t.w.links[l].a, t.w.links[l].b);
            t.break_pairings(|near, far| (near, far) == (a, b) || (near, far) == (b, a));
        });
    }

    /// Lets the link come back: a dial waiting on it is answered at once,
    /// if both ends run, and otherwise the link waits for the next.
    pub fn restore(&mut self, l: usize) {
        self.transition(|t| {
            t.w.links[l].severed = false;
            t.answer_dials(l);
        });
    }

    /// Whether a connection `near` opens reaches `far`: a link may carry it,
    /// whether the two are paired or not, and both run.
    pub fn reaches(&self, near: usize, far: usize) -> bool {
        self.w.links.iter().any(|link| {
            let between = [(near, far), (far, near)].contains(&(link.a, link.b));
            between && !link.severed
        }) && self.is_up(near)
            && self.is_up(far)
    }

    /// `near` asks `far` to pair over a connection of its own, for the call
    /// `asking` names. `shown` is what `far` says it is, and `back` how it
    /// may reach `near` again.
    pub fn ask_peer(
        &mut self,
        near: usize,
        asking: Asking,
        far: usize,
        shown: wire::PairingIdentity,
        back: Option<Reachability>,
    ) -> PairingId {
        let asked = Opened::Asked {
            local: shown,
            reachability: back,
            admitted: true,
        };
        self.transition(|t| t.ask_peer(near, asking, far, asked))
    }

    /// Why the conversation `near` opened came to nothing, once it has.
    pub fn fell_through(&mut self, near: usize, asked: PairingId) -> Option<PairFailure> {
        self.w.fell_through.remove(&(near, asked))
    }

    /// A client's call on the host, stepped at once as its driver hands it
    /// over.
    pub fn client_call(&mut self, h: usize, request: ClientRequest) -> CallId {
        self.transition(|t| t.client_call(h, request))
    }

    /// The client lets its call go.
    pub fn cancel_client(&mut self, h: usize, call: CallId) {
        self.transition(|t| t.cancel_client(h, call));
    }

    /// Steps the host's core with one input from its shell.
    pub fn feed(&mut self, h: usize, input: Input) {
        if let Input::OwnHost(entry) = &input
            && let Some(host) = &entry.host
        {
            self.w.announced.insert(h, host.clone());
        }
        self.transition(|t| t.feed(h, input));
    }

    /// Hands a person's input to the process on its connection, as the
    /// shell relays it; its verdict comes back as [`Net::verdict`].
    pub fn relay(&mut self, p: usize, input: wire::Input) -> Result<(), String> {
        let id = input.input_id.clone();
        self.relay_frame(p, id, ctl_frame::Of::Input(input))
    }

    /// Hands the process any frame it answers with a verdict under `id`.
    pub fn relay_frame(&mut self, p: usize, id: Vec<u8>, of: ctl_frame::Of) -> Result<(), String> {
        self.transition(|t| t.relay(p, id, of))
    }

    /// The process hears of a child its tool server asked it for: the
    /// request on its way to the daemon, or how the daemon answered it.
    /// Its core takes it at once, as the process's driver has it do before
    /// the spawn goes any further.
    pub fn spawn_heard(&mut self, p: usize, child: Vec<u8>, heard: agent_core::Spawn) {
        self.transition(|t| t.feed_agent(p, agent_core::Input::Spawn { child, heard }));
    }

    /// Moves the clock on: every timer it passes falls due, in the order it
    /// was armed for.
    pub fn advance(&mut self, by_ms: u64) {
        self.transition(|t| t.advance(by_ms));
    }

    /// Link time: the net's clock and what has run on beside it.
    pub fn link_ms(&self) -> u64 {
        self.w.now_ms + self.w.link_ahead_ms
    }

    /// When the next timer armed in link time falls due, in link time.
    pub fn next_link_due(&self) -> Option<u64> {
        self.w
            .hosts
            .iter()
            .flat_map(|host| host.timers.iter())
            .filter(|(id, _)| id.on_link_clock())
            .map(|(_, at)| at + self.w.link_ahead_ms)
            .min()
    }

    /// Link time runs on by `by_ms` while the net's clock stands, as it
    /// does on a real net while a driver waits.
    pub fn run_link_time(&mut self, by_ms: u64) {
        self.transition(|t| t.pass_link_time(by_ms));
    }

    /// Whether a timer armed for later waits that is not a host's
    /// checkpoint: one whose firing moves what the net does, not only what
    /// its drives hold.
    pub fn waits_on_time(&self) -> bool {
        self.w
            .hosts
            .iter()
            .any(|host| host.timers.keys().any(|id| *id != TimerId::Checkpoint))
            || self
                .w
                .processes
                .iter()
                .any(|process| !process.timers.is_empty())
            || !self.w.unlocking.is_empty()
    }

    /// When the next timer armed for later falls due, if one is armed.
    pub fn next_due(&self) -> Option<u64> {
        let hosts = self
            .w
            .hosts
            .iter()
            .flat_map(|host| host.timers.values().copied());
        let processes = self
            .w
            .processes
            .iter()
            .flat_map(|process| process.timers.values().copied());
        let unlocking = self.w.unlocking.iter().map(|(.., until)| *until);
        hosts.chain(processes).chain(unlocking).min()
    }

    fn transition<R>(&mut self, f: impl FnOnce(&mut Transition<'_, C>) -> R) -> R {
        let steps = self.steps;
        let Self {
            plan,
            cores,
            w,
            trace,
            written,
            ..
        } = self;
        f(&mut Transition {
            plan: plan.as_ref(),
            w,
            trace,
            written,
            cores,
            steps,
        })
    }
}

/// How long a cut link goes unnoticed at the least: its keepalives must go
/// unanswered first, so a link that was cut never reads as one that
/// dropped as soon as it came up, which its host pauses before dialling
/// again.
const NOTICED_AFTER_MS: u64 = daemon_core::reach::SHORT_LINK_MS;

/// Trust in each of `trusted` at its address in the net.
fn trust_of(trusted: Vec<HostId>) -> daemon_core::trust::TrustStore {
    let mut trust = daemon_core::trust::TrustStore::of_hosts(trusted.iter().copied());
    for host in trusted {
        let uuid = uuid::Uuid::from_bytes(host.0);
        let mut entry = trust.entry(uuid).cloned().expect("the host is trusted");
        entry.direct = vec![address_of(host)];
        trust.insert_for_test(uuid, entry);
    }
    trust
}

/// Where a host listens in the net: an address of its own, made from its
/// id, which only the net's links reach.
pub fn address_of(host: HostId) -> std::net::SocketAddr {
    let [a, b, ..] = host.0;
    std::net::SocketAddr::from(([10, 0, a, b], 7700))
}

/// One change to a net under way.
struct Transition<'a, C> {
    plan: &'a Plan,
    w: &'a mut World,
    trace: &'a mut Vec<String>,
    written: &'a mut Vec<(AgentId, Vec<u8>)>,
    cores: &'a mut C,
    steps: u64,
}

impl<C: Cores> Transition<'_, C> {
    fn name(&self, h: usize) -> &str {
        &self.plan.hosts[h].name
    }

    fn agent_name(&self, p: usize) -> String {
        let agent = self.w.processes[p].agent;
        self.plan
            .names
            .get(&agent)
            .cloned()
            .unwrap_or_else(|| interpret::to_hex(&agent.0[..4]))
    }

    fn host_index(&self, id: HostId) -> Option<usize> {
        self.plan.hosts.iter().position(|host| host.id == id)
    }

    fn process_of(&self, agent: AgentId) -> Option<usize> {
        self.w.running.get(&agent).copied()
    }

    fn fail(&mut self, failure: Failure) {
        if self.w.failure.is_none() {
            if self.plan.tracing {
                self.trace.push(format!("failed: {failure}"));
            }
            let at = self.steps;
            self.w.failure = Some(match failure {
                Failure::Dump(what) => Failure::Dump(format!("at step {at}: {what}")),

                Failure::Driver(what) => Failure::Driver(format!("at step {at}: {what}")),
                Failure::Broke(promise, what) => {
                    Failure::Broke(promise, format!("at step {at}: {what}"))
                }
            });
        }
    }

    fn push(&mut self, lane: Lane, delivery: Delivery) {
        self.w.lanes.entry(lane).or_default().push_back(delivery);
    }

    fn deliver(&mut self, lane: Lane) -> bool {
        if let Lane::Provider(p) = lane
            && self.plan.recorded.contains_key(&self.w.processes[p].agent)
        {
            return self.play(p);
        }
        if let Lane::Provider(p) = lane {
            let process = &mut self.w.processes[p];
            if !process.running {
                return false;
            }
            let script = self
                .plan
                .scripts
                .get(&process.agent)
                .map_or(&[][..], Vec::as_slice);
            let Some(input) = process.provider.say(script, &self.w.gates) else {
                return false;
            };
            if self.plan.tracing {
                let line = format!("{} provider", self.agent_name(p));
                self.trace.push(line);
            }
            self.feed_agent(p, input);
            return true;
        }
        let Some(queue) = self.w.lanes.get_mut(&lane) else {
            return false;
        };
        let delivery = queue.pop_front().expect("no lane is kept empty");
        if queue.is_empty() {
            self.w.lanes.remove(&lane);
        }
        if self.plan.tracing {
            let line = self.describe(&delivery);
            self.trace.push(line);
        }
        match delivery {
            Delivery::Host(h, Dbg(input)) => {
                match (&input, lane) {
                    (Input::PeerAnswer { call, answer }, _) if answer.is_last() => {
                        self.w.outgoing.remove(&(h, *call));
                    }
                    _ => {}
                }
                self.feed(h, input);
            }
            Delivery::Peer(h, from, call, Dbg(request)) => {
                if let Lane::Request(caller, made) = lane
                    && let Some(outgoing) = self.w.outgoing.get_mut(&(caller, made))
                {
                    outgoing.arrived = true;
                }
                let input = self.served_by_the_shell(h, from, call, request);
                self.feed(h, input);
            }
            Delivery::Agent(p, Dbg(input)) => self.feed_agent(p, input),
            Delivery::Job(h, id, Dbg(op)) => {
                if let Some(result) = self.run_job(h, id, op) {
                    self.feed(h, Input::JobDone { job: id, result });
                }
            }
            Delivery::Dial(p) => self.dialled(p),
            Delivery::Frame(p, conn, Dbg(frame)) => self.frame(p, conn, frame),
            Delivery::Closed(p, conn) => {
                let process = &mut self.w.processes[p];
                if process.conn == Some(conn) {
                    process.conn = None;
                    let (h, agent) = (process.host, process.agent);
                    let ended = Ended::Exited;
                    self.feed(h, Input::ControlClosed { agent, ended });
                }
            }
        }
        true
    }

    /// A process playing a recorded journal writes its next step, and
    /// nudges its daemon if it is connected, as its core does after a step
    /// that wrote something.
    fn play(&mut self, p: usize) -> bool {
        if !self.w.processes[p].running || !plays_on(self.plan, self.w, p) {
            return false;
        }
        let process = &self.w.processes[p];
        let (h, agent_id, conn) = (process.host, process.agent, process.conn);
        let played = self.w.played.entry(agent_id).or_default();
        let step = &self.plan.recorded[&agent_id][*played];
        *played += 1;
        self.append(h, agent_id, step);
        if self.plan.tracing {
            let line = format!("{} plays its journal", self.agent_name(p));
            self.trace.push(line);
        }
        if let Some(connection) = conn {
            let nudge = CtlFrame {
                of: Some(ctl_frame::Of::Nudge(wire::Nudge::default())),
            };
            self.push(
                Lane::FromAgent(p, connection),
                Delivery::Frame(p, connection, Dbg(nudge)),
            );
        }
        true
    }

    /// The agent's journal on host `h` grows by `step`.
    fn append(&mut self, h: usize, agent: AgentId, step: &wire::Step) {
        let journal = self.w.hosts[h].journals.entry(agent).or_default();
        if let Some((start, frame)) = append(journal, step) {
            self.cores
                .journal_grew(self.plan.hosts[h].id, agent, start, &frame);
        }
    }

    fn agents_home(&self, h: usize) -> PathBuf {
        self.cores.home(self.plan.hosts[h].id).join("agents")
    }

    fn describe(&self, delivery: &Delivery) -> String {
        let host = |h: usize| self.name(h).to_owned();
        match delivery {
            Delivery::Peer(h, from, _, Dbg(request)) => format!(
                "{} {} from {}",
                host(*h),
                peer_request(request),
                self.host_index(*from).map_or("?".to_owned(), host)
            ),
            Delivery::Host(h, Dbg(input)) => match input {
                Input::PeerAnswer { answer, .. } => {
                    format!("{} answered {}", host(*h), answer_kind(answer))
                }
                Input::Timer { id } => format!("{} timer {}", host(*h), timer_kind(id)),
                input => format!("{} {}", host(*h), input.kind()),
            },
            Delivery::Agent(p, Dbg(input)) => {
                format!("{} {}", self.agent_name(*p), agent_input(input))
            }
            Delivery::Job(h, _, Dbg(op)) => format!("{} job {}", host(*h), job_kind(op)),
            Delivery::Dial(p) => format!("{} dialled", self.agent_name(*p)),
            Delivery::Frame(p, _, Dbg(frame)) => {
                format!("{} says {}", self.agent_name(*p), frame_kind(frame))
            }
            Delivery::Closed(p, _) => format!("{} closed", self.agent_name(*p)),
        }
    }

    // --- hosts ------------------------------------------------------------

    /// Steps the host's core with each input in turn, checking the store
    /// whole after each write and what each step answered and made of the
    /// other hosts' presence, and returns what the steps asked for, its
    /// paths named at the host's home.
    fn step_host(&mut self, h: usize, inputs: Vec<Input>) -> Vec<Output> {
        let id = self.plan.hosts[h].id;
        let name = &self.plan.hosts[h].name;
        let others: Vec<(HostId, &str)> = self
            .plan
            .hosts
            .iter()
            .filter(|other| other.id != id)
            .map(|other| (other.id, other.name.as_str()))
            .collect();
        let mut broke = None;
        let out = self.cores.step_host(id, &mut self.w.hosts[h], |daemon| {
            let mut out = Vec::new();
            for input in inputs {
                let kind = input.kind();
                let from = out.len();
                daemon_core::ingest::step_with_journals(daemon, input, &mut out);
                if broke.is_none() {
                    broke = judge_step(daemon, &out[from..], kind, name, &others);
                }
            }
            out
        });
        if let Some((promise, what)) = broke {
            self.fail(Failure::Broke(promise, what));
        }
        out
    }

    /// Steps the host's core with one input, as its driver does: the clock
    /// first when it moved.
    fn feed(&mut self, h: usize, input: Input) {
        let now = self.w.now_ms;
        let host = &mut self.w.hosts[h];
        if !host.up {
            return;
        }
        let link = now + self.w.link_ahead_ms;
        let mut inputs = Vec::with_capacity(2);
        if host.ticked != Some((now, link)) {
            host.ticked = Some((now, link));
            inputs.push(Input::Tick {
                now_ms: now,
                link_ms: link,
            });
        }
        inputs.push(input);
        let out = self.step_host(h, inputs);
        self.carry_out(h, out);
    }

    /// Starts the host's daemon over what its store holds: its settings,
    /// randomness, trust and own entry, then the start's sweep of its
    /// agents, then its links. `owed` says the machine restarted under a
    /// run that had not shut down cleanly, which the generation it serves
    /// must answer for.
    fn start_host(&mut self, h: usize, entropy: [u8; 32], owed: bool) {
        if self.w.hosts[h].up {
            return;
        }
        let now = self.w.now_ms;
        let plan = &self.plan.hosts[h];
        let id = plan.id;
        let home = self.cores.home(id);
        let link = now + self.w.link_ahead_ms;
        let host = &mut self.w.hosts[h];
        host.up = true;
        host.ticked = Some((now, link));
        // As the installation decides it at start, and records it synced
        // before anything is served.
        let boot_id = |boot: u32| format!("boot-{boot}");
        let last = host.run.map(|run| (boot_id(run.boot), run));
        let generation = daemon_core::generation::at_start(
            last.as_ref()
                .map(|(boot, run)| daemon_core::generation::LastRun {
                    boot_id: boot,
                    clean: run.clean,
                    counter: run.counter,
                }),
            &boot_id(host.boot),
        );
        let previous = host.run.map(|run| run.counter);
        let promise = [
            (
                GENERATION_BUMPS_AFTER_UNCLEAN,
                bumps_after_unclean as fn(_, _, _) -> _,
            ),
            (
                GENERATION_BUMPS_ONLY_AFTER_UNCLEAN,
                bumps_only_after_unclean,
            ),
        ]
        .into_iter()
        .find(|(_, keeps)| !keeps(owed, previous, generation));
        let broke = promise.map(|(promise, _)| {
            let after = if owed { "an unclean reboot" } else { "a restart on the same boot" };
            let what = format!(
                "{} served generation {generation} after {after}, its last run having served {previous:?}",
                plan.name
            );
            (promise, what)
        });
        host.run = Some(RunRecord {
            boot: host.boot,
            clean: false,
            counter: generation,
        });
        let options = StartOptions {
            generation,
            replicas: home.join("replicas"),
            budget: StepBudget::UNLIMITED,
            ..StartOptions::default()
        };
        let entry = wire::HostEntry {
            generation,
            ..wire::HostEntry::trusted_host(
                id.0,
                plan.name.clone(),
                wire::trusted::Reach::Here(wire::Here {}),
            )
        };
        let trusted = plan.trusted.clone();
        let settings = plan.settings;
        let running = &self.w.running;
        let out = self.cores.start_host(id, host, options, |daemon| {
            let mut out = Vec::new();
            let mut step = |daemon: &mut Daemon, input: Input| {
                daemon_core::ingest::step_with_journals(daemon, input, &mut out)
            };
            step(
                daemon,
                Input::Tick {
                    now_ms: now,
                    link_ms: link,
                },
            );
            step(daemon, Input::Configure(settings));
            step(daemon, Input::Entropy(entropy));
            // A host given nobody to trust trusts whoever its store says.
            if !trusted.is_empty() {
                daemon.trust_for_test(trust_of(trusted));
            }
            step(daemon, Input::Started);
            step(daemon, Input::OwnHost(Box::new(entry)));
            let live: Vec<AgentId> = daemon
                .store()
                .agents()
                .unwrap_or_default()
                .into_iter()
                .filter(|row| row.agent.host == id.0 && row.lifecycle == Lifecycle::Live as i32)
                // As the runtime's sweep does: a provider subagent has no
                // process to find, and ends with its host.
                .filter(|row| row.native.is_none())
                .filter_map(|row| AgentId::from_slice(&row.agent.agent))
                .collect();
            for agent in live {
                if running.contains_key(&agent) {
                    step(daemon, Input::Adopted { agent });
                    step(daemon, Input::Nudge { agent });
                } else {
                    let ended = Ended::Away;
                    step(daemon, Input::ControlClosed { agent, ended });
                }
            }
            step(daemon, Input::Swept);
            // The edge is up: every host listens at its address in the
            // net, and dials what it trusts.
            step(daemon, Input::Listening(true));
            step(daemon, Input::Dialling(Dialling::All));
            out
        });
        if let Some((promise, what)) = broke {
            self.fail(Failure::Broke(promise, what));
        }
        self.carry_out(h, out);
        // Dials waiting on the host are answered now that it listens.
        for l in 0..self.w.links.len() {
            if self.w.links[l].a == h || self.w.links[l].b == h {
                self.answer_dials(l);
            }
        }
    }

    /// The host's daemon dies: its core and timers go, its links and calls
    /// with it, and its agents see their connections close. Its store stays
    /// as it was.
    fn stop_host(&mut self, h: usize) {
        let host = &mut self.w.hosts[h];
        if !host.up {
            return;
        }
        host.up = false;
        self.cores.stop_host(self.plan.hosts[h].id, host);
        host.ticked = None;
        host.timers.clear();
        self.w.dialling.retain(|(near, _), _| *near != h);
        for l in 0..self.w.links.len() {
            if self.w.links[l].a == h || self.w.links[l].b == h {
                self.link_down(l, wire::LinkCloseReason::Unspecified);
            }
        }
        self.break_pairings(|near, far| near == h || far == h);
        self.w.pairings.retain(|(near, _), _| *near != h);
        let calls: Vec<(usize, CallId)> = self
            .w
            .outgoing
            .iter()
            .filter(|((caller, _), outgoing)| *caller == h || outgoing.to == h)
            .map(|(key, _)| *key)
            .collect();
        for (caller, call) in calls {
            self.break_call(caller, call);
        }
        self.w
            .served
            .retain(|(server, _), (caller, _)| *server != h && *caller != h);
        for client in self
            .w
            .clients
            .iter_mut()
            .filter(|((host, _), _)| *host == h)
            .map(|(_, client)| client)
        {
            client
                .ended
                .get_or_insert(Dbg(Status::Failed(CallError::Store(
                    "its host went down".to_owned(),
                ))));
        }
        self.w.unlocking.retain(|(host, ..)| *host != h);
        for p in 0..self.w.processes.len() {
            let process = &mut self.w.processes[p];
            if process.host != h {
                continue;
            }
            process.written.clear();
            if let Some(connection) = process.conn.take()
                && process.running
            {
                self.push(
                    Lane::ToAgent(p, connection),
                    agent(p, agent_core::Input::DaemonGone { connection }),
                );
            }
        }
        // What was on its way to the dead daemon reaches nobody; its next
        // run starts from its store alone.
        let processes = &self.w.processes;
        for queue in self.w.lanes.values_mut() {
            queue.retain(|delivery| addressed_to(processes, delivery) != Some(h));
        }
        self.w.lanes.retain(|_, queue| !queue.is_empty());
    }

    // --- links ------------------------------------------------------------

    /// Brings the link up at both ends, if both run and it is not severed.
    fn link_up(&mut self, l: usize) {
        let Link {
            a,
            b,
            severed,
            live,
        } = &self.w.links[l];
        let (a, b) = (*a, *b);
        if *severed || live.is_some() || !self.w.hosts[a].up || !self.w.hosts[b].up {
            return;
        }
        let mut id = |h: usize| {
            self.w.hosts[h].next_link += 1;
            LinkId(self.w.hosts[h].next_link)
        };
        let ids = (id(a), id(b));
        self.w.links[l].live = Some(ids);
        for (near, far, link) in [(a, b, ids.0), (b, a, ids.1)] {
            let peer = self.plan.hosts[far].id;
            let kind = CarrierKind::Direct;
            self.push(
                Lane::Link(near, far),
                host(
                    near,
                    Input::LinkUp {
                        link,
                        peer,
                        kind,
                        lan: false,
                        resumed: None,
                    },
                ),
            );
            if let Some(said) = self.w.announced.get(&far) {
                // The driver's own host always says whether it is signed
                // in: one with no account says it is not.
                let said = wire::Host {
                    account_signed_in: Some(said.account_signed_in == Some(true)),
                    ..said.clone()
                };
                let hello = wire::Hello {
                    host: Some(said),
                    ..wire::Hello::default()
                };
                let frame = wire::LinkMessage {
                    body: Some(wire::link_message::Body::Hello(hello)),
                };
                self.push(
                    Lane::Link(near, far),
                    host(near, Input::LinkControl { link, frame }),
                );
            }
        }
    }

    /// `near`'s core dials `to` under `attempt`: answered with the link
    /// when the link can carry it, silence until then.
    fn dial(&mut self, near: usize, to: HostId, attempt: AttemptId) {
        let Some(far) = self.host_index(to) else {
            return;
        };
        if self.w.unpaired.contains(&(far, near))
            && self.w.hosts[far].up
            && (self.link_between(near, far)).is_some_and(|l| !self.w.links[l].severed)
        {
            self.refuse(near, to, attempt);
            return;
        }
        self.w.dialling.insert((near, far), attempt);
        if let Some(l) = self.link_between(near, far) {
            self.answer_dials(l);
        }
    }

    /// Answers the dial of a host that the one it dials has unpaired.
    fn refuse(&mut self, near: usize, to: HostId, attempt: AttemptId) {
        let refused = Input::AttemptEnded {
            host: to,
            attempt,
            outcome: AttemptOutcome::Revoked,
        };
        self.push(Lane::Local(near), host(near, refused));
    }

    /// The host trusts another no more, or again, as its core has just
    /// stored: its shell lets go of the links the other has here, each
    /// saying why, and refuses its dials.
    fn trust_changed(&mut self, h: usize, other: HostId, changed: &TrustChanged) {
        let Some(far) = self.host_index(other) else {
            return;
        };
        match changed {
            TrustChanged::Paired(_) => {
                self.w.unpaired.remove(&(h, far));
            }
            TrustChanged::Removed(_) => {
                self.w.unpaired.insert((h, far));
                let own = self.plan.hosts[h].id;
                if let Some(l) = self.link_between(h, far)
                    && self.w.links[l].live.is_some()
                {
                    let revoked = Input::PeerRevoked { host: own };
                    self.push(Lane::Link(far, h), host(far, revoked));
                    self.link_down(l, wire::LinkCloseReason::UserRevoked);
                }
                if let Some(attempt) = self.w.dialling.remove(&(far, h)) {
                    self.refuse(far, own, attempt);
                }
            }
            TrustChanged::Remembered | TrustChanged::Unchanged => {}
        }
    }

    /// Brings the link up if a dial waits on it at either end, and answers
    /// each such dial with it once it is up.
    fn answer_dials(&mut self, l: usize) {
        let (a, b) = (self.w.links[l].a, self.w.links[l].b);
        let waiting = |near, far| self.w.dialling.contains_key(&(near, far));
        if !waiting(a, b) && !waiting(b, a) {
            return;
        }
        self.link_up(l);
        if self.w.links[l].live.is_none() {
            return;
        }
        for (near, far) in [(a, b), (b, a)] {
            let Some(attempt) = self.w.dialling.remove(&(near, far)) else {
                continue;
            };
            let ended = Input::AttemptEnded {
                host: self.plan.hosts[far].id,
                attempt,
                outcome: AttemptOutcome::Linked { addr: None },
            };
            // Behind the link's coming up, as the driver reports it.
            self.push(Lane::Link(near, far), host(near, ended));
        }
    }

    /// The link between the two hosts, if the net declares one.
    fn link_between(&self, near: usize, far: usize) -> Option<usize> {
        self.w
            .links
            .iter()
            .position(|link| (link.a, link.b) == (near, far) || (link.a, link.b) == (far, near))
    }

    /// The link goes: each end that runs hears it go, and why if that was
    /// said, and every call between them breaks.
    fn link_down(&mut self, l: usize, reason: wire::LinkCloseReason) {
        let Some(ids) = self.w.links[l].live.take() else {
            return;
        };
        let (a, b) = (self.w.links[l].a, self.w.links[l].b);
        for (near, far, link) in [(a, b, ids.0), (b, a, ids.1)] {
            if self.w.hosts[near].up {
                self.push(
                    Lane::Link(near, far),
                    host(near, Input::LinkDown { link, reason }),
                );
            }
        }
        let calls: Vec<(usize, CallId)> = self
            .w
            .outgoing
            .iter()
            .filter(|((caller, _), outgoing)| {
                (*caller, outgoing.to) == (a, b) || (*caller, outgoing.to) == (b, a)
            })
            .map(|(key, _)| *key)
            .collect();
        for (caller, call) in calls {
            self.break_call(caller, call);
        }
    }

    // --- pairing ------------------------------------------------------------

    fn ask_peer(&mut self, near: usize, asking: Asking, far: usize, asked: Opened) -> PairingId {
        let mut id = |h: usize| {
            self.w.hosts[h].next_pairing += 1;
            PairingId(self.w.hosts[h].next_pairing)
        };
        let (here, there) = ((near, id(near)), (far, id(far)));
        self.w.pairings.extend([(here, there), (there, here)]);
        let opened = |(h, session): (usize, PairingId), opened| {
            host(h, Input::PairingOpened { session, opened })
        };
        // The connection opens there before anything is said on it.
        self.push(Lane::Pairing(far, there.1), opened(there, asked));
        let Delivery::Host(_, Dbg(asks)) = opened(here, Opened::Asker(Box::new(asking))) else {
            unreachable!("a host's input");
        };
        self.feed(near, asks);
        here.1
    }

    /// What a host's core says in a pairing conversation sets off for the
    /// other side, if that has not ended it.
    fn say_to_peer(&mut self, h: usize, session: PairingId, message: PairMessage) {
        let Some(&there) = self.w.pairings.get(&(h, session)) else {
            return;
        };
        if self.w.pairings.contains_key(&there) {
            let (far, session) = there;
            let said = Input::PairingMessage { session, message };
            self.push(Lane::Pairing(far, session), host(far, said));
        }
    }

    /// A host's core ends its side of a pairing conversation: the other
    /// side hears it over, and why.
    fn pairing_ended(&mut self, h: usize, session: PairingId, failure: Option<PairFailure>) {
        let Some(there) = self.w.pairings.remove(&(h, session)) else {
            return;
        };
        if let Some(failure) = &failure {
            self.w.fell_through.insert((h, session), failure.clone());
        }
        if self.w.pairings.contains_key(&there) {
            let (far, session) = there;
            let status = failure;
            let closed = Input::PairingClosed { session, status };
            self.push(Lane::Pairing(far, session), host(far, closed));
        }
    }

    /// The connection under every pairing conversation `between` picks, by
    /// its two hosts, breaks: each side that runs hears it go.
    fn break_pairings(&mut self, between: impl Fn(usize, usize) -> bool) {
        let broken: Vec<(usize, PairingId)> = self
            .w
            .pairings
            .iter()
            .filter(|((near, _), (far, _))| between(*near, *far))
            .map(|(side, _)| *side)
            .collect();
        for (h, session) in broken {
            let status = None;
            let closed = Input::PairingClosed { session, status };
            self.push(Lane::Pairing(h, session), host(h, closed));
        }
    }

    /// The link `near` reaches `far` by, by `near`'s id for it, while it is
    /// up.
    fn live_link(&self, near: usize, far: usize) -> Option<LinkId> {
        self.w.links.iter().find_map(|link| {
            let (at_a, at_b) = link.live?;
            if (link.a, link.b) == (near, far) {
                Some(at_a)
            } else if (link.a, link.b) == (far, near) {
                Some(at_b)
            } else {
                None
            }
        })
    }

    // --- calls ------------------------------------------------------------

    fn client_call(&mut self, h: usize, request: ClientRequest) -> CallId {
        let host = &mut self.w.hosts[h];
        host.next_call += 1;
        let call = CallId(host.next_call);
        self.w.clients.insert((h, call), ClientCall::default());
        self.feed(h, Input::ClientCall { call, request });
        call
    }

    fn cancel_client(&mut self, h: usize, call: CallId) {
        if let Some(client) = self.w.clients.remove(&(h, call))
            && client.ended.is_none()
        {
            self.feed(h, Input::CallCancelled { call });
        }
    }

    /// A call the host's core makes of a peer goes out on the link to it,
    /// or fails at once as never sent.
    fn call(&mut self, h: usize, to: HostId, call: CallId, request: PeerRequest) {
        let reachable = self
            .host_index(to)
            .filter(|&to| self.live_link(h, to).is_some() && self.w.hosts[to].up);
        let Some(to) = reachable else {
            let answer = Answer::Failed(PeerFailure::NotSent);
            return self.push(
                Lane::Answer(h, call),
                host(h, Input::PeerAnswer { call, answer }),
            );
        };
        let server = &mut self.w.hosts[to];
        server.next_call += 1;
        let served = CallId(server.next_call);
        let stream = matches!(
            request,
            PeerRequest::FollowSession(_) | PeerRequest::FollowAgents
        );
        let silent = match request {
            PeerRequest::DeliverReport(_) => Some(PeerReply::Done),
            _ => None,
        };
        self.w.outgoing.insert(
            (h, call),
            Outgoing {
                to,
                served,
                stream,
                arrived: false,
                reply: None,
                silent: silent.map(Dbg),
            },
        );
        self.w.served.insert((to, served), (h, call));
        let from = self.plan.hosts[h].id;
        self.push(
            Lane::Request(h, call),
            Delivery::Peer(to, from, served, Dbg(request)),
        );
    }

    /// A paired host's call to host `h` as node's peer edge hands it to
    /// the core: a child's report as the message from the child
    /// [`report_envelope`] spells. A call a person or an agent makes of
    /// another host never passes through a core on its way: the calling
    /// host's router carries it unread, so the net makes it on the host it
    /// is for.
    fn served_by_the_shell(
        &self,
        h: usize,
        from: HostId,
        call: CallId,
        request: PeerRequest,
    ) -> Input {
        match request.read() {
            Ok(request) => Input::PeerCall {
                from,
                call,
                request,
            },
            Err(PeerWrite::Report(report)) => Input::ClientCall {
                call,
                request: peer_message(report_envelope(&from.0, &self.plan.hosts[h].id.0, *report)),
            },
            Err(PeerWrite::Unpair {
                host,
                unpaired_at_ms,
            }) => Input::ClientCall {
                call,
                request: ClientRequest::ChangeTrust(TrustChange::Forget {
                    host: uuid::Uuid::from_bytes(host.0),
                    by: from,
                    unpaired_at_ms,
                }),
            },
        }
    }

    /// The host's core wants nothing more of a call it made.
    fn hang_up(&mut self, h: usize, call: CallId) {
        let Some(outgoing) = self.w.outgoing.remove(&(h, call)) else {
            return;
        };
        self.w.lanes.remove(&Lane::Answer(h, call));
        if self
            .w
            .served
            .remove(&(outgoing.to, outgoing.served))
            .is_none()
        {
            return;
        }
        if outgoing.arrived {
            let served = outgoing.served;
            self.push(
                Lane::Request(h, call),
                host(outgoing.to, Input::CallCancelled { call: served }),
            );
        } else {
            self.w.lanes.remove(&Lane::Request(h, call));
        }
    }

    /// A call breaks under its link: the caller hears it is uncertain, and
    /// the host serving it lets it go.
    fn break_call(&mut self, caller: usize, call: CallId) {
        let Some(outgoing) = self.w.outgoing.remove(&(caller, call)) else {
            return;
        };
        self.w.lanes.remove(&Lane::Request(caller, call));
        self.w.lanes.remove(&Lane::Answer(caller, call));
        if self
            .w
            .served
            .remove(&(outgoing.to, outgoing.served))
            .is_some()
            && outgoing.arrived
        {
            let served = outgoing.served;
            self.push(
                Lane::Local(outgoing.to),
                host(outgoing.to, Input::CallCancelled { call: served }),
            );
        }
        let answer = Answer::Failed(PeerFailure::Uncertain);
        self.push(
            Lane::Answer(caller, call),
            host(caller, Input::PeerAnswer { call, answer }),
        );
    }

    fn answered(&mut self, h: usize, call: CallId, response: Response) {
        if let Some(&(caller, made)) = self.w.served.get(&(h, call)) {
            let answer = match response {
                Response::Session(event) => Answer::Session((*event).clone()),
                Response::Inventory(event) => Answer::Inventory((*event).clone()),
                other => {
                    if let Some(outgoing) = self.w.outgoing.get_mut(&(caller, made)) {
                        outgoing.reply = reply_of(other).map(Dbg);
                    }
                    return;
                }
            };
            let call = made;
            self.push(
                Lane::Answer(caller, call),
                host(caller, Input::PeerAnswer { call, answer }),
            );
        } else if let Some(client) = self.w.clients.get_mut(&(h, call)) {
            client.responses.push(Dbg(response));
        }
    }

    fn ended(&mut self, h: usize, call: CallId, status: Status) {
        if let Some((caller, made)) = self.w.served.remove(&(h, call)) {
            let Some(outgoing) = self.w.outgoing.get(&(caller, made)) else {
                return;
            };
            let answer = match status {
                Status::Ok if outgoing.stream => Answer::Ended,
                Status::Ok => match outgoing.reply.clone().or_else(|| outgoing.silent.clone()) {
                    Some(Dbg(reply)) => Answer::Reply(Box::new(reply)),
                    None => Answer::Failed(PeerFailure::Uncertain),
                },
                Status::Failed(error) => Answer::Failed(PeerFailure::Refused(wire_error(&error))),
            };
            let call = made;
            self.push(
                Lane::Answer(caller, call),
                host(caller, Input::PeerAnswer { call, answer }),
            );
        } else if let Some(client) = self.w.clients.get_mut(&(h, call)) {
            client.ended = Some(Dbg(status));
        }
    }

    // --- the drivers ------------------------------------------------------

    /// Carries out what a host's core asked for, as its driver does.
    fn carry_out(&mut self, h: usize, out: Vec<Output>) {
        for output in out {
            match output {
                Output::ArmTimer { id, at_ms } => {
                    let at_ms = match id.on_link_clock() {
                        true => at_ms.saturating_sub(self.w.link_ahead_ms),
                        false => at_ms,
                    };
                    self.w.lanes.remove(&Lane::Timer(h, id));
                    if at_ms <= self.w.now_ms {
                        self.w.hosts[h].timers.remove(&id);
                        self.push(Lane::Timer(h, id), host(h, Input::Timer { id }));
                    } else {
                        self.w.hosts[h].timers.insert(id, at_ms);
                    }
                }
                Output::CancelTimer { id } => {
                    self.w.hosts[h].timers.remove(&id);
                    self.w.lanes.remove(&Lane::Timer(h, id));
                }
                Output::Call {
                    host,
                    call,
                    request,
                    ..
                } => self.call(h, host, call, request),
                Output::HangUp { call } => self.hang_up(h, call),
                Output::Answer { call, response } => self.answered(h, call, response),
                Output::EndCall { call, status } => self.ended(h, call, status),
                Output::Shell(ShellWork::Trust {
                    changed: Some((other, changed)),
                    ..
                }) => self.trust_changed(h, other, &changed),
                Output::Shell(work) => {
                    let host = self.plan.hosts[h].id;
                    if let Some(ground) = self.cores.ground() {
                        ground.shell(host, work);
                    }
                }
                Output::Ingested { report, .. } => {
                    let host = self.plan.hosts[h].id;
                    if report.turn_ends > 0
                        && let Some(ground) = self.cores.ground()
                    {
                        ground.turn_ended(host);
                    }
                }
                Output::DialAgent { agent } => match self.process_of(agent) {
                    Some(p) => self.push(Lane::Dial(p), Delivery::Dial(p)),
                    None => {
                        let ended = Ended::Exited;
                        self.push(
                            Lane::Local(h),
                            host(h, Input::ControlClosed { agent, ended }),
                        );
                    }
                },
                Output::WriteControl { agent, frame } => self.write_control(h, agent, frame),
                // The driver stops waiting: neither a verdict that comes
                // later nor the connection's end reports the write.
                Output::ForgetVerdict { agent, input_id } => {
                    if let Some(p) = self.process_of(agent) {
                        self.w.processes[p].written.remove(&input_id);
                    }
                }
                Output::SpawnAgent { dir, spec, .. } => {
                    if let Some(ground) = self.cores.ground() {
                        ground.spawned(&dir, &spec);
                    }
                    self.spawn_process(h, *spec);
                }
                Output::Job { id, op } => {
                    self.push(Lane::Job(h, id), Delivery::Job(h, id, Dbg(op)));
                }
                // The driver's ring starts at the state; its word follows
                // at once, as the driver feeds it to its own core.
                Output::Checkpoint { .. } => {
                    self.push(Lane::Local(h), host(h, Input::Checkpointed));
                }
                Output::Dump { reason } => {
                    let name = self.name(h).to_owned();
                    self.fail(Failure::Dump(format!(
                        "{name}'s core asked for a dump: {reason:?}"
                    )));
                }
                Output::SendFile { call, path, range } => {
                    let Some(ground) = self.cores.ground() else {
                        continue;
                    };
                    match ground.read_file(&path, range) {
                        Ok(read) => {
                            self.answered(h, call, read);
                            self.ended(h, call, Status::Ok);
                        }
                        Err(error) => self.ended(h, call, Status::Failed(error)),
                    }
                }
                Output::Dial { host, attempt, .. } => self.dial(h, host, attempt),
                Output::Abandon { host, .. } => {
                    if let Some(far) = self.host_index(host) {
                        self.w.dialling.remove(&(h, far));
                    }
                }
                Output::Pair { session, message } => self.say_to_peer(h, session, message),
                Output::PairEnded { session, failure } => self.pairing_ended(h, session, failure),
                // Channels are the links' own here: a call is carried
                // whenever its link is up. Relays and the shell's other
                // bookkeeping have no part in a net of cores.
                Output::Channel(_)
                | Output::DropRoute { .. }
                | Output::DialRelay { .. }
                | Output::Rediscover
                | Output::ForgetAgent { .. }
                | Output::Drained { .. }
                | Output::Retained(_)
                | Output::RefuseResumed { .. }
                | Output::PeerAddresses { .. }
                | Output::ObservedAddress { .. }
                | Output::ReadJournal { .. }
                | Output::ReclaimJournal { .. }
                | Output::CloseJournalReader { .. } => {}
            }
        }
    }

    /// A frame for the agent's process goes on its connection, or is
    /// dropped when it has none; a message dropped so has no verdict.
    fn write_control(&mut self, h: usize, agent_id: AgentId, frame: CtlFrame) {
        let message = match &frame.of {
            Some(ctl_frame::Of::AgentMessage(envelope)) => Some(envelope.id.clone()),
            _ => None,
        };
        let connected = self
            .process_of(agent_id)
            .and_then(|p| Some((p, self.w.processes[p].conn?)));
        let Some((p, connection)) = connected else {
            if let Some(input_id) = message {
                self.push(
                    Lane::Local(h),
                    host(
                        h,
                        Input::Verdict {
                            agent: agent_id,
                            input_id,
                            verdict: None,
                        },
                    ),
                );
            }
            return;
        };
        if let Some(id) = message {
            self.w.processes[p].written.insert(id);
        }
        self.push(
            Lane::ToAgent(p, connection),
            agent(p, agent_core::Input::Control { connection, frame }),
        );
    }

    /// Runs a job: what ends or waits on a process is the net's own, and
    /// the rest its ground's, or done the way the drivers' fakes do; none
    /// when its result waits on something else.
    fn run_job(&mut self, h: usize, id: JobId, op: Job) -> Option<JobResult> {
        if let Job::RemoveDir { path } = &op {
            let home = self.agents_home(h);
            self.w.hosts[h]
                .journals
                .retain(|agent, _| daemon_core::ingest::agent_dir(&home, *agent) != *path);
        }
        Some(match op {
            Job::KillAgent { agent } => match self.process_of(agent) {
                Some(p) => {
                    self.w.processes[p].provider.kill();
                    self.exited(p);
                    JobResult::Done
                }
                None => JobResult::Failed("no process to kill".to_owned()),
            },
            Job::AwaitUnlocked { agent, patience_ms } => {
                if self.process_of(agent).is_none() {
                    JobResult::Done
                } else {
                    let until = self.w.now_ms.saturating_add(patience_ms);
                    self.w.unlocking.push((h, id, agent, until));
                    return None;
                }
            }
            op if self.cores.ground().is_some() => {
                let host = self.plan.hosts[h].id;
                self.cores.ground()?.job(host, op)
            }
            Job::NextSpec {
                agent, bootstrap, ..
            } => JobResult::Spec(self.w.specs.get(&agent).map(|Dbg(spec)| {
                Box::new(wire::AgentSpec {
                    incarnation: spec.incarnation + 1,
                    bootstrap,
                    ..spec.clone()
                })
            })),
            Job::Workspace(job) => return workspace_done(job),
            Job::Review(daemon_core::reviews::Job::Moved {
                agent, snapshot, ..
            }) => JobResult::Review(daemon_core::reviews::Done::Moved {
                agent,
                snapshot,
                moved: Ok(false),
            }),
            // Nothing reads back what these write: the trust file, the
            // store's main file, blobs and drafts.
            Job::RemoveDir { .. }
            | Job::Fsync { .. }
            | Job::WriteBlob { .. }
            | Job::CheckpointWal
            | Job::RefreshToken { .. }
            | Job::SendPush(_) => JobResult::Done,
        })
    }

    // --- agent processes --------------------------------------------------

    /// Starts an agent's process from its spec: a fresh one for its first
    /// incarnation, one continuing its interpreter for a later one.
    fn spawn_process(&mut self, h: usize, spec: wire::AgentSpec) {
        let Some(agent_id) = AgentId::from_slice(&spec.agent_id) else {
            return self.fail(Failure::Driver(format!(
                "a spec named agent {:?}",
                spec.agent_id
            )));
        };
        if let Some(p) = self.process_of(agent_id) {
            self.w.processes[p].provider.kill();
            self.exited(p);
        }
        self.w.hosts[h].journals.entry(agent_id).or_default();
        let resumed = self
            .w
            .resumes
            .get(&agent_id)
            .filter(|_| spec.incarnation > 1)
            .and_then(|state| interpret::decode_checkpoint(state).ok())
            .map(|state| Resumed {
                state,
                inputs: Vec::new(),
            });
        let mut out = Vec::new();
        let core = Agent::<Kind>::start(&spec, resumed, self.w.now_ms, &mut out);
        self.w.specs.insert(agent_id, Dbg(spec));
        let named = self
            .w
            .processes
            .iter()
            .rev()
            .find(|process| process.agent == agent_id)
            .map_or(0, |process| process.provider.named());
        let told = self.w.told.get(&agent_id).copied().unwrap_or(0);
        let p = self.w.processes.len();
        self.w.processes.push(Process {
            host: h,
            agent: agent_id,
            core: None,
            provider: Provider::start(named, told),
            running: true,
            conn: None,
            conns: 0,
            written: BTreeSet::new(),
            relayed: BTreeMap::new(),
            timers: BTreeMap::new(),
        });
        self.w.running.insert(agent_id, p);
        self.cores.start_agent(p, &mut self.w.processes[p], core);
        self.carry_out_agent(p, out);
    }

    /// Steps the process's core with one input, the clock first.
    fn feed_agent(&mut self, p: usize, input: agent_core::Input) {
        let now = self.w.now_ms;
        let process = &mut self.w.processes[p];
        if !process.running {
            return;
        }
        let at_turn_end =
            matches!(&input, agent_core::Input::Provider(fact) if is_turn_end(&fact.payload));
        let at_turn_end_or_deadline =
            at_turn_end || matches!(input, agent_core::Input::Timer(agent_core::TimerId::Drain));
        let at_suspension_deadline = matches!(
            input,
            agent_core::Input::Timer(agent_core::TimerId::Suspend)
        );
        // The provider has said what it says by now: a turn end it just
        // said ends a turn that ran until this input.
        let turn_running = at_turn_end || process.provider.turn_running();
        let kind = agent_input(&input);
        let mut out = Vec::new();
        let stepped = self.cores.step_agent(p, process, |core| {
            let deciding = core.exiting().is_none();
            core.step(agent_core::Input::Tick { now_ms: now }, &mut out);
            core.step(input, &mut out);
            core.exiting()
                .filter(|cause| {
                    deciding
                        && !decided_in_its_time(
                            cause,
                            at_turn_end_or_deadline,
                            at_suspension_deadline,
                            turn_running,
                        )
                })
                .map(|cause| format!("decided to exit {cause:?} on {kind} while a turn ran"))
        });
        let Some(early) = stepped else {
            return;
        };
        if let Some(early) = early {
            let what = format!("{} {early}", self.agent_name(p));
            self.fail(Failure::Broke(EXITS_AT_TURN_END, what));
        }
        self.carry_out_agent(p, out);
    }

    /// Carries out what a process's core asked for, as the agent's driver
    /// does: its journal written inline, its provider handed what it is
    /// given, its frames sent on its connection.
    fn carry_out_agent(&mut self, p: usize, out: Vec<agent_core::Output>) {
        use agent_core::Output as Out;
        for output in out {
            if !self.w.processes[p].running {
                return;
            }
            match output {
                // Nothing reads back the facts ring or the log.
                Out::Record(_) | Out::Log { .. } => {}
                Out::WriteBlob { hash, bytes } => {
                    let process = &self.w.processes[p];
                    let dir = daemon_core::ingest::agent_dir(
                        &self.agents_home(process.host),
                        process.agent,
                    );
                    if let Some(ground) = self.cores.ground() {
                        ground.write_blob(&dir.join(BLOBS), &hash, &bytes);
                    }
                }
                // A process playing a recorded journal writes that instead.
                Out::AppendJournal(_)
                    if self.plan.recorded.contains_key(&self.w.processes[p].agent) => {}
                Out::AppendJournal(step) => {
                    let (h, agent) = (self.w.processes[p].host, self.w.processes[p].agent);
                    self.append(h, agent, &step);
                }
                Out::WriteProvider(effect) => {
                    let process = &mut self.w.processes[p];
                    if self.plan.tracing
                        && let interpret::Effect::ProviderWrite(bytes) = &effect
                    {
                        self.written.push((process.agent, bytes.clone()));
                    }
                    let script = self
                        .plan
                        .scripts
                        .get(&process.agent)
                        .map_or(&[][..], Vec::as_slice);
                    process.provider.take(script, effect);
                }
                Out::WriteControl { connection, frame } => {
                    if self.w.processes[p].conn == Some(connection) {
                        self.push(
                            Lane::FromAgent(p, connection),
                            Delivery::Frame(p, connection, Dbg(frame)),
                        );
                    }
                }
                Out::ArmTimer { id, at_ms } => {
                    self.w.lanes.remove(&Lane::AgentTimer(p, id));
                    if at_ms <= self.w.now_ms {
                        self.w.processes[p].timers.remove(&id);
                        self.push(
                            Lane::AgentTimer(p, id),
                            agent(p, agent_core::Input::Timer(id)),
                        );
                    } else {
                        self.w.processes[p].timers.insert(id, at_ms);
                    }
                }
                Out::CancelTimer { id } => {
                    self.w.processes[p].timers.remove(&id);
                    self.w.lanes.remove(&Lane::AgentTimer(p, id));
                }
                Out::Job {
                    id,
                    op: agent_core::AgentJob::ReadGit,
                } => {
                    let spec = self.w.specs.get(&self.w.processes[p].agent);
                    let git = self
                        .cores
                        .ground()
                        .and_then(|ground| ground.read_git(&spec.expect("a process has a spec").0));
                    let result = agent_core::JobResult::Git(git);
                    self.push(
                        Lane::AgentJob(p, id),
                        agent(p, agent_core::Input::JobDone { job: id, result }),
                    );
                }
                Out::Job {
                    op: agent_core::AgentJob::DumpPart { .. },
                    ..
                } => {}
                // No modelled agent has a picture on its disk.
                Out::Job {
                    id,
                    op: agent_core::AgentJob::ReadPicture { item, .. },
                } => {
                    let picture = None;
                    let result = agent_core::JobResult::Picture { item, picture };
                    self.push(
                        Lane::AgentJob(p, id),
                        agent(p, agent_core::Input::JobDone { job: id, result }),
                    );
                }
                Out::CloseProvider => self.w.processes[p].provider.close(),
                Out::KillProvider => self.w.processes[p].provider.kill(),
                Out::Exit(cause) => {
                    let process = &self.w.processes[p];
                    let journal = self.w.hosts[process.host].journals.get(&process.agent);
                    let end = journal.and_then(last_end);
                    // A recorded journal is not the core's to end.
                    let own = !self.plan.recorded.contains_key(&process.agent);
                    if own && !cause_on_last_step(&cause, end.as_ref()) {
                        let what = format!(
                            "{} exited {cause:?}, its journal's newest step recording {end:?}",
                            self.agent_name(p)
                        );
                        self.fail(Failure::Broke(EXIT_CAUSE_LAST_STEP, what));
                    }
                    self.exited(p);
                }
                Out::Dump { reason } => {
                    let name = self.agent_name(p);
                    self.fail(Failure::Dump(format!(
                        "{name}'s core asked for a dump: {reason:?}"
                    )));
                }
            }
        }
    }

    /// The process is gone: what it said on its connection reaches its
    /// daemon, then the connection closes, leaving the messages written on
    /// it without a verdict.
    fn exited(&mut self, p: usize) {
        let process = &mut self.w.processes[p];
        if !process.running {
            return;
        }
        process.running = false;
        process.timers.clear();
        let (h, agent_id) = (process.host, process.agent);
        if let Some(told) = self.w.told.get_mut(&agent_id) {
            *told = process.provider.played();
        }
        if let Some(checkpoint) = self.cores.end_agent(p, process) {
            self.w.resumes.insert(agent_id, checkpoint);
        }
        if self.w.running.get(&agent_id) == Some(&p) {
            self.w.running.remove(&agent_id);
        }
        for queue in self.w.lanes.values_mut() {
            queue.retain(|delivery| addressed_to_process(delivery) != Some(p));
        }
        self.w.lanes.retain(|_, queue| !queue.is_empty());
        let process = &mut self.w.processes[p];
        match process.conn {
            Some(connection) => {
                let written = std::mem::take(&mut process.written);
                for input_id in written {
                    self.push(
                        Lane::FromAgent(p, connection),
                        host(
                            h,
                            Input::Verdict {
                                agent: agent_id,
                                input_id,
                                verdict: None,
                            },
                        ),
                    );
                }
                self.push(
                    Lane::FromAgent(p, connection),
                    Delivery::Closed(p, connection),
                );
            }
            // Its daemon dials it still, and finds it gone.
            None if self.w.lanes.contains_key(&Lane::Dial(p)) => {}
            None => {
                if self.w.hosts[h].up {
                    let ended = Ended::Exited;
                    self.push(
                        Lane::Local(h),
                        host(
                            h,
                            Input::ControlClosed {
                                agent: agent_id,
                                ended,
                            },
                        ),
                    );
                }
            }
        }
        let unlocked: Vec<(usize, JobId)> = self
            .w
            .unlocking
            .iter()
            .filter(|(.., waits, _)| *waits == agent_id)
            .map(|(host, job, ..)| (*host, *job))
            .collect();
        self.w.unlocking.retain(|(.., waits, _)| *waits != agent_id);
        for (at, job) in unlocked {
            self.push(
                Lane::Job(at, job),
                host(
                    at,
                    Input::JobDone {
                        job,
                        result: JobResult::Done,
                    },
                ),
            );
        }
    }

    /// The daemon's dial reaches the process: it connects, unless it is
    /// connected already, or finds the process gone.
    fn dialled(&mut self, p: usize) {
        let process = &mut self.w.processes[p];
        let (h, agent_id) = (process.host, process.agent);
        if !self.w.hosts[h].up || process.conn.is_some() {
            return;
        }
        if !process.running {
            let ended = Ended::Exited;
            return self.feed(
                h,
                Input::ControlClosed {
                    agent: agent_id,
                    ended,
                },
            );
        }
        process.conns += 1;
        let connection = ConnId(process.conns);
        process.conn = Some(connection);
        self.feed_agent(p, agent_core::Input::DaemonDials { connection });
    }

    /// A frame from the process reaches its daemon, which hears what it
    /// says of the core's: its Hello, its nudges, and its verdicts on the
    /// messages the core wrote. A person's input's verdict is the shell's.
    fn frame(&mut self, p: usize, connection: ConnId, frame: CtlFrame) {
        let process = &mut self.w.processes[p];
        if process.conn != Some(connection) {
            return;
        }
        let (h, agent_id) = (process.host, process.agent);
        match frame.of {
            // As the daemon's driver does, a Hello is followed by a read of
            // the journal: what the process wrote before it dialled was
            // nudged to nobody.
            Some(ctl_frame::Of::Hello(_)) => {
                self.feed(h, Input::AgentHello { agent: agent_id });
                self.feed(h, Input::Nudge { agent: agent_id });
            }
            Some(ctl_frame::Of::Nudge(_)) => self.feed(h, Input::Nudge { agent: agent_id }),
            Some(ctl_frame::Of::Reply(wire::Verdict { id, verdict })) => {
                if let Some(waiting) = process.relayed.get_mut(&id) {
                    *waiting = verdict.map(Dbg);
                } else if process.written.remove(&id) {
                    self.feed(
                        h,
                        Input::Verdict {
                            agent: agent_id,
                            input_id: id,
                            verdict,
                        },
                    );
                }
            }
            _ => {}
        }
    }

    fn relay(&mut self, p: usize, id: Vec<u8>, of: ctl_frame::Of) -> Result<(), String> {
        let process = &mut self.w.processes[p];
        let Some(connection) = process.conn.filter(|_| process.running) else {
            return Err("the agent's process is not connected".to_owned());
        };
        process.relayed.insert(id, None);
        let frame = CtlFrame { of: Some(of) };
        self.push(
            Lane::ToAgent(p, connection),
            agent(p, agent_core::Input::Control { connection, frame }),
        );
        Ok(())
    }

    // --- time -------------------------------------------------------------

    /// Link time runs on by `by_ms` while the net's clock stands: the
    /// timers armed in link time fall due that much sooner.
    fn pass_link_time(&mut self, by_ms: u64) {
        self.w.link_ahead_ms += by_ms;
        for host in &mut self.w.hosts {
            for (_, at) in host.timers.iter_mut().filter(|(id, _)| id.on_link_clock()) {
                *at = at.saturating_sub(by_ms);
            }
        }
        self.advance(0);
    }

    fn advance(&mut self, by_ms: u64) {
        self.w.now_ms = self.w.now_ms.saturating_add(by_ms);
        let now = self.w.now_ms;
        let mut due: Vec<(u64, Lane, Delivery)> = Vec::new();
        for (h, state) in self.w.hosts.iter_mut().enumerate() {
            let fired: Vec<(TimerId, u64)> = state
                .timers
                .iter()
                .filter(|(_, at)| **at <= now)
                .map(|(id, at)| (*id, *at))
                .collect();
            for (id, at) in fired {
                state.timers.remove(&id);
                due.push((at, Lane::Timer(h, id), host(h, Input::Timer { id })));
            }
        }
        for (p, process) in self.w.processes.iter_mut().enumerate() {
            let fired: Vec<(agent_core::TimerId, u64)> = process
                .timers
                .iter()
                .filter(|(_, at)| **at <= now)
                .map(|(id, at)| (*id, *at))
                .collect();
            for (id, at) in fired {
                process.timers.remove(&id);
                due.push((
                    at,
                    Lane::AgentTimer(p, id),
                    agent(p, agent_core::Input::Timer(id)),
                ));
            }
        }
        let expired: Vec<(usize, JobId)> = self
            .w
            .unlocking
            .iter()
            .filter(|(.., until)| *until <= now)
            .map(|(h, job, ..)| (*h, *job))
            .collect();
        self.w.unlocking.retain(|(.., until)| *until > now);
        for (h, job) in expired {
            let result = JobResult::Failed("the directory is still locked".to_owned());
            self.push(Lane::Job(h, job), host(h, Input::JobDone { job, result }));
        }
        due.sort_by_key(|(at, lane, _)| (*at, *lane));
        for (_, lane, delivery) in due {
            self.push(lane, delivery);
        }
    }
}

/// What a step asked for, each path naming an agent's directory under this
/// thread's directory named under the host's home instead, so what the net
/// holds reads the same on every thread.
pub(super) fn rehome(out: Vec<Output>, scratch: &Path, home: &Path) -> Vec<Output> {
    out.into_iter()
        .map(|output| rehomed(output, scratch, home))
        .collect()
}

fn rehomed(output: Output, scratch: &Path, home: &Path) -> Output {
    let moved = |path: PathBuf| match path.strip_prefix(scratch) {
        Ok(rest) => home.join(rest),
        Err(_) => path,
    };
    match output {
        Output::Job {
            id,
            op: Job::RemoveDir { path },
        } => Output::Job {
            id,
            op: Job::RemoveDir { path: moved(path) },
        },
        Output::SpawnAgent {
            dir,
            spec,
            workspace,
        } => Output::SpawnAgent {
            dir: moved(dir),
            spec,
            workspace,
        },
        // Nothing here reads the state back, so the net need not hold it.
        Output::Checkpoint { .. } => Output::Checkpoint { state: Vec::new() },
        other => other,
    }
}

/// A message a paired host sent, as node's host services hand it to the
/// core: its sender is the caller the call carried, set on the envelope.
pub fn peer_message(envelope: wire::Envelope) -> ClientRequest {
    ClientRequest::SendMessage {
        envelope: Box::new(envelope),
    }
}

/// The host a delivery is for, when it is for a host's daemon.
fn addressed_to(processes: &[Process], delivery: &Delivery) -> Option<usize> {
    match delivery {
        Delivery::Host(h, _) | Delivery::Peer(h, ..) | Delivery::Job(h, ..) => Some(*h),
        Delivery::Dial(p) | Delivery::Frame(p, ..) | Delivery::Closed(p, _) => {
            Some(processes[*p].host)
        }
        Delivery::Agent(..) => None,
    }
}

/// The process a delivery is for, when it is for an agent's process.
fn addressed_to_process(delivery: &Delivery) -> Option<usize> {
    match delivery {
        Delivery::Agent(p, _) => Some(*p),
        _ => None,
    }
}

/// A served call's unary reply, as a paired host's call carries it.
fn reply_of(response: Response) -> Option<PeerReply> {
    match response {
        Response::Fetched(fetched) => Some(PeerReply::Fetched(fetched)),
        Response::Entries(entries) => Some(PeerReply::Entries(entries)),
        Response::Messages(messages) => Some(PeerReply::Messages(messages)),
        _ => None,
    }
}

/// A refusal as a paired host's call receives it.
/// The wire error a call ending in `error` reaches a caller as, by
/// node's mapping.
pub fn wire_error(error: &CallError) -> wire::Error {
    use wire::ErrorCode;
    let code = match error {
        CallError::NoAgent
        | CallError::NoItem(_)
        | CallError::NoTurn(_)
        | CallError::NoBlob(_)
        | CallError::Message(MessageRefusal::NoAgent | MessageRefusal::Stale) => {
            ErrorCode::NotFound
        }
        CallError::OriginUnreachable
        | CallError::Busy
        | CallError::Behind
        | CallError::Message(MessageRefusal::Unavailable) => ErrorCode::Unavailable,
        CallError::Message(MessageRefusal::Lost) => ErrorCode::Aborted,
        CallError::Message(MessageRefusal::Rejected(_)) => ErrorCode::FailedPrecondition,
        CallError::Message(MessageRefusal::OtherHost) => ErrorCode::Unimplemented,
        _ => ErrorCode::Internal,
    };
    wire::Error {
        code: code as i32,
        message: format!("{error:?}"),
        details: Vec::new(),
    }
}

fn peer_request(request: &PeerRequest) -> &'static str {
    match request {
        PeerRequest::FollowAgents => "FollowAgents",
        PeerRequest::FollowSession(_) => "FollowSession",
        PeerRequest::DeliverReport(_) => "DeliverReport",
        PeerRequest::ListItems(_) => "ListItems",
        PeerRequest::ListEntries(_) => "ListEntries",
        PeerRequest::ListMessages(_) => "ListMessages",
        PeerRequest::Introduce(_) => "Introduce",
        PeerRequest::UnpairPeer { .. } => "UnpairPeer",
    }
}

fn answer_kind(answer: &Answer) -> String {
    match answer {
        Answer::Reply(_) => "Reply".to_owned(),
        Answer::Session(_) => "Session".to_owned(),
        Answer::Inventory(_) => "Inventory".to_owned(),
        Answer::Ended => "Ended".to_owned(),
        Answer::Failed(PeerFailure::Refused(error)) => {
            format!("Failed: {:?} {}", error.code(), error.message)
        }
        Answer::Failed(failure) => format!("Failed: {failure:?}"),
    }
}

fn timer_kind(id: &TimerId) -> &'static str {
    match id {
        TimerId::Ingest(_) => "Ingest",
        TimerId::Deliveries => "Deliveries",
        TimerId::Lane(_) => "Lane",
        TimerId::Notifications => "Notifications",
        TimerId::Checkpoint => "Checkpoint",
        TimerId::Refresh(_) => "Refresh",
        TimerId::Follow(_) => "Follow",
        TimerId::Source(..) => "Source",
        TimerId::Start(_) => "Start",
        TimerId::Exit(_) => "Exit",
        TimerId::Grace(_) => "Grace",
        TimerId::Pairing(_) => "Pairing",
        TimerId::Attempt(_) => "Attempt",
        TimerId::Retry(_) => "Retry",
        TimerId::RelayRetry => "RelayRetry",
        TimerId::ReleaseHeld => "ReleaseHeld",
        TimerId::Accounts => "Accounts",
        TimerId::Tidy => "Tidy",
    }
}

fn agent_input(input: &agent_core::Input) -> &'static str {
    use agent_core::Input as In;
    match input {
        In::Provider(_) => "Provider",
        In::ProviderUnstarted { .. } => "ProviderUnstarted",
        In::ProviderExited { .. } => "ProviderExited",
        In::DaemonDials { .. } => "DaemonDials",
        In::DaemonGone { .. } => "DaemonGone",
        In::Control { frame, .. } => match &frame.of {
            Some(ctl_frame::Of::Children(_)) => "Control Children",
            Some(ctl_frame::Of::AgentMessage(_)) => "Control AgentMessage",
            Some(ctl_frame::Of::Stop(_)) => "Control Stop",
            _ => "Control",
        },
        In::Spawn { .. } => "Spawn",
        In::Timer(_) => "Timer",
        In::Tick { .. } => "Tick",
        In::WriteFailed { .. } => "WriteFailed",
        In::JobDone { .. } => "JobDone",
    }
}

/// What a world with no repositories answers a workspace job with: every
/// folder is a workspace of its own that nobody made, and what is asked of
/// one is done. None for a job the driver never answers.
pub(crate) fn workspace_done(job: daemon_core::workspaces::WorkspaceJob) -> Option<JobResult> {
    use daemon_core::workspaces::{
        Key, Kind, PlanRefusal, Removal, Resolved, WorkspaceDone, WorkspaceJob,
    };
    Some(match job {
        WorkspaceJob::Owned => JobResult::Workspace(WorkspaceDone::Owned(Vec::new())),
        WorkspaceJob::Resolve { folder, .. } => JobResult::Workspace(WorkspaceDone::Resolved {
            resolved: Resolved {
                workspace: Key {
                    kind: Kind::Folder,
                    id: folder.clone(),
                },
                made_here: false,
            },
            folder,
            exists: true,
        }),
        WorkspaceJob::Plan { .. } => JobResult::Workspace(WorkspaceDone::Planned(Err(
            PlanRefusal::Refused(wire::Error {
                code: wire::ErrorCode::FailedPrecondition as i32,
                message: "no repository here".to_owned(),
                details: Vec::new(),
            }),
        ))),
        WorkspaceJob::TakeClaim { workspace } => JobResult::Workspace(WorkspaceDone::Claimed {
            workspace,
            result: Ok(()),
        }),
        WorkspaceJob::ReleaseClaim { .. } => return None,
        WorkspaceJob::Make { workspace, .. } => JobResult::Workspace(WorkspaceDone::Made {
            workspace,
            result: Ok(()),
        }),
        WorkspaceJob::Inspect { workspace } => JobResult::Workspace(WorkspaceDone::Inspected {
            workspace,
            tidied: None,
        }),
        WorkspaceJob::Tidy { workspace } => JobResult::Workspace(WorkspaceDone::Tidied {
            workspace,
            removed: false,
            rest: false,
        }),
        WorkspaceJob::Remake { workspace, .. } => JobResult::Workspace(WorkspaceDone::Made {
            workspace,
            result: Ok(()),
        }),
        WorkspaceJob::Start { workspace } => JobResult::Workspace(WorkspaceDone::Started {
            workspace,
            result: Ok(()),
        }),
        WorkspaceJob::StopWhenUnheld { workspace } => {
            JobResult::Workspace(WorkspaceDone::Stopped {
                workspace,
                result: Ok(()),
            })
        }
        WorkspaceJob::Delete { workspace, .. } => JobResult::Workspace(WorkspaceDone::Deleted {
            workspace,
            removal: Removal::Removed,
        }),
    })
}

fn job_kind(job: &Job) -> &'static str {
    match job {
        Job::Fsync { .. } => "Fsync",
        Job::CheckpointWal => "CheckpointWal",
        Job::WriteBlob { .. } => "WriteBlob",
        Job::RefreshToken { .. } => "RefreshToken",
        Job::SendPush(_) => "SendPush",
        Job::NextSpec { .. } => "NextSpec",

        Job::KillAgent { .. } => "KillAgent",
        Job::AwaitUnlocked { .. } => "AwaitUnlocked",
        Job::RemoveDir { .. } => "RemoveDir",
        Job::Workspace(_) => "Workspace",
        Job::Review(_) => "Review",
    }
}

fn frame_kind(frame: &CtlFrame) -> &'static str {
    match &frame.of {
        Some(ctl_frame::Of::Hello(_)) => "Hello",
        Some(ctl_frame::Of::Nudge(_)) => "Nudge",
        Some(ctl_frame::Of::Reply(_)) => "Reply",
        Some(ctl_frame::Of::Dump(_)) => "Dump",
        _ => "another frame",
    }
}

/// This thread's stores and agents' directories, one of each per host it
/// has stepped.
pub(super) struct Scratch {
    hosts: HashMap<HostId, (Slot, Dir)>,
}

impl Scratch {
    pub(super) fn of(&mut self, id: HostId) -> &mut (Slot, Dir) {
        self.hosts.entry(id).or_insert_with(|| {
            let dir = Dir::new();
            (Slot::beside(&id.0, &dir), dir)
        })
    }
}

pub(super) fn with_scratch<R>(f: impl FnOnce(&mut Scratch) -> R) -> R {
    thread_local! {
        static SCRATCH: RefCell<Scratch> = RefCell::new(Scratch { hosts: HashMap::new() });
    }
    SCRATCH.with(|scratch| f(&mut scratch.borrow_mut()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_journal_appended_in_memory_reads_as_the_writer_writes_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut writer = journal::Writer::open(dir.path(), 64).unwrap();
        let mut journal = Journal::new();
        for at in 0..6u64 {
            let step = wire::Step {
                items: vec![wire::Item {
                    key: format!("item:{at}"),
                    text: "twenty bytes of text".to_owned(),
                    ..wire::Item::default()
                }],
                ..wire::Step::default()
            };
            writer.append(&step).unwrap();
            append(&mut journal, &step);
        }
        drop(writer);
        let written: Journal = journal::segments(dir.path())
            .unwrap()
            .into_iter()
            .map(|start| {
                let bytes = std::fs::read(journal::segment_path(dir.path(), start)).unwrap();
                (start, bytes)
            })
            .collect();
        // The writer's segments are 64 bytes here; the net's rotate at a
        // mebibyte, so compare the bytes the two hold end to end.
        let flat = |journal: &Journal| journal.values().flatten().copied().collect::<Vec<u8>>();
        assert_eq!(flat(&journal), flat(&written));
        assert_eq!(journal_end(&journal), journal::end(dir.path()).unwrap());
    }
}

//! The profile store: one database per profile, the truth for this host's
//! own agents and a cache of its peers' agents, and the only history any
//! client on the machine reads, through its runtime.
//!
//! Own rows are written by [`Sqlite::commit`] from an agent's journal: the
//! store assigns every record the agent's next revision and every new key
//! the next order, in journal order. Replica rows are written only by
//! [`Sqlite::absorb`], which copies the origin's revisions and orders and
//! keeps the replica's rows one contiguous block ending at the origin's
//! newest (see [`Absorb`]). Both are single transactions.
//!
//! [`Sqlite`] is the store: one SQLite file per profile, whose queries do
//! the work, with one conformance suite holding it to its answers.

use prost::Message as _;
pub use wire::{Append, Attachment, Item, Snapshot, Step, Turn};

/// The most bytes a page of entries or items, or an opening's tail, holds
/// before it ends early: one long answer must not make a page a relay
/// chokes on. A page always holds at least one entry or item, however
/// large.
pub const PAGE_BYTES: usize = 256 * 1024;

mod rows;
mod schema;
mod sqlite;

mod blobs;
pub mod experiments;
#[cfg(feature = "explore")]
mod explore;
pub mod redact;
mod retention;
pub mod reviews;
pub mod usage;

pub use blobs::BlobLru;
#[cfg(feature = "explore")]
pub use explore::{BlockOrders, Dump};
pub use retention::{Sweep, SweepStep};
pub use schema::SCHEMA_VERSION;
pub use sqlite::{OpenError, Sqlite};

/// A paired host as the store keeps it. The two address lists are JSON the
/// daemon core writes and reads; the store does not interpret them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrustedHost {
    pub host_id: Vec<u8>,
    pub pubkey: Vec<u8>,
    pub name: String,
    pub on_account: bool,
    pub signed_in: Option<bool>,
    /// The wire integer of `amux.v1.Platform`.
    pub platform: i32,
    pub ssh: Option<String>,
    pub direct: String,
    pub listed: String,
    /// The public key notifications are sealed to, when the host wants them.
    pub push_key: Option<Vec<u8>>,
    /// When it was paired; 0 for a host paired before this was kept.
    pub paired_at_ms: i64,
    /// When a link of its own was last up: none until the first since it
    /// was paired, and 0 when nobody kept the time.
    pub last_seen_ms: Option<i64>,
    /// The host that introduced it, when one did.
    pub introduced_by: Option<Vec<u8>>,
    /// A person has looked at the device list since it was introduced.
    pub seen: bool,
    /// What the host is to this one, by the daemon core's number for it; 0
    /// is another of the person's own devices.
    pub role: i64,
    /// The agent here a sandbox was started for, when one asked for it.
    pub started_for: Option<Vec<u8>>,
}

/// A host this profile is not paired with and still knows something of:
/// the person has looked at the list while it was new there, or ignores it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnownDevice {
    pub host_id: Vec<u8>,
    pub name: String,
    /// The wire integer of `amux.v1.Platform`.
    pub platform: i32,
    pub ignored: bool,
}

/// What this host has to tell the paired host `told` about the host
/// `about`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Introduction {
    pub told: Vec<u8>,
    pub about: Vec<u8>,
    /// To forget it, rather than pair with it.
    pub forget: bool,
    /// None until it was told; then whether it stored the key on this
    /// host's word, rather than being paired already.
    pub stored: Option<bool>,
    /// When the person unpaired the one to forget; none when it is an
    /// introduction that is taken back.
    pub unpaired_at_ms: Option<i64>,
}

/// The most directories [`Sqlite::record_recent_directory`] keeps.
pub const RECENT_DIRECTORIES: usize = 200;

/// Where agents were started, as [`Sqlite::recent_directories`] reads it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecentDirectories {
    /// Each with when it was last used, most recently used first.
    pub used: Vec<(String, i64)>,
    /// Taken off the list by the host's person, and not used since.
    pub removed: std::collections::BTreeSet<String>,
}

/// A worktree removed once its chats were settled, and what makes it again.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TidiedWorktree {
    /// Its root: the folder its agents' rows name, or one above it.
    pub path: String,
    /// It was a wt tree, rather than a git worktree.
    pub by_wt: bool,
    /// The main checkout of its repository.
    pub repository: String,
    /// The branch it had checked out.
    pub branch: String,
    /// The commit that branch was at, should the branch be gone.
    pub head: String,
    /// It is being removed or made again, or that was cut short: what is at
    /// its path may be part of it. Otherwise nothing of it is there.
    pub interrupted: bool,
}

/// Where the offer to clear the worktrees whose chats were settled before
/// this host removed any by itself stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorktreeOffer {
    /// A worktree settled by then is left alone.
    pub settled_before_ms: i64,
    pub answered: bool,
}

/// An agent by the host that owns it and its id.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AgentKey {
    pub host: Vec<u8>,
    pub agent: Vec<u8>,
}

impl AgentKey {
    pub fn new(host: impl Into<Vec<u8>>, agent: impl Into<Vec<u8>>) -> Self {
        Self {
            host: host.into(),
            agent: agent.into(),
        }
    }
}

/// The agents row. Kind, lifecycle and exit cause are kept as their wire
/// integers so a value from a newer peer is stored and served, never
/// refused.
#[derive(Clone, Debug, PartialEq)]
pub struct AgentRow {
    pub agent: AgentKey,
    pub kind: i32,
    /// Every agent has one: given, or chosen by the daemon.
    pub name: String,
    pub folder: String,
    pub parent: Option<AgentKey>,
    pub lifecycle: i32,
    pub exit_cause: i32,
    /// The exit cause's own words, when it has any.
    pub exit_detail: Option<String>,
    /// A provider's own end: its exit code, or the signal that ended it.
    pub exit_code: Option<i32>,
    pub exit_signal: Option<i32>,
    /// Copied from the snapshot envelope at commit, and for a replica from
    /// its inventory row: phase, git facts, settings and the rest, all but
    /// the title, which is kept apart because a rename clears it.
    pub status: wire::AgentStatus,
    /// The newest snapshot, which carries its own revision.
    pub snapshot: Option<Snapshot>,
    /// Own rows: the journal offset committed through.
    pub ingest_cursor: u64,
    pub next_revision: u64,
    /// Replica rows: the origin revision the source is complete through.
    pub source_cursor: u64,
    /// Replica rows: the origin generation the block was taken under, from
    /// the Opening of the stream whose Reset began it. The origin answers a
    /// cursor of another generation with a Reset.
    pub source_generation: u64,
    /// The block runs from this order to the newest held row. Replicas:
    /// none means no block; set by a Reset, moved down by joining pages.
    /// Own rows: none means all history is held; set only by retention.
    pub complete_from_order: Option<u64>,
    /// Replicas: the origin said no older history exists. Own rows:
    /// retention trimmed the older history away.
    pub exhausted: bool,
    pub created_at_ms: i64,
    pub incarnation: u32,
    /// Own rows: the incarnation has not yet sent its parent its last
    /// report, from its start until a turn end marked last (and again
    /// should a later turn start). An incarnation that exits still owing
    /// one, its turn open or ended without being its last, tells its parent
    /// it failed: every child incarnation ends with exactly one last report.
    pub owes_report: bool,
    /// Live agents below this one. An own row's is counted by its daemon
    /// over the rows it holds ([`Sqlite::live_descendants`]); a replica's is
    /// what its origin counted.
    pub descendants: u32,
    /// How the person filed the agent (`amux.v1.Filing`), apart from its
    /// lifecycle. The origin's registry owns it; replicas copy it.
    pub filing: i32,
    /// When the filing last changed, on the origin's clock.
    pub filed_at_ms: i64,
    /// Copied from the snapshot envelope at commit; a rename clears it.
    pub title: Option<String>,
    /// A person or a parent chose the name, so the provider does not title
    /// the agent.
    pub name_given: bool,
    /// Set on a provider subagent, an agent its parent's provider started
    /// inside the parent's own process; None on an agent amux started, and
    /// The registry owns it; a replica copies its origin's.
    pub native: Option<wire::NativeChild>,
    /// What the row says to everyone under each experiment, by version
    /// (`sample/1`), as the wire's `Agent.experimental` carries it. The
    /// store never decodes an entry. A replica's is its origin's, replaced
    /// whole by [`Sqlite::put_agent`] whatever this host runs; an own row's
    /// is written by the experiments this host runs, with
    /// [`Sqlite::set_experimental`], and a registry write leaves it.
    pub experimental: std::collections::BTreeMap<String, Vec<u8>>,
    /// What the row says to everyone of its person's review. A replica's is
    /// its origin's; an own row's is written with the review itself
    /// ([`reviews::ReviewWriter::set_row`]), and a registry write leaves it.
    pub review: Option<wire::AgentReview>,
    /// Which agent program the agent runs, by its provider id (`claude`,
    /// `codex`, an ACP agent's). The registry owns it; a replica copies its
    /// origin's.
    pub provider: String,
    /// For an agent with a parent, the newest incarnation of the parent the
    /// agent's host heard from the parent itself: stated on the create, and
    /// on each message, input or resume the parent sent since. Its reports
    /// are for this incarnation. An own row's only rises (a write never
    /// lowers it); a replica's is its origin's. 0 with no parent.
    pub parent_incarnation: u32,
    /// The agent that started this one with no parent, when an agent did.
    /// The registry owns it; a replica copies its origin's.
    pub started_by: Option<AgentKey>,
    /// The newest finished turn the person has not seen; 0 when they have
    /// seen them all. An own row's is written by the commit of a turn's end
    /// and by [`Sqlite::mark_seen`], and a registry write leaves it; a
    /// replica's is its origin's.
    pub unseen_turn: u64,
    /// That turn failed or was cut short. Written with it.
    pub unseen_failed: bool,
}

impl AgentRow {
    /// How its newest incarnation ended, as the row keeps it; a cause of
    /// zero while it runs.
    pub fn exit(&self) -> wire::IncarnationEnd {
        wire::IncarnationEnd {
            cause: self.exit_cause,
            detail: self.exit_detail.clone(),
            exit_code: self.exit_code,
            signal: self.exit_signal,
        }
    }

    /// Keeps `end` as how its newest incarnation ended.
    pub fn set_exit(&mut self, end: &wire::IncarnationEnd) {
        self.exit_cause = end.cause;
        self.exit_detail = end.detail.clone();
        self.exit_code = end.exit_code;
        self.exit_signal = end.signal;
    }

    /// Forgets how an earlier incarnation ended, as a new one starts.
    pub fn clear_exit(&mut self) {
        self.set_exit(&wire::IncarnationEnd::default());
    }

    /// Whether the person closed the agent: done with, and the only kind
    /// retention removes.
    pub fn is_closed(&self) -> bool {
        self.filing == wire::Filing::Closed as i32
    }

    /// The newest snapshot's at_ms, never commit time. A replica's
    /// inventory row carries no snapshot, so a replica nobody opened has
    /// none.
    pub fn last_activity_ms(&self) -> Option<i64> {
        self.snapshot.as_ref().map(|snapshot| snapshot.at_ms)
    }

    /// A new live row in phase starting, with nothing committed yet. Its
    /// name is empty until the caller gives it one.
    pub fn new(agent: AgentKey, kind: impl Into<i32>, folder: impl Into<String>) -> Self {
        Self {
            agent,
            kind: kind.into(),
            name: String::new(),
            folder: folder.into(),
            parent: None,
            lifecycle: wire::Lifecycle::Live as i32,
            exit_cause: 0,
            exit_detail: None,
            exit_code: None,
            exit_signal: None,
            status: wire::AgentStatus {
                phase: wire::Phase::Starting as i32,
                ..wire::AgentStatus::default()
            },
            snapshot: None,
            ingest_cursor: 0,
            next_revision: 1,
            source_cursor: 0,
            source_generation: 0,
            complete_from_order: None,
            exhausted: false,
            created_at_ms: 0,
            incarnation: 1,
            owes_report: true,
            descendants: 0,
            filing: wire::Filing::Open as i32,
            filed_at_ms: 0,
            title: None,
            name_given: false,
            native: None,
            experimental: std::collections::BTreeMap::new(),
            review: None,
            provider: String::new(),
            parent_incarnation: 0,
            started_by: None,
            unseen_turn: 0,
            unseen_failed: false,
        }
    }

    /// The agent's phase, as its newest snapshot said it.
    pub fn phase(&self) -> wire::Phase {
        self.status.phase()
    }
}

/// One committed or absorbed record, as it is broadcast after the
/// transaction: items with their order and revision, appends with the base
/// revision a client must hold to apply them, turn records with the orders
/// of their first and newest item.
#[derive(Clone, Debug, PartialEq)]
pub enum Record {
    Item(Item),
    Append(Append),
    Snapshot(Snapshot),
    Turn(Turn),
}

impl Record {
    pub fn revision(&self) -> u64 {
        match self {
            Self::Item(item) => item.revision,
            Self::Append(append) => append.revision,
            Self::Snapshot(snapshot) => snapshot.revision,
            Self::Turn(turn) => turn.revision,
        }
    }
}

/// One entry of a chat's outline: a loose item, or a turn. An outline
/// pages a chat by entries, so a turn of any length is one entry; the
/// running turn's items are read with the turn, never paged as entries.
#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    Item(Item),
    Turn(TurnEntry),
}

/// A turn as an outline carries it: a finished turn with the items a folded
/// turn draws, each in full and once, its openers, steers and answer in that
/// order; or the running turn's record with what opened and steered it so
/// far, its newest items following it as items of their own (see
/// [`Cut`]).
#[derive(Clone, Debug, PartialEq)]
pub struct TurnEntry {
    pub turn: Turn,
    pub shown: Vec<Item>,
}

impl Entry {
    /// Where it sits in the chat: its item's order, or its turn's first
    /// item's (zero for a turn with no items yet).
    pub fn order(&self) -> u64 {
        match self {
            Self::Item(item) => item.order,
            Self::Turn(entry) => entry.turn.first_order,
        }
    }

    /// The revision of its newest write: an item's, or its turn record's.
    pub fn revision(&self) -> u64 {
        match self {
            Self::Item(item) => item.revision,
            Self::Turn(entry) => entry.turn.revision,
        }
    }

    /// The bytes it takes on the wire, about: what a page's byte budget
    /// counts.
    pub fn encoded_len(&self) -> usize {
        match self {
            Self::Item(item) => item.encoded_len(),
            Self::Turn(entry) => {
                entry.turn.encoded_len() + entry.shown.iter().map(Item::encoded_len).sum::<usize>()
            }
        }
    }

    pub fn into_wire(self) -> wire::Entry {
        wire::Entry {
            of: Some(match self {
                Self::Item(item) => wire::entry::Of::Item(item),
                Self::Turn(entry) => wire::entry::Of::Turn(entry.into_wire()),
            }),
        }
    }

    /// The entry a wire entry carries; none for one that carries nothing
    /// this build reads.
    pub fn from_wire(entry: wire::Entry) -> Option<Self> {
        match entry.of? {
            wire::entry::Of::Item(item) => Some(Self::Item(item)),
            wire::entry::Of::Turn(entry) => TurnEntry::from_wire(entry).map(Self::Turn),
        }
    }
}

impl TurnEntry {
    pub fn into_wire(self) -> wire::TurnEntry {
        wire::TurnEntry {
            turn: Some(self.turn),
            shown: self.shown,
        }
    }

    pub fn from_wire(entry: wire::TurnEntry) -> Option<Self> {
        Some(Self {
            turn: entry.turn?,
            shown: entry.shown,
        })
    }

    /// The keys of the items a folded turn draws, each once, in the order
    /// it draws them: openers, steers, then the answer. While the turn runs
    /// its record names no answer, so these are what opened and steered it
    /// so far: what draws above its earlier work.
    pub fn shown_keys(turn: &Turn) -> Vec<&str> {
        let mut keys: Vec<&str> = Vec::new();
        for key in turn
            .opened_by
            .iter()
            .chain(&turn.steers)
            .chain(&turn.answer)
            .chain(&turn.presented)
        {
            if !keys.contains(&key.as_str()) {
                keys.push(key);
            }
        }
        keys
    }
}

/// What the daemon needs from the clock and its parameters at commit.
#[derive(Clone, Copy, Debug)]
pub struct CommitClock {
    pub now_ms: i64,
    /// How long a notification waits before it is sent, so an answer from
    /// the desktop cancels it.
    pub notify_delay_ms: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Committed {
    /// The committing agent's own records.
    pub records: Vec<Record>,
    /// The journal offset the row is now committed through.
    pub cursor: u64,
    /// The records of each provider subagent the frames carried parts for,
    /// filed under the subagent's own row with its own orders and
    /// revisions, by subagent in the order the parts first named them.
    pub subagents: Vec<(AgentKey, Vec<Record>)>,
    /// What the parts said of each subagent's life, in journal order: the
    /// registry writes the lifecycle these call for once the commit is in.
    pub changes: Vec<SubagentChange>,
    /// The agent ids of parts that were not filed, once per part: no row
    /// names them, or the row is not one of the committing agent's own
    /// provider subagents.
    pub skipped: Vec<Vec<u8>>,
    /// Each subagent a part gave items or appends while it had ended, with
    /// no start to continue it: what its end said was its last came
    /// before more of it. They are filed all the same, so nothing the
    /// provider said is lost; the daemon judges the interpreter that wrote
    /// them.
    pub after_end: Vec<AgentKey>,
    /// What the frames did against the rules a turn keeps, the committing
    /// agent's and its subagents', in journal order. Each is filed as the
    /// rule says rather than refused, so nothing the provider said is lost;
    /// the daemon judges the interpreter that wrote it.
    pub turn_violations: Vec<TurnViolation>,
    /// The committing agent and its subagents whose rows now list another
    /// status or title than before the commit: the ones an inventory has
    /// something new to hear of. Most snapshots change neither.
    pub listed: Vec<AgentKey>,
    /// The frames said something of the agent's account, or what it used.
    pub usage: bool,
}

/// A record that broke a rule a turn keeps: a finished turn never changes,
/// and only an agent's newest turn is unfinished. Every one is an
/// interpreter's bug.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnViolation {
    /// The agent whose row the record was filed under.
    pub agent: AgentKey,
    /// The turn whose rule it broke.
    pub turn: u64,
    pub broke: TurnBreak,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TurnBreak {
    /// A new key stamped with a turn that had already ended. It is filed
    /// loose, between turns, so the ended turn's span stays its own.
    NewKeyAfterEnd { key: String },
    /// A held item of a turn that had already ended was revised or appended
    /// to. The change is committed.
    ChangedAfterEnd { key: String },
    /// A newer turn's record came while this one was unfinished: the store
    /// ended it, outcome unspecified, at its newest item's time.
    EndedByNewer { newer: u64 },
}

/// A change a commit found in a provider subagent's life. A start on a row
/// with no row behind it is not one: the registry makes the row before the
/// commit, live.
#[derive(Clone, Debug, PartialEq)]
pub enum SubagentChange {
    /// A start on a row that had ended: its parent's model continued it.
    Continued(AgentKey),
    /// It ended, and why. Its cause is on its row already.
    Ended(AgentKey, wire::IncarnationEnd),
}

/// The one write primitive for replica rows. Built per call and consumed at
/// once, so the snapshot a reset carries is not worth boxing.
///
/// A copy keeps the items it is sent. What it holds of a finished turn is
/// always in its final state: an item it heard while the turn ran and that
/// may have changed since goes when the turn's end cannot vouch for it. The
/// turn is whole when it holds every item of it (its end came after each
/// one, or a fetch brought the rest), and otherwise outline (its record and
/// the items a folded turn draws, and any a fetch has brought so far).
#[derive(Clone, Debug, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub enum Absorb {
    /// Records that join the block above its newest row. `live` is false
    /// during a catch-up, which leaves the source cursor alone; live
    /// records advance it to their revision. `shown` are the items the
    /// ended turns among them draw folded, as their events carry them:
    /// kept wherever their orders fall, without moving the block, so a
    /// copy that joined a turn late still folds it with its opener.
    Delta {
        events: Vec<Record>,
        shown: Vec<Item>,
        live: bool,
    },
    /// An outline's catch-up, not live: loose items and the unfinished
    /// turn's as items, every other turn revised since as its entry. A turn
    /// that ended since brought only the items it draws, and the copy keeps
    /// those alone: any other it held of it may have changed after the copy
    /// last heard. `marks` are where the person's messages are now, as the
    /// origin said beside it; None says nothing new.
    Outline {
        entries: Vec<Entry>,
        marks: Option<Vec<u64>>,
    },
    /// Forget the block: the tail replaces it and complete_from_order moves
    /// to the tail's oldest order. Rows below stay stored for Get but no
    /// longer count, except the items of turns not held finished, which may
    /// have changed since, unless `generation` is not the one the block was
    /// taken under: then every held row goes, because the origin numbers
    /// orders and revisions afresh after an unclean reboot and nothing
    /// held compares with the tail. `turns` are the turns of an outline's
    /// tail, each an entry of it, the running one with what opened and
    /// steered it: the block counts from the oldest entry, a turn's first
    /// order among them, so a running turn the tail carries only the newest
    /// items of is held as its outline is, its earlier work at the origin.
    /// `marks` are where the person's messages are in the whole chat the
    /// tail is of; None forgets what the copy held.
    Reset {
        tail: Vec<Item>,
        turns: Vec<TurnEntry>,
        snapshot: Snapshot,
        generation: u64,
        marks: Option<Vec<u64>>,
    },
    /// An origin page of outline entries wholly below `before_order`,
    /// newest first. Stored only when it joins the block, where
    /// `before_order` is its floor. Otherwise it
    /// is served to its requester and dropped, because only a source starts
    /// a block. Each turn ended there keeps the items it brought, as
    /// [`Absorb::Outline`] does.
    Entries {
        before_order: u64,
        entries: Vec<Entry>,
        exhausted: bool,
    },
    /// A page of one finished turn's items, fetched from the origin, in
    /// their final state: kept with the turn, which is whole once every
    /// item of it is held.
    TurnItems { items: Vec<Item> },
    /// The origin's replay is complete through this revision.
    CaughtUp(u64),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Absorbed {
    /// Records that changed a row, in the order applied.
    pub stored: Vec<Record>,
    /// False for a page that did not join the block and was not stored.
    pub joined: bool,
    /// Whether the row now lists another status or title than before: an
    /// inventory has something new to hear of.
    pub listed: bool,
}

/// How a replica stands with its origin, which a subscriber reads once at
/// join, after the rows held: caught up with the origin's replay, or not
/// following it. None while its source is taking the replay. An agent of
/// this host has none: its opening is complete as it is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Marker {
    CaughtUp,
    Detached,
}

/// A subscription's opening: one point in the commit sequence.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cut {
    pub snapshot: Option<Snapshot>,
    /// The newest entries of the block, oldest first. The running turn is
    /// the newest of them and one entry however long it has run: its
    /// record with what opened and steered it, then its newest items (at
    /// most [`wire::RUNNING_TURN_TAIL`]), each an `Entry::Item`.
    pub held: Vec<Entry>,
    pub marker: Option<Marker>,
    /// The order of every item a person sent, over the whole chat and not
    /// only `held`; None for a copy its origin has not told yet.
    pub marks: Option<Vec<u64>>,
}

/// How a page ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageEnd {
    /// The limit was reached; ask again below the oldest entry.
    More,
    /// No older history exists anywhere.
    Exhausted,
    /// The block ends here; older history is at the origin.
    Boundary,
}

/// A page of outline entries.
#[derive(Clone, Debug, PartialEq)]
pub struct EntryPage {
    /// Newest first.
    pub entries: Vec<Entry>,
    pub end: PageEnd,
}

/// A page of one turn's items.
#[derive(Clone, Debug, PartialEq)]
pub struct TurnItems {
    /// Oldest first.
    pub items: Vec<Item>,
    /// No item of the turn is held above this page: for a finished turn held
    /// whole, its last item is in it.
    pub done: bool,
}

/// The outbox row that carries a child's report to its parent: a turn of
/// the child's ended, or its incarnation exited without a turn end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Delivery {
    pub child_id: Vec<u8>,
    pub incarnation: u32,
    /// The turn that ended; zero for an exit report.
    pub turn_id: u64,
    /// The parent the child's row names; read from it, never written.
    pub parent: AgentKey,
    /// The parent incarnation the report is for: the child row's
    /// [`AgentRow::parent_incarnation`] in the transaction that wrote the
    /// report, the newest the child heard from its parent itself. The
    /// parent's daemon drops a report that is not of the parent's current
    /// run.
    pub parent_incarnation: u32,
    /// What the report says, as the envelope carries it.
    pub end: wire::child_report::End,
}

impl Delivery {
    /// Whether this is the report of an incarnation that exited without a
    /// turn end, rather than of a turn that ended.
    pub fn is_exit(&self) -> bool {
        matches!(self.end, wire::child_report::End::Exited(_))
    }
}

/// A push owed to the person: the notice a snapshot raised, or a process's
/// death. Nothing here needs a body decoded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notification {
    pub agent_id: Vec<u8>,
    /// The revision that raised it.
    pub revision: u64,
    pub due_at_ms: i64,
    pub name: String,
    /// An encoded `amux.v1.Notice`.
    pub notice: Vec<u8>,
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("no agent row for this agent")]
    UnknownAgent,
    #[error("commit writes own rows only")]
    NotOwn,
    #[error("absorb writes replica rows only")]
    NotReplica,
    #[error("a host's replicas cannot be rewound on the host itself")]
    OwnHost,
    #[error("sqlite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("stored data does not decode: {0}")]
    Corrupt(String),
    /// Whoever owned the store let it go: nothing reads or writes it now.
    #[error("the store is closed")]
    Closed,
}

/// Encodes an attachment list for its column.
pub(crate) fn encode_attachments(attachments: &[Attachment]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for attachment in attachments {
        attachment
            .encode_length_delimited(&mut bytes)
            .expect("a Vec grows to fit");
    }
    bytes
}

/// Encodes a list of item keys for a turn's column: each length-delimited,
/// as attachments are. An empty list is NULL.
pub(crate) fn encode_keys(keys: &[String]) -> Option<Vec<u8>> {
    if keys.is_empty() {
        return None;
    }
    let mut bytes = Vec::new();
    for key in keys {
        prost::encoding::encode_varint(key.len() as u64, &mut bytes);
        bytes.extend_from_slice(key.as_bytes());
    }
    Some(bytes)
}

pub(crate) fn decode_keys(mut bytes: &[u8]) -> Result<Vec<String>, StoreError> {
    let corrupt = |error: String| StoreError::Corrupt(error);
    let mut keys = Vec::new();
    while !bytes.is_empty() {
        let len = prost::encoding::decode_varint(&mut bytes)
            .map_err(|error| corrupt(error.to_string()))? as usize;
        if len > bytes.len() {
            return Err(corrupt("a turn's key list ends inside a key".into()));
        }
        let (key, rest) = bytes.split_at(len);
        keys.push(String::from_utf8(key.to_vec()).map_err(|error| corrupt(error.to_string()))?);
        bytes = rest;
    }
    Ok(keys)
}

pub(crate) fn decode_attachments(mut bytes: &[u8]) -> Result<Vec<Attachment>, StoreError> {
    let mut attachments = Vec::new();
    while !bytes.is_empty() {
        attachments.push(
            Attachment::decode_length_delimited(&mut bytes)
                .map_err(|error| StoreError::Corrupt(error.to_string()))?,
        );
    }
    Ok(attachments)
}

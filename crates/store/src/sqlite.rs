//! The profile file: SQLite in WAL mode with synchronous=NORMAL, so a
//! commit costs no fsync and power loss can lose the newest transactions
//! but never corrupt the file.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;

use prost::Message as _;
use rusqlite::{Connection, TransactionBehavior};

use crate::retention::{self, Sweep};
use crate::rows::{AgentUpdate, Rows};
use crate::schema::MIGRATIONS;
use crate::{
    Absorb, Absorbed, AgentKey, AgentRow, Append, CommitClock, Committed, Cut, Delivery, Entry,
    EntryPage, Introduction, Item, KnownDevice, Marker, Notification, PageEnd, RecentDirectories,
    Record, Snapshot, Step, StoreError, SubagentChange, TrustedHost, Turn, TurnBreak, TurnEntry,
    TurnItems, TurnViolation,
};

/// Marks a file as an amux profile store ("amux").
const APPLICATION_ID: i32 = 0x616d_7578;

#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error("sqlite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("{0} is not an amux profile store")]
    Foreign(String),
    /// One of the migrations the file lacked did not run. They run in one
    /// transaction, so the file is left exactly as it was.
    #[error("{path}: store migration {migration} failed, and the store is left as it was: {error}")]
    Migration {
        path: String,
        /// The migration's place in the list, counting from 1.
        migration: u32,
        error: rusqlite::Error,
    },
}

pub struct Sqlite {
    pub(crate) conn: Connection,
    pub(crate) own_host: Vec<u8>,
    pub(crate) markers: HashMap<AgentKey, Marker>,
    /// The `suspension/1` experiment's table is there: each own agent's
    /// run is kept in it.
    pub(crate) suspension_1: bool,
    /// How many resets each replica row has absorbed since the store
    /// opened: what a replica that was told to forget its block went
    /// through, for the checks that judge it.
    #[cfg(feature = "explore")]
    pub(crate) resets: HashMap<AgentKey, u64>,
}

impl std::fmt::Debug for Sqlite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sqlite")
            .field("path", &self.conn.path())
            .finish_non_exhaustive()
    }
}

/// How long a clean shutdown's flush waits out a checkpoint another
/// connection is taking.
const FLUSH_PATIENCE: std::time::Duration = std::time::Duration::from_secs(2);

impl Sqlite {
    /// Opens or creates the profile store at `path` for the host whose own
    /// rows it holds, running the migrations the file has not had.
    pub fn open(path: &Path, own_host: impl Into<Vec<u8>>) -> Result<Self, OpenError> {
        let conn = Connection::open(path)?;
        Self::with_connection(conn, &path.display().to_string(), own_host.into())
    }

    /// Opens or creates the profile store at `path` as [`Sqlite::open`]
    /// does, for a daemon running the experiment versions in `experiments`
    /// (`workspaces/1`): their tables are made, and every other
    /// experiment's dropped, with its data (see [`crate::experiments`]),
    /// and this host's own rows keep only those versions' experimental
    /// entries. Only the store's owner opens it so; a tool that opens a
    /// copy leaves experiment tables and entries as they are.
    pub fn open_with(
        path: &Path,
        own_host: impl Into<Vec<u8>>,
        experiments: &[&str],
    ) -> Result<Self, OpenError> {
        let mut store = Self::open(path, own_host)?;
        store.settle_experiments(experiments)?;
        Ok(store)
    }

    /// Makes the tables of the experiment versions in `experiments` and
    /// drops every other experiment's, and clears from this host's own
    /// rows every experimental entry of a version not in `experiments`, as
    /// [`Sqlite::open_with`] does; for a store opened otherwise, such as
    /// one in memory. A host speaks only for its own rows: a replica's
    /// entries are its origin's, kept whatever this host runs.
    pub fn settle_experiments(&mut self, experiments: &[&str]) -> Result<(), OpenError> {
        crate::experiments::settle(&mut self.conn, &self.own_host, experiments)?;
        self.suspension_1 = experiments.contains(&crate::experiments::SUSPENSION_1.version);
        Ok(())
    }

    /// Writes an own row's experimental map whole, as the experiments this
    /// host runs say it; false when there is no such row. A replica's map
    /// is its origin's, written only by [`Sqlite::put_agent`].
    pub fn set_experimental(
        &mut self,
        agent: &AgentKey,
        map: &std::collections::BTreeMap<String, Vec<u8>>,
    ) -> Result<bool, StoreError> {
        if !self.is_own(agent) {
            return Err(StoreError::NotOwn);
        }
        self.write(|rows| rows.set_experimental(agent, map))
    }

    /// Whether an own row's workspace is still being made; false when absent.
    pub fn is_creating(&self, agent: &AgentKey) -> Result<bool, StoreError> {
        self.read(|rows| rows.is_creating(agent))
    }

    /// Marks whether an own row's workspace is still being made; false when absent.
    pub fn set_creating(&mut self, agent: &AgentKey, creating: bool) -> Result<bool, StoreError> {
        if !self.is_own(agent) {
            return Err(StoreError::NotOwn);
        }
        self.write(|rows| rows.set_creating(agent, creating))
    }

    /// The incarnation the own agent's current run began at, under the
    /// `suspension/1` experiment; none without an entry or the table.
    pub fn run_start(&self, agent: &[u8]) -> Result<Option<u32>, StoreError> {
        if !self.suspension_1 {
            return Ok(None);
        }
        self.read(|rows| rows.run_start(agent))
    }

    /// Records the incarnation the own agent's current run began at, or
    /// forgets it. Does nothing without the experiment's table.
    pub fn put_run_start(
        &mut self,
        agent: &[u8],
        incarnation: Option<u32>,
    ) -> Result<(), StoreError> {
        if !self.suspension_1 {
            return Ok(());
        }
        self.write(|rows| rows.put_run_start(agent, incarnation))
    }

    /// A store with the same schema that lives only in memory: gone when
    /// it is dropped, for exploring the store's own transitions.
    pub fn open_in_memory(own_host: impl Into<Vec<u8>>) -> Result<Self, OpenError> {
        // Running the migrations is most of what opening costs, and tests
        // and the models open thousands of stores: each starts from a copy
        // of one migrated store instead.
        static MIGRATED: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
        let image = match MIGRATED.get() {
            Some(image) => image,
            None => {
                let mut conn = Connection::open_in_memory()?;
                migrate(&mut conn, ":memory:", MIGRATIONS)?;
                let image = conn.serialize(rusqlite::MAIN_DB)?.to_vec();
                MIGRATED.get_or_init(|| image)
            }
        };
        let mut conn = Connection::open_in_memory()?;
        conn.deserialize_read_exact(rusqlite::MAIN_DB, image.as_slice(), image.len(), false)?;
        Self::with_connection(conn, ":memory:", own_host.into())
    }

    fn with_connection(
        mut conn: Connection,
        name: &str,
        own_host: Vec<u8>,
    ) -> Result<Self, OpenError> {
        let mode: String = conn.pragma_query_value(None, "journal_mode", |row| row.get(0))?;
        if !mode.eq_ignore_ascii_case("wal") {
            conn.pragma_update(None, "journal_mode", "WAL")?;
        }
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        // Every statement the rows run is one of a few dozen fixed texts;
        // kept prepared, a commit skips parsing them again for each frame.
        conn.set_prepared_statement_cache_capacity(128);
        migrate(&mut conn, name, MIGRATIONS)?;
        Ok(Self {
            conn,
            own_host,
            markers: HashMap::new(),
            suspension_1: false,
            #[cfg(feature = "explore")]
            resets: HashMap::new(),
        })
    }

    /// The underlying connection, for tests that must reach below the
    /// store's own writes.
    pub fn connection(&self) -> &Connection {
        &self.conn
    }

    /// Turns SQLite's own WAL checkpoints off, leaving every one to whoever
    /// owns the store: a commit never moves the WAL into the main file, so
    /// the main file changes only at a checkpoint its owner asked for.
    pub fn leave_checkpoints_to_owner(&self) -> Result<(), rusqlite::Error> {
        self.conn.pragma_update(None, "wal_autocheckpoint", 0)
    }

    /// Moves every committed transaction from the WAL into the database
    /// file and flushes it to the drive itself (fullfsync, which macOS
    /// needs for a flush to pass the drive's cache). Commits are otherwise
    /// not synced, so this is what a clean shutdown promises before it
    /// marks the installation clean. A checkpoint on another connection
    /// (the owner's passive one, running as a job) holds the checkpoint
    /// lock while it copies, so a busy checkpoint is tried again for up to
    /// two seconds.
    pub fn flush_to_drive(&self) -> Result<(), rusqlite::Error> {
        self.conn.pragma_update(None, "fullfsync", true)?;
        let started = std::time::Instant::now();
        let checkpoint = loop {
            let checkpoint = self
                .conn
                .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
                    row.get::<_, i64>(0)
                });
            match checkpoint {
                Ok(busy) if busy != 0 && started.elapsed() < FLUSH_PATIENCE => {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                checkpoint => break checkpoint,
            }
        };
        let restored = self.conn.pragma_update(None, "fullfsync", false);
        match checkpoint? {
            0 => restored,
            _ => Err(rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY),
                Some("a reader held the WAL through the checkpoint".into()),
            )),
        }
    }

    /// Moves every transaction committed to the WAL of the store at `path`
    /// into its main file, on a connection of its own and without waiting
    /// for a writer: the passive checkpoint, which the store's owner runs
    /// off its own thread while the store stays open there. The main file
    /// is synced once the checkpoint completes, so on success it holds
    /// exactly what was committed before the call; with SQLite's own
    /// checkpoints left to the owner, it changes again only at the owner's
    /// next one. One that cannot move the whole WAL, or cannot run at all
    /// because another connection is checkpointing, fails as busy.
    pub fn checkpoint_wal(path: &Path) -> Result<(), rusqlite::Error> {
        let conn = Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        // The journal segments below the checkpoint are deleted once it
        // completes, so its sync must pass the drive's cache too, which on
        // macOS takes a full flush (F_FULLFSYNC) rather than a plain fsync.
        conn.pragma_update(None, "checkpoint_fullfsync", true)?;
        // SQLite answers busy, the WAL's pages and the pages moved; a
        // checkpoint that could not run at all, because another connection
        // holds the checkpoint lock, answers busy with both counts -1.
        let (busy, log, checkpointed) =
            conn.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            })?;
        if busy != 0 || log < 0 || checkpointed < log {
            return Err(rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY),
                Some(format!(
                    "the checkpoint moved {checkpointed} of the WAL's {log} pages (busy {busy})"
                )),
            ));
        }
        Ok(())
    }

    /// How many rows this store's writes have changed since it opened: a
    /// count that moves whenever a write was made.
    pub fn changes(&self) -> u64 {
        self.conn.total_changes()
    }
}

/// Brings the file up to this build's schema: runs each migration it has
/// not had and stamps it with how many it now holds. A fresh file has had
/// none, so it is given them all. One transaction that takes the write lock
/// first, so two openers do not both run a migration, and a migration that
/// fails leaves the file as it was.
///
/// A file stamped higher than this build knows is one a newer build brought
/// up to date. It is opened as it is: migrations only add, so everything
/// this build reads and writes is still there.
fn migrate(conn: &mut Connection, name: &str, migrations: &[&str]) -> Result<(), OpenError> {
    let known = migrations.len() as u32;
    let had: u32 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let application_id: i32 = conn.pragma_query_value(None, "application_id", |row| row.get(0))?;
    if had >= known && application_id == APPLICATION_ID {
        return Ok(());
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let had: u32 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let application_id: i32 = tx.pragma_query_value(None, "application_id", |row| row.get(0))?;
    if had == 0 && application_id == 0 {
        tx.pragma_update(None, "application_id", APPLICATION_ID)?;
    } else if application_id != APPLICATION_ID {
        return Err(OpenError::Foreign(name.into()));
    }
    if had >= known {
        return Ok(());
    }
    for (index, migration) in migrations.iter().enumerate().skip(had as usize) {
        tx.execute_batch(migration)
            .map_err(|error| OpenError::Migration {
                path: name.into(),
                migration: index as u32 + 1,
                error,
            })?;
    }
    tx.pragma_update(None, "user_version", known)?;
    tx.commit()?;
    Ok(())
}

/// The lowest order the block counts from as items: every item from here
/// up is held, which is where an item reader's pages stop.
pub(crate) fn block_floor(row: &AgentRow, own: bool) -> Option<u64> {
    match (own, row.complete_from_order) {
        (_, Some(order)) => Some(order),
        (true, None) => Some(0),
        (false, None) => None,
    }
}

/// The revision of the snapshot a row holds; 0 before its first.
fn held_snapshot(row: &AgentRow) -> u64 {
    row.snapshot
        .as_ref()
        .map_or(0, |snapshot| snapshot.revision)
}

/// Copies the envelope fields a snapshot carries onto its row.
/// What makes one notice a different thing to tell the person. A change
/// within one, such as how many other asks are open, leaves what is owed
/// alone, and its delay with it. Another ask starts again: an answer at the
/// desk then cancels that one too.
#[derive(PartialEq)]
enum Owed {
    Ask(String),
    Blocked,
    Nothing,
}

impl Owed {
    fn of(notice: &wire::Notice) -> Self {
        match &notice.of {
            Some(wire::notice::Of::Ask(ask)) => Self::Ask(ask.key.clone()),
            Some(wire::notice::Of::Blocked(_)) => Self::Blocked,
            Some(wire::notice::Of::Died(_)) | None => Self::Nothing,
        }
    }
}

/// Only the person can answer an ask, wherever in a family it opened. A
/// member blocked or dead is its parent's to hear of and deal with.
fn is_ask(notice: &wire::Notice) -> bool {
    matches!(notice.of, Some(wire::notice::Of::Ask(_)))
}

/// An own row's part that an inventory is told of when a commit moves it:
/// its status, its title and its newest unseen turn.
type Listing = (wire::AgentStatus, Option<String>, u64);

/// What an inventory row repeats of the agent's snapshots. A commit or an
/// absorb that leaves it as it was has nothing to tell an inventory.
fn listing(row: &AgentRow) -> Listing {
    (row.status.clone(), row.title.clone(), row.unseen_turn)
}

/// Whether an ended `turn` of `row`'s is news to the person. One
/// interrupted, stopped or killed is somebody's own doing (a stop that
/// overran its deadline kills), and a child's is its parent's to read.
fn lights(row: &AgentRow, turn: &Turn) -> bool {
    use wire::TurnOutcome::{Completed, Exited, Failed};
    let meant = turn.exit.as_ref().is_some_and(|exit| {
        matches!(
            exit.cause(),
            wire::ExitCause::Stopped | wire::ExitCause::Killed
        )
    });
    row.parent.is_none() && !meant && matches!(turn.outcome(), Completed | Failed | Exited)
}

fn copy_envelope(row: &mut AgentRow, snapshot: &Snapshot) {
    let mut status = snapshot.status().clone();
    let title = status.title.take();
    row.status = status;
    // A provider subagent's title is the registry's: the provider's
    // description when its row was made, or none once a person renamed it.
    // Its host's interpreter has no say in it, here or on a replica.
    if row.native.is_none() {
        row.title = title;
    }
    row.snapshot = Some(snapshot.clone());
}

/// A turn as an outline carries it, with the items it draws above its work
/// that are held: a finished turn's openers, steers and answer, the running
/// turn's openers and steers so far.
fn turn_entry(rows: &Rows<'_>, agent: &AgentKey, turn: Turn) -> Result<TurnEntry, StoreError> {
    let keys = TurnEntry::shown_keys(&turn);
    let shown = rows.items_by_keys(agent, &keys)?;
    Ok(TurnEntry { turn, shown })
}

/// The agent's running turn: its newest, while it has not ended.
fn running_turn(rows: &Rows<'_>, agent: &AgentKey) -> Result<Option<Turn>, StoreError> {
    Ok(rows
        .newest_turn(agent)?
        .filter(|turn| turn.ended_at_ms.is_none()))
}

/// The running turn as an opening carries it, oldest first: its record with
/// what opened and steered it (those its newest items do not already
/// carry), then its newest [`wire::RUNNING_TURN_TAIL`] items. The items stop
/// before the one that would take the entry past `budget` bytes, but never
/// short of the newest. Returns the bytes it takes too.
fn running_entry(
    rows: &Rows<'_>,
    agent: &AgentKey,
    mut turn: TurnEntry,
    budget: usize,
) -> Result<(Vec<Entry>, usize), StoreError> {
    let newest =
        rows.items_of_turn_desc(agent, turn.turn.id, u64::MAX, 0, wire::RUNNING_TURN_TAIL)?;
    // An opener or steer among the newest items travels once, as an item
    // of the tail: the record carries only those below the oldest of them,
    // so each candidate is weighed with the record as it would then go.
    let record = turn.turn.encoded_len();
    let shown_below = |order: u64| -> usize {
        turn.shown
            .iter()
            .filter(|item| item.order < order)
            .map(Item::encoded_len)
            .sum()
    };
    let mut bytes = record + shown_below(u64::MAX);
    let mut items = 0;
    let mut tail = Vec::new();
    for item in newest {
        let len = item.encoded_len();
        let with = record + shown_below(item.order) + items + len;
        if !tail.is_empty() && with > budget {
            break;
        }
        bytes = with;
        items += len;
        tail.push(item);
    }
    if let Some(oldest) = tail.last().map(|item| item.order) {
        turn.shown.retain(|item| item.order < oldest);
    }
    let mut entries = vec![Entry::Turn(turn)];
    entries.extend(tail.into_iter().rev().map(Entry::Item));
    Ok((entries, bytes))
}

/// An entry an outline page may hold, before its turn's shown items are
/// read: only those that make the page are.
enum Candidate {
    Item(Item),
    Turn(Turn),
}

impl Candidate {
    /// Where it sorts, oldest first: by order, a turn's record before its
    /// first item at the same order, and an unfinished turn with no items
    /// yet newest of all.
    fn place(&self) -> (u64, u8) {
        match self {
            Self::Item(item) => (item.order, 1),
            Self::Turn(turn) if turn.first_order == 0 => (u64::MAX, 0),
            Self::Turn(turn) => (turn.first_order, 0),
        }
    }
}

/// The block's outline entries below `before`, newest first: loose items,
/// and each finished turn with items, cut at `limit` entries or before the
/// entry that would take the page past `budget` bytes, never below one
/// entry. The running turn is never among them: it is the opening's to
/// carry, and its items are read with it (`turn_items`), so paging older
/// from any opening meets finished turns and loose items only. Walks down
/// the indexes, each at most `limit` long, merged: the newest `limit` of
/// them all are among them.
fn entries(
    rows: &Rows<'_>,
    agent: &AgentKey,
    before: Option<u64>,
    limit: u32,
    budget: usize,
) -> Result<EntryPage, StoreError> {
    let row = rows.agent(agent)?.ok_or(StoreError::UnknownAgent)?;
    let own = rows.is_own(agent);
    let bottom = if own || row.exhausted {
        PageEnd::Exhausted
    } else {
        PageEnd::Boundary
    };
    let Some(floor) = block_floor(&row, own) else {
        return Ok(EntryPage {
            entries: Vec::new(),
            end: PageEnd::Boundary,
        });
    };
    if limit == 0 {
        return Ok(EntryPage {
            entries: Vec::new(),
            end: PageEnd::More,
        });
    }
    let below = before.unwrap_or(u64::MAX);
    let mut candidates: Vec<Candidate> = Vec::new();
    let mut items = |turn| -> Result<(), StoreError> {
        candidates.extend(
            rows.items_of_turn_desc(agent, turn, below, floor, limit)?
                .into_iter()
                .map(Candidate::Item),
        );
        Ok(())
    };
    items(0)?;
    candidates.extend(
        rows.finished_turns_desc(agent, below, floor, limit)?
            .into_iter()
            .map(Candidate::Turn),
    );
    candidates.sort_by_key(|candidate| std::cmp::Reverse(candidate.place()));
    let mut entries = Vec::new();
    let mut bytes = 0;
    let mut end = bottom;
    for candidate in candidates {
        if entries.len() == limit as usize {
            end = PageEnd::More;
            break;
        }
        let entry = match candidate {
            Candidate::Item(item) => Entry::Item(item),
            Candidate::Turn(turn) => Entry::Turn(turn_entry(rows, agent, turn)?),
        };
        let len = entry.encoded_len();
        if !entries.is_empty() && bytes + len > budget {
            end = PageEnd::More;
            break;
        }
        bytes += len;
        entries.push(entry);
    }
    if entries.len() == limit as usize {
        end = PageEnd::More;
    }
    Ok(EntryPage { entries, end })
}

/// The newest `n` rows of the block, oldest first.
fn last_n(rows: &Rows<'_>, agent: &AgentKey, n: u32) -> Result<Vec<Item>, StoreError> {
    let row = rows.agent(agent)?.ok_or(StoreError::UnknownAgent)?;
    let Some(floor) = block_floor(&row, rows.is_own(agent)) else {
        return Ok(Vec::new());
    };
    let mut items = rows.items_desc(agent, None, floor, n)?;
    items.reverse();
    Ok(items)
}

impl Sqlite {
    /// Runs `f` in one read transaction: every read inside sees one commit
    /// point.
    pub(crate) fn read<R>(
        &self,
        f: impl FnOnce(&Rows<'_>) -> Result<R, StoreError>,
    ) -> Result<R, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let result = f(&Rows {
            conn: &tx,
            own_host: &self.own_host,
            suspension_1: self.suspension_1,
        });
        tx.finish()?;
        result
    }

    /// Runs `f` in one write transaction: all of it lands or none of it
    /// does.
    pub(crate) fn write<R>(
        &mut self,
        f: impl FnOnce(&Rows<'_>) -> Result<R, StoreError>,
    ) -> Result<R, StoreError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let result = f(&Rows {
            conn: &tx,
            own_host: &self.own_host,
            suspension_1: self.suspension_1,
        })?;
        tx.commit()?;
        Ok(result)
    }

    pub fn own_host(&self) -> &[u8] {
        &self.own_host
    }

    pub(crate) fn is_own(&self, agent: &AgentKey) -> bool {
        agent.host == self.own_host
    }

    /// The markers set on agents, read once by a subscriber at join.
    pub fn markers(&self) -> &HashMap<AgentKey, Marker> {
        &self.markers
    }

    pub fn agent(&self, agent: &AgentKey) -> Result<Option<AgentRow>, StoreError> {
        self.read(|rows| rows.agent(agent))
    }

    /// Every agents row, own and replica.
    pub fn agents(&self) -> Result<Vec<AgentRow>, StoreError> {
        self.read(|rows| rows.agents())
    }

    /// The row an agent id names, whichever host owns it: this host's own
    /// when it holds one, since an agent id is one agent everywhere.
    pub fn agent_by_id(&self, agent_id: &[u8]) -> Result<Option<AgentRow>, StoreError> {
        self.read(|rows| rows.agent_by_id(agent_id))
    }

    /// The rows whose parent is `parent`, on any host.
    pub fn agents_of_parent(&self, parent: &AgentKey) -> Result<Vec<AgentRow>, StoreError> {
        self.read(|rows| rows.agents_of_parent(parent))
    }

    /// Every row with this exact name, own and replica: more than one when
    /// two hosts chose the same name.
    pub fn agent_by_name(&self, name: &str) -> Result<Vec<AgentRow>, StoreError> {
        self.read(|rows| rows.agents_named(name))
    }

    /// Every row whose 16-byte agent id begins with `prefix_hex`
    /// (case-insensitive ASCII hex).
    pub fn agents_by_id_prefix(&self, prefix_hex: &str) -> Result<Vec<AgentRow>, StoreError> {
        self.read(|rows| rows.agents_by_id_prefix(prefix_hex))
    }

    /// Outline entries by order, newest first, from the block only: those
    /// wholly below `before_order`, at most `limit` of them and, past the
    /// first, no more than `budget` bytes.
    pub fn entries(
        &self,
        agent: &AgentKey,
        before_order: Option<u64>,
        limit: u32,
        budget: usize,
    ) -> Result<EntryPage, StoreError> {
        self.read(|rows| entries(rows, agent, before_order, limit, budget))
    }

    /// One turn's items above `after_order`, oldest first, at most `limit`
    /// of them and, past the first, no more than `budget` bytes. None when
    /// the store holds no such turn.
    pub fn turn_items(
        &self,
        agent: &AgentKey,
        turn: u64,
        after_order: u64,
        limit: u32,
        budget: usize,
    ) -> Result<Option<TurnItems>, StoreError> {
        self.read(|rows| {
            if rows.turn(agent, turn)?.is_none() {
                return Ok(None);
            }
            let held = rows.turn_items_asc(agent, turn, after_order, limit.saturating_add(1))?;
            let mut items = Vec::new();
            let mut bytes = 0;
            let mut more = false;
            for item in held {
                let len = item.encoded_len();
                if items.len() == limit as usize || (!items.is_empty() && bytes + len > budget) {
                    more = true;
                    break;
                }
                bytes += len;
                items.push(item);
            }
            Ok(Some(TurnItems { items, done: !more }))
        })
    }

    /// One held item, in the block or not.
    pub fn get(&self, agent: &AgentKey, key: &str) -> Result<Option<Item>, StoreError> {
        self.read(|rows| rows.item(agent, key))
    }

    /// Multiple held items fetched in one query, preserving `keys` order and
    /// omitting keys not held.
    pub fn items_by_keys(&self, agent: &AgentKey, keys: &[&str]) -> Result<Vec<Item>, StoreError> {
        self.read(|rows| rows.items_by_keys(agent, keys))
    }

    /// One turn of the agent's as the store holds it, its orders those of
    /// its first and newest item.
    pub fn turn(&self, agent: &AgentKey, turn: u64) -> Result<Option<Turn>, StoreError> {
        self.read(|rows| rows.turn(agent, turn))
    }

    /// The item that carries `input_id`: for an agent message, the proof
    /// that its recipient accepted it.
    pub fn item_by_input(
        &self,
        agent: &AgentKey,
        input_id: &[u8],
    ) -> Result<Option<Item>, StoreError> {
        if input_id.is_empty() {
            return Ok(None);
        }
        self.read(|rows| rows.item_by_input(agent, input_id))
    }

    /// The order of every item a person sent the agent, ascending; None for
    /// a copy its origin has not told yet.
    pub fn marks(&self, agent: &AgentKey) -> Result<Option<Vec<u64>>, StoreError> {
        self.read(|rows| {
            let row = rows.agent(agent)?.ok_or(StoreError::UnknownAgent)?;
            rows.marks(agent, row.complete_from_order.unwrap_or(0))
        })
    }

    /// Previews of the person's messages at `orders`, in the order asked
    /// for, without those not held.
    pub fn message_previews(
        &self,
        agent: &AgentKey,
        orders: &[u64],
    ) -> Result<Vec<wire::MessagePreview>, StoreError> {
        self.read(|rows| {
            let previews = orders
                .iter()
                .map(|order| rows.message_preview(agent, *order));
            previews.filter_map(Result::transpose).collect()
        })
    }

    /// The newest `n` rows of the block, oldest first.
    pub fn last_n(&self, agent: &AgentKey, n: u32) -> Result<Vec<Item>, StoreError> {
        self.read(|rows| last_n(rows, agent, n))
    }

    /// Replica rows: the source cursor. Own rows: the ingest cursor.
    pub fn cursor(&self, agent: &AgentKey) -> Result<u64, StoreError> {
        let row = self.agent(agent)?.ok_or(StoreError::UnknownAgent)?;
        Ok(if self.is_own(agent) {
            row.ingest_cursor
        } else {
            row.source_cursor
        })
    }

    /// The snapshot, the newest `n` outline entries, oldest first, past the
    /// first no more than `budget` bytes, and the marker, read together.
    /// The running turn is the newest entry, as [`Cut::held`] says, and
    /// takes the budget first: the entries before it get what it leaves,
    /// and none when the next would not fit. A running turn with no items
    /// yet has no order to page below, so it takes neither: the `n` entries
    /// before it come as though it were not there.
    pub fn cut(&self, agent: &AgentKey, n: u32, budget: usize) -> Result<Cut, StoreError> {
        let marker = self.markers.get(agent).copied();
        self.read(|rows| {
            let row = rows.agent(agent)?.ok_or(StoreError::UnknownAgent)?;
            let in_block = block_floor(&row, rows.is_own(agent)).is_some();
            let running = match running_turn(rows, agent)? {
                Some(turn) if n > 0 && in_block => Some(turn_entry(rows, agent, turn)?),
                _ => None,
            };
            let (mut held, newest) = match running {
                None => (entries(rows, agent, None, n, budget)?.entries, Vec::new()),
                Some(turn) => {
                    let before = (turn.turn.first_order > 0).then_some(turn.turn.first_order);
                    let (newest, bytes) = running_entry(rows, agent, turn, budget)?;
                    let room = budget.saturating_sub(bytes);
                    // A running turn with no items yet has no order to page
                    // below, so the copy's block starts at the entries
                    // before it: they come as though it were not there,
                    // whatever the first one's size.
                    let paged_below = newest.len() > 1;
                    let count = if paged_below { n - 1 } else { n };
                    let mut older = entries(rows, agent, before, count, room)?.entries;
                    if paged_below
                        && older
                            .first()
                            .is_some_and(|entry| entry.encoded_len() > room)
                    {
                        older.clear();
                    }
                    (older, newest)
                }
            };
            // Newest first until here.
            held.reverse();
            held.extend(newest);
            let floor = row.complete_from_order.unwrap_or(0);
            Ok(Cut {
                snapshot: row.snapshot,
                held,
                marker,
                marks: rows.marks(agent, floor)?,
            })
        })
    }

    /// What a copy that holds the outline through `revision` is missing:
    /// every outline record revised since, in revision order (an item no
    /// finished turn holds, the unfinished turn's record, and each finished
    /// turn revised since as its entry), when they weigh at most `budget`
    /// bytes; None when they weigh more, and a tail is the answer. However
    /// many records that is: a long turn revises hundreds of small items,
    /// and a copy that takes them keeps its block, where a tail would have
    /// it start over. A finished turn never changes, so a turn that ended
    /// before `revision` is never in it. The unfinished turn's record comes
    /// alone: what opened and steered it the copy holds, or it is among the
    /// items revised since.
    pub fn after(
        &self,
        agent: &AgentKey,
        revision: u64,
        budget: usize,
    ) -> Result<Option<Vec<Entry>>, StoreError> {
        /// Rows read at a time: a short delta is one read, and one far
        /// past the budget is given up after a few.
        const CHUNK: u32 = 64;
        self.read(|rows| {
            let mut entries = Vec::new();
            let mut bytes = 0;
            let mut from = revision;
            loop {
                let items = rows.open_items_after(agent, from, CHUNK)?;
                let more = items.len() == CHUNK as usize;
                for item in items {
                    from = item.revision;
                    bytes += item.encoded_len();
                    entries.push(Entry::Item(item));
                }
                if bytes > budget {
                    return Ok(None);
                }
                if !more {
                    break;
                }
            }
            let mut from = revision;
            loop {
                let turns = rows.turns_after(agent, from, CHUNK)?;
                let more = turns.len() == CHUNK as usize;
                for turn in turns {
                    from = turn.revision;
                    let entry = Entry::Turn(match turn.ended_at_ms {
                        Some(_) => turn_entry(rows, agent, turn)?,
                        None => TurnEntry {
                            turn,
                            shown: Vec::new(),
                        },
                    });
                    bytes += entry.encoded_len();
                    entries.push(entry);
                }
                if bytes > budget {
                    return Ok(None);
                }
                if !more {
                    break;
                }
            }
            entries.sort_by_key(Entry::revision);
            Ok(Some(entries))
        })
    }

    /// Whether the store holds every item of one of the agent's turns, or
    /// only some: a copy that joined while it ran, or whose budget trimmed
    /// it. For the running turn, every item from its first to the newest
    /// held: a copy that opened on it holds what opened it and its newest
    /// items, its earlier work at the origin. None when it holds no such
    /// turn.
    pub fn turn_whole(&self, agent: &AgentKey, turn: u64) -> Result<Option<bool>, StoreError> {
        self.read(|rows| match rows.turn(agent, turn)? {
            None => Ok(None),
            Some(held) if held.ended_at_ms.is_some() => rows.turn_whole(agent, turn),
            // A running turn's record says no last order, so what is
            // held is counted from its first.
            Some(held) => {
                let (lowest, highest, count) = rows.turn_held(agent, turn)?;
                let from = match held.first_order {
                    0 => lowest,
                    first => first,
                };
                Ok(Some(
                    count == 0 || (lowest == from && count == highest - from + 1),
                ))
            }
        })
    }

    pub fn set_marker(&mut self, agent: &AgentKey, marker: Option<Marker>) {
        match marker {
            Some(marker) => {
                self.markers.insert(agent.clone(), marker);
            }
            None => {
                self.markers.remove(agent);
            }
        }
    }

    /// Creates a row whole, or updates the columns its role owns: for an
    /// own row its registry columns (kind, name, folder, parent, lifecycle,
    /// exit cause and detail, creation time and incarnation), and for a
    /// replica those and the phase, working_on, phase_since, git and
    /// experimental map its inventory row carries, the map replaced whole. Committed state is kept, except that an own
    /// row moving to a new incarnation is back in phase starting: the new
    /// process has said nothing yet.
    pub fn put_agent(&mut self, row: &AgentRow) -> Result<(), StoreError> {
        let update = if self.is_own(&row.agent) {
            AgentUpdate::RegistryOwn
        } else {
            AgentUpdate::RegistryReplica
        };
        self.write(|rows| rows.upsert_agent(row, update))
    }

    /// Writes several rows as [`Sqlite::put_agent`] does, in one
    /// transaction: an agent's process ending and the provider subagents it
    /// ran ending with it land together, or not at all. Each own row it
    /// writes exited has its unfinished turn ended in the same transaction:
    /// outcome exited, with the row's exit. The interpreter ends a
    /// turn the provider exits under; this ends the one it never could, its
    /// process killed or gone, so the agent's last turn folds like any other
    /// rather than staying open for ever. Returns each turn it ended, by its
    /// agent, to be told to its readers.
    pub fn put_agents(&mut self, agents: &[AgentRow]) -> Result<Vec<(AgentKey, Turn)>, StoreError> {
        let own_host = self.own_host.clone();
        self.write(|rows| {
            let mut ended = Vec::new();
            for row in agents {
                let is_own = row.agent.host == own_host;
                rows.upsert_agent(
                    row,
                    if is_own {
                        AgentUpdate::RegistryOwn
                    } else {
                        AgentUpdate::RegistryReplica
                    },
                )?;
                if is_own
                    && row.lifecycle == wire::Lifecycle::Exited as i32
                    && let Some(turn) = end_open_turn(
                        rows,
                        &row.agent,
                        wire::TurnOutcome::Exited,
                        Some(row.exit()),
                    )?
                {
                    if lights(row, &turn) {
                        rows.set_unseen_turn(&row.agent, turn.id, true)?;
                    }
                    ended.push((row.agent.clone(), turn));
                }
            }
            Ok(ended)
        })
    }

    /// The live agents below `parent` in the rows held: own rows walked
    /// into, each replica row counting itself and what its origin counted
    /// below it.
    pub fn live_descendants(&self, parent: &AgentKey) -> Result<u32, StoreError> {
        self.read(|rows| rows.live_descendants(parent))
    }

    /// Writes an own row's count of live descendants; false when there is
    /// no such row.
    pub fn set_descendants(&mut self, agent: &AgentKey, count: u32) -> Result<bool, StoreError> {
        self.write(|rows| rows.set_descendants(agent, count))
    }

    /// The person has seen an own agent's finished turns up to `turn`.
    /// False when that changes nothing: it had none unseen, or a newer one.
    pub fn mark_seen(&mut self, agent: &AgentKey, turn: u64) -> Result<bool, StoreError> {
        if !self.is_own(agent) {
            return Err(StoreError::NotOwn);
        }
        self.write(|rows| rows.mark_seen(agent, turn))
    }

    /// Writes an own row's phase and when it began, which otherwise only a
    /// committed snapshot sets: the daemon's word for a process that is
    /// gone and left its row live. False when there is no such row.
    pub fn set_phase(
        &mut self,
        agent: &AgentKey,
        phase: wire::Phase,
        since_ms: i64,
    ) -> Result<bool, StoreError> {
        if !self.is_own(agent) {
            return Err(StoreError::NotOwn);
        }
        self.write(|rows| {
            rows.update_status(agent, |status| {
                status.phase = phase as i32;
                status.phase_since_ms = since_ms;
            })
        })
    }

    /// Removes an agent whole: row, items, deliveries and notifications.
    pub fn delete_agent(&mut self, agent: &AgentKey) -> Result<(), StoreError> {
        self.markers.remove(agent);
        #[cfg(feature = "explore")]
        self.resets.remove(agent);
        self.write(|rows| rows.remove_agent(agent))
    }

    /// Commits journal frames to an own row in one transaction.
    pub fn commit(
        &mut self,
        agent: &AgentKey,
        frames: &[(u64, Step)],
        clock: CommitClock,
    ) -> Result<Committed, StoreError> {
        if !self.is_own(agent) {
            return Err(StoreError::NotOwn);
        }
        self.write(|rows| commit(rows, agent, frames, clock))
    }

    /// [`Sqlite::commit`], and then `then` on the agent's review inside the
    /// same transaction: what the committed records ask of the review lands
    /// with them and with the cursor past them, or none of it does. An
    /// error from `then` rolls the whole commit back, so the frames are read
    /// again.
    pub fn commit_reviewed<T, E: From<StoreError>>(
        &mut self,
        agent: &AgentKey,
        frames: &[(u64, Step)],
        clock: CommitClock,
        then: impl FnOnce(&Committed, &crate::reviews::ReviewWriter<'_>) -> Result<T, E>,
    ) -> Result<(Committed, T), E> {
        if !self.is_own(agent) {
            return Err(StoreError::NotOwn.into());
        }
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(StoreError::from)?;
        let rows = Rows {
            conn: &tx,
            own_host: &self.own_host,
            suspension_1: self.suspension_1,
        };
        let committed = commit(&rows, agent, frames, clock)?;
        let then = then(&committed, &crate::reviews::ReviewWriter::new(&rows, agent))?;
        tx.commit().map_err(StoreError::from)?;
        Ok((committed, then))
    }

    /// Moves an own row's ingest cursor back to where its journal now
    /// ends, after a power cut took the journal's tail but not the store's
    /// commit of it. Everything committed stays, and so does the next
    /// revision: what the agent writes again is new to every reader.
    pub fn rewind_cursor(&mut self, agent: &AgentKey, cursor: u64) -> Result<(), StoreError> {
        if !self.is_own(agent) {
            return Err(StoreError::NotOwn);
        }
        if self.write(|rows| rows.rewind_cursor(agent, cursor))? {
            Ok(())
        } else {
            Err(StoreError::UnknownAgent)
        }
    }

    pub fn absorb(&mut self, agent: &AgentKey, what: Absorb) -> Result<Absorbed, StoreError> {
        if self.is_own(agent) {
            return Err(StoreError::NotReplica);
        }
        let marker = match &what {
            Absorb::CaughtUp(_) => Some(Some(Marker::CaughtUp)),
            Absorb::Reset { .. } => Some(None),
            _ => None,
        };
        #[cfg(feature = "explore")]
        let reset = matches!(what, Absorb::Reset { .. });
        let absorbed = self.write(|rows| absorb(rows, agent, what))?;
        if let Some(marker) = marker {
            self.set_marker(agent, marker);
        }
        #[cfg(feature = "explore")]
        if reset {
            *self.resets.entry(agent.clone()).or_default() += 1;
        }
        Ok(absorbed)
    }

    /// Every paired host.
    pub fn trusted_hosts(&self) -> Result<Vec<TrustedHost>, StoreError> {
        self.read(|rows| rows.trusted_hosts())
    }

    /// Writes `host` over what was kept of it, as a host known unpaired too.
    pub fn put_trusted_host(&mut self, host: &TrustedHost) -> Result<(), StoreError> {
        if host.host_id == self.own_host {
            return Err(StoreError::OwnHost);
        }
        self.write(|rows| rows.put_trusted_host(host))
    }

    /// Forgets the paired host, and with it the generation its inventory
    /// last reported. It stays known, so a host just unpaired is not shown
    /// as a new one.
    pub fn remove_trusted_host(&mut self, host: &[u8]) -> Result<(), StoreError> {
        self.write(|rows| rows.remove_trusted_host(host))
    }

    /// Notes when a link of the paired host's own was last up.
    pub fn set_last_seen(&mut self, host: &[u8], at_ms: i64) -> Result<(), StoreError> {
        self.write(|rows| rows.set_last_seen(host, at_ms))
    }

    /// What paired hosts have still to be told of one another.
    pub fn introductions(&self) -> Result<Vec<Introduction>, StoreError> {
        self.read(|rows| rows.introductions())
    }

    /// Writes `row` over what its host was to be told about the same one.
    pub fn put_introduction(&mut self, row: &Introduction) -> Result<(), StoreError> {
        self.write(|rows| rows.put_introduction(row))
    }

    /// Drops what `told` was to be told about `about`.
    pub fn remove_introduction(&mut self, told: &[u8], about: &[u8]) -> Result<(), StoreError> {
        self.write(|rows| rows.remove_introduction(told, about))
    }

    /// Every host not paired that this profile still knows something of.
    pub fn known_devices(&self) -> Result<Vec<KnownDevice>, StoreError> {
        self.read(|rows| rows.known_devices())
    }

    /// Writes `device` over what was kept of it.
    pub fn put_known_device(&mut self, device: &KnownDevice) -> Result<(), StoreError> {
        self.write(|rows| rows.put_known_device(device))
    }

    /// The agent's draft, encoded, when one is kept.
    pub fn draft(&self, agent_id: &[u8]) -> Result<Option<Vec<u8>>, StoreError> {
        self.read(|rows| rows.draft(agent_id))
    }

    /// Keeps the encoded draft for the agent.
    pub fn put_draft(&mut self, agent_id: &[u8], draft: &[u8]) -> Result<(), StoreError> {
        self.write(|rows| rows.put_draft(agent_id, draft))
    }

    /// Forgets the agent's draft; true when one was kept.
    pub fn delete_draft(&mut self, agent_id: &[u8]) -> Result<bool, StoreError> {
        self.write(|rows| rows.delete_draft(agent_id))
    }

    /// Marks `path` used at `at_ms` (a later use wins) and keeps only the
    /// [`RECENT_DIRECTORIES`](crate::RECENT_DIRECTORIES) most recently used.
    pub fn record_recent_directory(&mut self, path: &str, at_ms: i64) -> Result<(), StoreError> {
        self.write(|rows| rows.record_recent_directory(path, at_ms))
    }

    /// Takes `path` off the recent directories at `at_ms`, until it is
    /// recorded as used again.
    pub fn remove_recent_directory(&mut self, path: &str, at_ms: i64) -> Result<(), StoreError> {
        self.write(|rows| rows.remove_recent_directory(path, at_ms))
    }

    /// The directories agents were started in, and those taken off the list.
    pub fn recent_directories(&self) -> Result<RecentDirectories, StoreError> {
        self.read(|rows| rows.recent_directories())
    }

    /// Records the generation `host`'s inventory last reported.
    pub fn record_host_generation(
        &mut self,
        host: &[u8],
        generation: u64,
    ) -> Result<(), StoreError> {
        if host == self.own_host {
            return Err(StoreError::OwnHost);
        }
        self.write(|rows| rows.set_host_generation(host, generation))
    }

    pub fn host_generation(&self, host: &[u8]) -> Result<Option<u64>, StoreError> {
        self.read(|rows| rows.host_generation(host))
    }

    /// The bytes own rows (or replica rows) hold against their budget.
    pub fn pool_bytes(&self, own: bool) -> Result<u64, StoreError> {
        self.read(|rows| rows.pool_bytes(own))
    }

    /// Brings own rows under `budget` bytes: exited agents whole, least
    /// recently active first, never an exited child whose parent's row says
    /// live; then the largest remaining agent trimmed by about `chunk`
    /// bytes per round, never below its newest `floor_k` rows. Returns what
    /// it removed, so the daemon deletes the removed agents' directories.
    pub fn sweep_own(
        &mut self,
        budget: u64,
        chunk: u64,
        floor_k: u32,
    ) -> Result<Sweep, StoreError> {
        let sweep = self.write(|rows| retention::sweep_own(rows, budget, chunk, floor_k))?;
        for agent in &sweep.removed {
            self.markers.remove(agent);
            #[cfg(feature = "explore")]
            self.resets.remove(agent);
        }
        Ok(sweep)
    }

    /// Brings replica rows under `budget` bytes: every row of agents with
    /// no open source, least recently used first by `last_used` (the
    /// runtime's clock; where it has no entry, the row's `phase_since_ms`,
    /// which every replica row holds from its origin's inventory, unlike
    /// last activity, written only when a snapshot is absorbed), keeping
    /// their agents rows with an empty block; then sourced agents trimmed
    /// to their newest `floor_k` rows, largest first.
    pub fn sweep_replicas(
        &mut self,
        budget: u64,
        floor_k: u32,
        sourced: &HashSet<AgentKey>,
        last_used: &HashMap<AgentKey, i64>,
    ) -> Result<Sweep, StoreError> {
        let sweep = self
            .write(|rows| retention::sweep_replicas(rows, budget, floor_k, sourced, last_used))?;
        for agent in &sweep.removed {
            self.markers.remove(agent);
            #[cfg(feature = "explore")]
            self.resets.remove(agent);
        }
        Ok(sweep)
    }

    pub fn put_delivery(&mut self, delivery: &Delivery) -> Result<(), StoreError> {
        self.write(|rows| rows.put_delivery(delivery))
    }

    pub fn deliveries(&self) -> Result<Vec<Delivery>, StoreError> {
        self.read(|rows| rows.deliveries())
    }

    pub fn remove_delivery(&mut self, delivery: &Delivery) -> Result<(), StoreError> {
        self.write(|rows| rows.remove_delivery(delivery))
    }

    pub fn notifications(&self) -> Result<Vec<Notification>, StoreError> {
        self.read(|rows| rows.notifications())
    }

    pub fn put_notification(&mut self, notification: &Notification) -> Result<(), StoreError> {
        self.write(|rows| rows.put_notification(notification))
    }

    pub fn remove_notifications(&mut self, agent_id: &[u8]) -> Result<(), StoreError> {
        self.write(|rows| rows.remove_notifications(agent_id))
    }

    /// Removes one notification: the one a sender just sent.
    pub fn remove_notification(&mut self, notification: &Notification) -> Result<(), StoreError> {
        self.write(|rows| rows.remove_notification(&notification.agent_id, notification.revision))
    }
}

/// Consecutive streaming appends to the same item key buffered in memory and
/// written as a single SQLite `text || excluded.text` update, avoiding O(N²)
/// row copies within a commit or absorb batch.
struct PendingAppend {
    key: String,
    position: u64,
    turn: u64,
    revision: u64,
    text: String,
}

/// One agent's row while a commit writes it: the host's, or a provider
/// subagent's its parts are filed under.
struct Writing {
    row: AgentRow,
    /// The row's [`listing`] as the commit found it.
    listed: Listing,
    next_position: u64,
    records: Vec<Record>,
    /// The turns this commit has read or written, as their rows now hold
    /// them; None for a turn with no row yet.
    turns: HashMap<u64, Option<Turn>>,
    /// Turns that received items in this commit: one whose record was
    /// written before it had any is written again before the transaction
    /// ends (see [`Writing::place_turns`]).
    filed_turns: BTreeSet<u64>,
    violations: Vec<TurnViolation>,
    pending_append: Option<PendingAppend>,
}

impl Writing {
    fn open(rows: &Rows<'_>, row: AgentRow) -> Result<Self, StoreError> {
        // Retention empties an ended provider subagent's block and keeps
        // its row, the block starting above what it held: a continuation
        // files from there, not from order 1 under what a replica holds.
        let next_position = rows
            .max_position(&row.agent)?
            .map_or(1, |position| position + 1)
            .max(row.complete_from_order.unwrap_or(1));
        Ok(Self {
            listed: listing(&row),
            row,
            next_position,
            records: Vec::new(),
            turns: HashMap::new(),
            filed_turns: BTreeSet::new(),
            violations: Vec::new(),
            pending_append: None,
        })
    }

    fn flush_append(&mut self, rows: &Rows<'_>) -> Result<(), StoreError> {
        if let Some(pending) = self.pending_append.take() {
            rows.extend_at(
                &self.row.agent,
                &pending.key,
                pending.position,
                &pending.text,
                pending.revision,
            )?;
        }
        Ok(())
    }

    /// The turn's row as it stands, read once per commit.
    fn turn(&mut self, rows: &Rows<'_>, id: u64) -> Result<Option<&Turn>, StoreError> {
        if !self.turns.contains_key(&id) {
            let held = rows.turn(&self.row.agent, id)?;
            self.turns.insert(id, held);
        }
        Ok(self.turns[&id].as_ref())
    }

    /// Whether the turn has a row that says it ended.
    fn ended(&mut self, rows: &Rows<'_>, id: u64) -> Result<bool, StoreError> {
        Ok(id != 0
            && self
                .turn(rows, id)?
                .is_some_and(|turn| turn.ended_at_ms.is_some()))
    }

    fn broke(&mut self, turn: u64, broke: TurnBreak) {
        self.violations.push(TurnViolation {
            agent: self.row.agent.clone(),
            turn,
            broke,
        });
    }

    /// Writes the turn with the agent's next revision and the orders of the
    /// items stamped with it, and records it. A turn with no item yet whose
    /// first is the next this commit files names the order that item is
    /// about to take (`opens_at`), so a reader told of the turn before its
    /// first item knows where it begins. Its last order is said only with
    /// its end: an unfinished turn's moves with every item, and a record
    /// says nothing that changes without a revision of its own.
    fn put_turn(
        &mut self,
        rows: &Rows<'_>,
        mut turn: Turn,
        opens_at: Option<u64>,
    ) -> Result<(), StoreError> {
        self.flush_append(rows)?;
        let agent = &self.row.agent;
        let (first, last) = rows
            .turn_span(agent, turn.id)?
            .or(opens_at.map(|order| (order, order)))
            .unwrap_or((0, 0));
        turn.first_order = first;
        turn.last_order = match turn.ended_at_ms {
            Some(_) => last,
            None => 0,
        };
        turn.revision = self.row.next_revision;
        self.row.next_revision += 1;
        rows.put_turn(agent, &turn)?;
        self.filed_turns.remove(&turn.id);
        self.turns.insert(turn.id, Some(turn.clone()));
        self.records.push(Record::Turn(turn));
        Ok(())
    }

    /// Writes again, with a revision, each turn that got its first item in
    /// this commit after its record was written saying it had none, so
    /// that a record whose turn has items always says where they begin.
    /// Run once per commit, after its last item. A turn with no row yet
    /// takes its first order when its record comes.
    fn place_turns(&mut self, rows: &Rows<'_>) -> Result<(), StoreError> {
        let filed = std::mem::take(&mut self.filed_turns);
        for id in filed {
            if let Some(Some(held)) = self.turns.get(&id)
                && held.first_order == 0
                && held.ended_at_ms.is_none()
            {
                self.put_turn(rows, held.clone(), None)?;
            }
        }
        Ok(())
    }

    /// The turns a step says again the end of, which had already ended:
    /// what a new incarnation writes as it closes the turn its killed
    /// predecessor left open, which the daemon ended when it found the
    /// process gone. The same step finalizes the rows the kill cut off (a
    /// streaming text, a running call, an open ask); for these turns those
    /// changes are not filed, and are no interpreter's bug.
    fn recovered(&mut self, rows: &Rows<'_>, turns: &[Turn]) -> Result<BTreeSet<u64>, StoreError> {
        let mut recovered = BTreeSet::new();
        for turn in turns.iter().filter(|turn| turn.ended_at_ms.is_some()) {
            if self.ended(rows, turn.id)? {
                recovered.insert(turn.id);
            }
        }
        Ok(recovered)
    }

    /// Files one turn record a step carries: upserted by its id with the
    /// agent's next revision. One for a turn that has ended is not applied:
    /// a finished turn never changes, and the record is the provider's end
    /// said a second time, as a new incarnation says it of a turn its
    /// killed predecessor left open, which the daemon already ended for it.
    /// One with a higher id than the newest turn while that is unfinished
    /// ends it first.
    fn file_turn(
        &mut self,
        rows: &Rows<'_>,
        turn: &Turn,
        opens_at: Option<u64>,
    ) -> Result<(), StoreError> {
        if self.ended(rows, turn.id)? {
            return Ok(());
        }
        let newest = rows.newest_turn(&self.row.agent)?;
        if let Some(older) =
            newest.filter(|older| older.id < turn.id && older.ended_at_ms.is_none())
        {
            let older_id = older.id;
            let ended = end_turn(
                rows,
                &self.row.agent,
                older,
                wire::TurnOutcome::Unspecified,
                None,
            )?;
            self.put_turn(rows, ended, None)?;
            self.broke(older_id, TurnBreak::EndedByNewer { newer: turn.id });
        }
        self.put_turn(rows, turn.clone(), opens_at)
    }

    fn live(&self) -> bool {
        self.row.lifecycle == wire::Lifecycle::Live as i32
    }

    /// Files one agent's part of a step: its items and appends, its turn
    /// records each at its place among them, then its snapshot. Each takes
    /// the agent's next revision, and each new key its next order and the
    /// turn it is stamped with.
    ///
    /// A turn's record is filed where the turn's life puts it, so every
    /// reader of the agent's revisions meets a turn before its items and
    /// its end before anything of the next: a record that opens or restates
    /// a turn goes before the first item of that turn the step carries, and
    /// one that ends a turn after the last item and append of it. The end
    /// is then the newest revision of everything the turn holds, which is
    /// what lets a copy that heard it keep the turn for good. Items are
    /// judged against the turns as they stand when each is filed, so a step
    /// that ends a turn may still carry that turn's last items.
    fn file(
        &mut self,
        rows: &Rows<'_>,
        part: Part<'_>,
        clock: CommitClock,
    ) -> Result<(), StoreError> {
        let Part {
            items,
            appends,
            snapshot,
            turns,
        } = part;
        let agent = self.row.agent.clone();
        let recovered = self.recovered(rows, turns)?;
        // The items and appends not yet filed.
        let mut next = 0;
        let mut appends: Vec<&wire::Append> = appends.iter().collect();
        if !turns.is_empty() {
            // The turn each item belongs to, and whether its key is new: a
            // held key keeps the turn it was first committed with, whatever
            // it is stamped with now.
            let mut of = Vec::with_capacity(items.len());
            for item in items {
                let held = rows.item_turn(&agent, &item.key)?;
                of.push((held.unwrap_or(item.turn), held.is_none()));
            }
            for turn in turns {
                let ends = turn.ended_at_ms.is_some();
                let mine = |(of, _): &(u64, bool)| *of == turn.id;
                let until = next
                    + match ends {
                        true => of[next..].iter().rposition(mine).map_or(0, |at| at + 1),
                        false => of[next..].iter().position(mine).unwrap_or(0),
                    };
                for item in &items[next..until] {
                    self.file_item(rows, item, &recovered)?;
                }
                next = until;
                if ends {
                    let mut rest = Vec::with_capacity(appends.len());
                    for append in appends {
                        if rows.item_turn(&agent, &append.key)? == Some(turn.id) {
                            self.file_append(rows, append, &recovered)?;
                        } else {
                            rest.push(append);
                        }
                    }
                    appends = rest;
                }
                // The turn's first item, when it is the next filed and new.
                let opens_at = (!ends && of.get(next).is_some_and(|next| mine(next) && next.1))
                    .then_some(self.next_position);
                self.file_turn(rows, turn, opens_at)?;
            }
        }
        for item in &items[next..] {
            self.file_item(rows, item, &recovered)?;
        }
        for append in appends {
            self.file_append(rows, append, &recovered)?;
        }
        if let Some(snapshot) = snapshot {
            let row = &mut self.row;
            let mut snapshot = snapshot.clone();
            snapshot.revision = row.next_revision;
            row.next_revision += 1;
            let was = row
                .snapshot
                .as_ref()
                .and_then(|last| last.notice.as_deref())
                .map(Owed::of);
            copy_envelope(row, &snapshot);
            let now = snapshot.notice.as_deref().map(Owed::of);
            if now != was {
                rows.remove_notifications(&agent.agent)?;
                let notice = snapshot
                    .notice
                    .as_ref()
                    .filter(|notice| row.parent.is_none() || is_ask(notice));
                if let Some(notice) = notice {
                    rows.put_notification(&Notification {
                        agent_id: agent.agent.clone(),
                        revision: snapshot.revision,
                        due_at_ms: clock.now_ms + clock.notify_delay_ms,
                        // The person reads a push by what the agent is
                        // about; its name is only an address.
                        name: row.title.clone().unwrap_or_else(|| row.name.clone()),
                        notice: notice.encode_to_vec(),
                    })?;
                }
            }
            self.records.push(Record::Snapshot(snapshot));
        }
        Ok(())
    }

    /// Whether `key` is an item of a turn this step closes again (see
    /// [`Writing::recovered`]). What the recovery changes of such a turn is
    /// kept as the kill left it: the turn was announced finished, and a
    /// finished turn never changes for anyone who cached it.
    fn recovering(
        &self,
        rows: &Rows<'_>,
        recovered: &BTreeSet<u64>,
        key: &str,
    ) -> Result<bool, StoreError> {
        Ok(!recovered.is_empty()
            && rows
                .item_turn(&self.row.agent, key)?
                .is_some_and(|turn| recovered.contains(&turn)))
    }

    /// Files one item with the agent's next revision: a new key takes the
    /// next order and the turn it is stamped with, a held key keeps both.
    fn file_item(
        &mut self,
        rows: &Rows<'_>,
        item: &Item,
        recovered: &BTreeSet<u64>,
    ) -> Result<(), StoreError> {
        self.flush_append(rows)?;
        if self.recovering(rows, recovered, &item.key)? {
            return Ok(());
        }
        let agent = self.row.agent.clone();
        let mut item = item.clone();
        item.revision = self.row.next_revision;
        self.row.next_revision += 1;
        // A new key stamped with a turn that has ended would sit
        // outside that turn's span, or move it: it is filed loose.
        let stamped = item.turn;
        let late = self.ended(rows, stamped)?;
        if late {
            item.turn = 0;
        }
        let (order, turn, from_person) = rows.commit_item(&agent, &item, self.next_position)?;
        let new = order == self.next_position;
        if new {
            self.next_position += 1;
            if late && !recovered.contains(&stamped) {
                self.broke(
                    stamped,
                    TurnBreak::NewKeyAfterEnd {
                        key: item.key.clone(),
                    },
                );
            }
        } else if self.ended(rows, turn)? {
            self.broke(
                turn,
                TurnBreak::ChangedAfterEnd {
                    key: item.key.clone(),
                },
            );
        }
        (item.order, item.turn, item.from_person) = (order, turn, from_person);
        if turn != 0 {
            self.filed_turns.insert(turn);
        }
        self.records.push(Record::Item(item));
        Ok(())
    }

    /// Files one append with the agent's next revision, when the item it
    /// extends is held. Consecutive appends to the same key coalesce in memory
    /// and flush to SQLite as a single row update.
    fn file_append(
        &mut self,
        rows: &Rows<'_>,
        append: &wire::Append,
        recovered: &BTreeSet<u64>,
    ) -> Result<(), StoreError> {
        if let Some(pending) = self.pending_append.as_mut() {
            if pending.key == append.key {
                if !recovered.is_empty() && recovered.contains(&pending.turn) {
                    return Ok(());
                }
                let base_revision = pending.revision;
                let turn = pending.turn;
                let revision = self.row.next_revision;
                pending.text.push_str(&append.text);
                pending.revision = revision;
                if self.ended(rows, turn)? {
                    self.broke(
                        turn,
                        TurnBreak::ChangedAfterEnd {
                            key: append.key.clone(),
                        },
                    );
                }
                self.row.next_revision += 1;
                self.records.push(Record::Append(Append {
                    key: append.key.clone(),
                    base_revision,
                    revision,
                    text: append.text.clone(),
                }));
                return Ok(());
            }
            self.flush_append(rows)?;
        }
        let Some((position, base_revision, turn)) = rows.item_meta(&self.row.agent, &append.key)?
        else {
            // The item it extends was never committed: nothing to extend.
            return Ok(());
        };
        if !recovered.is_empty() && recovered.contains(&turn) {
            return Ok(());
        }
        let revision = self.row.next_revision;
        if self.ended(rows, turn)? {
            self.broke(
                turn,
                TurnBreak::ChangedAfterEnd {
                    key: append.key.clone(),
                },
            );
        }
        self.row.next_revision += 1;
        self.pending_append = Some(PendingAppend {
            key: append.key.clone(),
            position,
            turn,
            revision,
            text: append.text.clone(),
        });
        self.records.push(Record::Append(Append {
            key: append.key.clone(),
            base_revision,
            revision,
            text: append.text.clone(),
        }));
        Ok(())
    }

    /// The text a parent's report of the turn carries, and how the turn
    /// ended: from its ended record, which the interpreter writes in the
    /// same step as the report, its answer's items' text in order. A report
    /// with no such record still reaches the parent, with no words and no
    /// outcome, so the parent is never left waiting on it.
    fn report_of(
        &mut self,
        rows: &Rows<'_>,
        report: &wire::TurnReport,
    ) -> Result<(String, i32), StoreError> {
        self.flush_append(rows)?;
        let agent = self.row.agent.clone();
        let Some(turn) = self
            .turn(rows, report.turn_id)?
            .filter(|turn| turn.ended_at_ms.is_some())
            .cloned()
        else {
            return Ok((String::new(), wire::TurnOutcome::Unspecified as i32));
        };
        let mut texts = Vec::new();
        for key in &turn.answer {
            texts.push(rows.item_text(&agent, key)?);
        }
        Ok((texts.join("\n\n"), turn.outcome))
    }
}

/// What one agent's part of a step files: the host's own fields of the
/// step, or a provider subagent's part.
struct Part<'a> {
    items: &'a [Item],
    appends: &'a [wire::Append],
    snapshot: Option<&'a Snapshot>,
    turns: &'a [Turn],
}

/// The turn ended as the store ends one its interpreter never did: with
/// `outcome` and the incarnation end it went with, at its newest item's
/// time, or its start when it has none, so its length is the work it saw
/// and not however long the store took to learn it would not go on. Its
/// body, which only clients read, is left as the interpreter wrote it.
fn end_turn(
    rows: &Rows<'_>,
    agent: &AgentKey,
    mut turn: Turn,
    outcome: wire::TurnOutcome,
    exit: Option<wire::IncarnationEnd>,
) -> Result<Turn, StoreError> {
    let span = rows.turn_span(agent, turn.id)?;
    // The orders its items took, which a turn says whole once it ends.
    (turn.first_order, turn.last_order) = span.unwrap_or((0, 0));
    let newest = match span {
        Some((_, last)) => rows.item_at_ms(agent, last)?,
        None => None,
    };
    turn.ended_at_ms = Some(newest.unwrap_or(turn.started_at_ms).max(turn.started_at_ms));
    // What opened and steered it the running record already names: the
    // interpreter writes it again as each input joins.
    turn.outcome = outcome as i32;
    turn.exit = exit;
    Ok(turn)
}

/// Ends the agent's unfinished turn, its newest, if it has one: with the
/// agent's next revision, as a commit would write it. Returns it ended.
fn end_open_turn(
    rows: &Rows<'_>,
    agent: &AgentKey,
    outcome: wire::TurnOutcome,
    exit: Option<wire::IncarnationEnd>,
) -> Result<Option<Turn>, StoreError> {
    let Some(open) = rows
        .newest_turn(agent)?
        .filter(|turn| turn.ended_at_ms.is_none())
    else {
        return Ok(None);
    };
    let revision = rows
        .take_next_revision(agent)?
        .ok_or(StoreError::UnknownAgent)?;
    let mut turn = end_turn(rows, agent, open, outcome, exit)?;
    turn.revision = revision;
    rows.put_turn(agent, &turn)?;
    Ok(Some(turn))
}

/// The row a subagent's part names, when it is one of `host`'s own
/// provider subagents: a part naming anything else is not the host's to
/// write, and is skipped.
fn subagent_row(
    rows: &Rows<'_>,
    host: &AgentKey,
    agent_id: &[u8],
) -> Result<Option<AgentRow>, StoreError> {
    let key = AgentKey::new(host.host.clone(), agent_id.to_vec());
    Ok(rows
        .agent(&key)?
        .filter(|row| row.native.is_some() && row.parent.as_ref() == Some(host)))
}

fn commit(
    rows: &Rows<'_>,
    agent: &AgentKey,
    frames: &[(u64, Step)],
    clock: CommitClock,
) -> Result<Committed, StoreError> {
    let host = rows.agent(agent)?.ok_or(StoreError::UnknownAgent)?;
    let mut host = Writing::open(rows, host)?;
    let mut committed = Committed::default();
    // Each subagent's row, opened at its first part, in the order the
    // parts first named them.
    let mut subagents: Vec<Writing> = Vec::new();
    for (offset, step) in frames {
        host.file(
            rows,
            Part {
                items: &step.items,
                appends: &step.appends,
                snapshot: step.snapshot.as_ref(),
                turns: &step.turns,
            },
            clock,
        )?;
        // A turn that ran no model, such as a local command's, ends with no
        // report; one its process's end cut short says so instead.
        for turn in step.turns.iter().filter(|turn| turn.ended_at_ms.is_some()) {
            let reported = step.report.as_ref().is_some_and(|of| of.turn_id == turn.id);
            if (reported || turn.outcome() == wire::TurnOutcome::Exited) && lights(&host.row, turn)
            {
                host.row.unseen_turn = turn.id;
                host.row.unseen_failed = turn.outcome() != wire::TurnOutcome::Completed;
            }
        }
        if let (Some(report), Some(parent)) = (&step.report, host.row.parent.clone()) {
            let (text, outcome) = host.report_of(rows, report)?;
            let row = &host.row;
            // For the parent incarnation the child last heard from, as its
            // row says in this transaction.
            let parent_incarnation = row.parent_incarnation;
            rows.put_delivery(&Delivery {
                child_id: agent.agent.clone(),
                incarnation: row.incarnation,
                turn_id: report.turn_id,
                parent,
                parent_incarnation,
                end: wire::child_report::End::TurnEnded(wire::TurnEnded {
                    text,
                    outcome,
                    last: report.last,
                }),
            })?;
        }
        let row = &mut host.row;
        // The last turn's report is the incarnation's last. A step that ends
        // one turn may start the next; the snapshot says where the step
        // leaves the agent.
        if step.report.as_ref().is_some_and(|report| report.last) {
            row.owes_report = false;
        }
        // Why the incarnation ended goes onto the row with the step that
        // says so: a daemon that stops before it marks the agent exited
        // leaves the cause where the next one finds it.
        if let Some(end) = &step.incarnation_end {
            row.set_exit(end);
        }
        if let Some(snapshot) = &step.snapshot
            && matches!(
                snapshot.phase(),
                wire::Phase::Working | wire::Phase::NeedsYou
            )
        {
            row.owes_report = true;
        }
        row.ingest_cursor = *offset;
        if let Some(usage) = &step.usage {
            crate::usage::file(rows, row, usage)?;
            committed.usage = true;
        }
        for part in &step.agents {
            let at = match subagents
                .iter()
                .position(|sub| sub.row.agent.agent == part.agent_id)
            {
                Some(at) => at,
                None => match subagent_row(rows, agent, &part.agent_id)? {
                    Some(row) => {
                        subagents.push(Writing::open(rows, row)?);
                        subagents.len() - 1
                    }
                    None => {
                        committed.skipped.push(part.agent_id.clone());
                        continue;
                    }
                },
            };
            let sub = &mut subagents[at];
            // A subagent has no process of its own: its starts and ends are
            // its lifecycle, written in this transaction with the host's
            // cursor, so a daemon stopping after the commit cannot leave a
            // row the next one will not read the step that moved it again.
            //
            // A start on a row that has ended is its parent's model
            // continuing it: live and open again, the cause of its last end
            // no longer holding.
            if part.start.is_some() && !sub.live() {
                sub.row.lifecycle = wire::Lifecycle::Live as i32;
                sub.row.clear_exit();
                if sub.row.is_closed() {
                    sub.row.filing = wire::Filing::Open as i32;
                    sub.row.filed_at_ms = clock.now_ms;
                }
                committed
                    .changes
                    .push(SubagentChange::Continued(sub.row.agent.clone()));
            }
            // A part that carries its own end is the provider closing the
            // subagent's steps, as a resumed host does of one its killed
            // process left, whose row that process's exit already ended.
            if !sub.live()
                && part.end.is_none()
                && !(part.items.is_empty() && part.appends.is_empty())
            {
                committed.after_end.push(sub.row.agent.clone());
            }
            sub.file(
                rows,
                Part {
                    items: &part.items,
                    appends: &part.appends,
                    snapshot: part.snapshot.as_ref(),
                    turns: &part.turns,
                },
                clock,
            )?;
            // A subagent's answer goes back through its parent's provider,
            // so it owes nobody a report, whatever its phase.
            sub.row.owes_report = false;
            // An end files one that did its work closed, as its parent
            // closing it would. An end for a row already ended is the
            // provider saying so again, as a resumed Claude does of a
            // subagent the previous process left: nothing changes.
            if let Some(end) = &part.end
                && sub.live()
            {
                sub.row.lifecycle = wire::Lifecycle::Exited as i32;
                sub.row.set_exit(end);
                if end.cause == wire::ExitCause::Finished as i32 && !sub.row.is_closed() {
                    sub.row.filing = wire::Filing::Closed as i32;
                    sub.row.filed_at_ms = clock.now_ms;
                }
                committed
                    .changes
                    .push(SubagentChange::Ended(sub.row.agent.clone(), end.clone()));
            }
        }
    }
    host.flush_append(rows)?;
    host.place_turns(rows)?;
    committed.cursor = host.row.ingest_cursor;
    rows.upsert_agent(&host.row, AgentUpdate::Committed)?;
    if listing(&host.row) != host.listed {
        committed.listed.push(host.row.agent.clone());
    }
    committed.records = host.records;
    committed.turn_violations = host.violations;
    for mut sub in subagents {
        sub.flush_append(rows)?;
        sub.place_turns(rows)?;
        rows.upsert_agent(&sub.row, AgentUpdate::SubagentCommitted)?;
        if listing(&sub.row) != sub.listed {
            committed.listed.push(sub.row.agent.clone());
        }
        committed.turn_violations.extend(sub.violations);
        committed.subagents.push((sub.row.agent, sub.records));
    }
    Ok(committed)
}

fn absorb(rows: &Rows<'_>, agent: &AgentKey, what: Absorb) -> Result<Absorbed, StoreError> {
    let mut row = rows.agent(agent)?.ok_or(StoreError::UnknownAgent)?;
    let mut absorbed = Absorbed {
        stored: Vec::new(),
        joined: true,
        listed: false,
    };
    let listed = listing(&row);
    // Where the person's messages are: what the origin said just now, and
    // each one that came with the records.
    let mut told: Option<Option<Vec<u64>>> = None;
    let sent = RefCell::new(Vec::new());
    let mut oldest_kept = 0;
    let absorb_item = |item: &Item| {
        if item.from_person {
            sent.borrow_mut().push(item.order);
        }
        rows.absorb_item(agent, item)
    };
    let absorb_turn = |turn: &Turn| rows.absorb_turn(agent, turn);
    let keep_shown = |shown: &[Item]| -> Result<(), StoreError> {
        for item in shown {
            absorb_item(item)?;
        }
        Ok(())
    };
    // What a copy holds of a finished turn is in its final state, so it is
    // whole exactly when it holds every item. A stream carries each item
    // revised since the copy last heard, which keeps that; a turn's entry
    // carries only the items it draws folded. A turn that ended where the
    // copy did not hear it end keeps those alone: any other item of it the
    // copy heard while it ran may have changed since.
    let absorb_entry = |TurnEntry { turn, shown }: TurnEntry| -> Result<Option<Turn>, StoreError> {
        let heard_end = rows
            .turn(agent, turn.id)?
            .is_some_and(|held| held.ended_at_ms.is_some());
        if turn.ended_at_ms.is_some() && !heard_end {
            let brought: Vec<&str> = shown.iter().map(|item| item.key.as_str()).collect();
            rows.keep_of_turn(agent, turn.id, &brought)?;
        }
        keep_shown(&shown)?;
        Ok(absorb_turn(&turn)?.then_some(turn))
    };
    match what {
        Absorb::Delta {
            events,
            mut shown,
            live,
        } => {
            let mut pending: Option<PendingAppend> = None;
            let flush = |pending: &mut Option<PendingAppend>| -> Result<(), StoreError> {
                if let Some(p) = pending.take() {
                    rows.extend_at(agent, &p.key, p.position, &p.text, p.revision)?;
                }
                Ok(())
            };
            for event in events {
                let record = match event {
                    Record::Item(item) => {
                        flush(&mut pending)?;
                        absorb_item(&item)?.then_some(Record::Item(item))
                    }
                    Record::Append(append) => {
                        if let Some(p) = pending.as_mut() {
                            if p.key == append.key {
                                if append.base_revision == p.revision {
                                    p.text.push_str(&append.text);
                                    p.revision = append.revision;
                                    Some(Record::Append(append))
                                } else {
                                    None
                                }
                            } else {
                                flush(&mut pending)?;
                                match rows.item_meta(agent, &append.key)? {
                                    Some((position, held, turn))
                                        if held == append.base_revision =>
                                    {
                                        pending = Some(PendingAppend {
                                            key: append.key.clone(),
                                            position,
                                            turn,
                                            revision: append.revision,
                                            text: append.text.clone(),
                                        });
                                        Some(Record::Append(append))
                                    }
                                    _ => None,
                                }
                            }
                        } else {
                            match rows.item_meta(agent, &append.key)? {
                                Some((position, held, turn)) if held == append.base_revision => {
                                    pending = Some(PendingAppend {
                                        key: append.key.clone(),
                                        position,
                                        turn,
                                        revision: append.revision,
                                        text: append.text.clone(),
                                    });
                                    Some(Record::Append(append))
                                }
                                _ => None,
                            }
                        }
                    }
                    Record::Snapshot(snapshot) => {
                        (snapshot.revision > held_snapshot(&row)).then(|| {
                            copy_envelope(&mut row, &snapshot);
                            Record::Snapshot(snapshot)
                        })
                    }
                    Record::Turn(turn) => {
                        flush(&mut pending)?;
                        // Its shown items just before it, so its whole is
                        // judged with them; never ahead of an item's own
                        // record, which a reader must still be told of.
                        let (its, rest) = shown.into_iter().partition(|item| item.turn == turn.id);
                        shown = rest;
                        keep_shown(&its)?;
                        absorb_turn(&turn)?.then_some(Record::Turn(turn))
                    }
                };
                if let Some(record) = record {
                    if live {
                        row.source_cursor = row.source_cursor.max(record.revision());
                    }
                    absorbed.stored.push(record);
                }
            }
            flush(&mut pending)?;
            keep_shown(&shown)?;
        }
        Absorb::Outline { entries, marks } => {
            told = marks.map(Some);
            for entry in entries {
                match entry {
                    Entry::Item(item) => {
                        if absorb_item(&item)? {
                            absorbed.stored.push(Record::Item(item));
                        }
                    }
                    Entry::Turn(entry) => {
                        absorbed
                            .stored
                            .extend(absorb_entry(entry)?.map(Record::Turn));
                    }
                }
            }
        }
        Absorb::Reset {
            tail,
            turns,
            snapshot,
            generation,
            marks,
        } => {
            told = Some(marks);
            let fresh = generation != row.source_generation;
            if fresh {
                rows.remove_items(agent)?;
                rows.remove_turns(agent)?;
                row.source_cursor = 0;
                row.source_generation = generation;
            } else {
                // The tail replaces what the copy heard of a turn still
                // running: below the tail it may have changed since, and a
                // turn that ends after must not count it as final. Its
                // record goes with its items: the tail says again the one
                // turn that runs now, and a record of another, left with
                // no end and no items, is one no sweep would ever remove.
                rows.remove_unfinished_items(agent)?;
                rows.remove_unfinished_turns(agent)?;
            }
            let oldest = tail
                .iter()
                .map(|item| item.order)
                .chain(turns.iter().map(|entry| entry.turn.first_order))
                .filter(|order| *order != 0)
                .min();
            let floor = match oldest {
                Some(order) => order,
                None => rows.max_position(agent)?.map_or(0, |position| position + 1),
            };
            for item in tail {
                if absorb_item(&item)? {
                    absorbed.stored.push(Record::Item(item));
                }
            }
            for entry in turns {
                absorbed
                    .stored
                    .extend(absorb_entry(entry)?.map(Record::Turn));
            }
            row.complete_from_order = Some(floor);
            row.exhausted = false;
            // Under a new generation the envelope is the origin's whatever
            // its revision: a snapshot numbered 0 is still the one it holds.
            if fresh || snapshot.revision > held_snapshot(&row) {
                copy_envelope(&mut row, &snapshot);
                absorbed.stored.push(Record::Snapshot(snapshot));
            }
        }
        Absorb::Entries {
            before_order,
            entries,
            exhausted,
        } => {
            // Wholly below the cursor, which meets the block at its floor.
            let below = |entry: &Entry| {
                let last = match entry {
                    Entry::Item(item) => item.order,
                    // An unfinished turn says only where it begins.
                    Entry::Turn(entry) if entry.turn.ended_at_ms.is_none() => {
                        entry.turn.first_order
                    }
                    Entry::Turn(entry) => entry.turn.last_order,
                };
                entry.order() != 0 && last < before_order
            };
            let meets = row.complete_from_order == Some(before_order);
            if !meets || !entries.iter().all(below) {
                absorbed.joined = false;
                return Ok(absorbed);
            }
            if let Some(lowest) = entries.iter().map(Entry::order).min() {
                row.complete_from_order = Some(lowest);
            }
            for entry in entries {
                match entry {
                    Entry::Item(item) => {
                        if absorb_item(&item)? {
                            absorbed.stored.push(Record::Item(item));
                        }
                    }
                    Entry::Turn(entry) => {
                        absorbed
                            .stored
                            .extend(absorb_entry(entry)?.map(Record::Turn));
                    }
                }
            }
            row.exhausted = exhausted;
            // Nothing is left below: what stood there was trimmed since the
            // origin last said where the messages are.
            if exhausted {
                oldest_kept = row.complete_from_order.unwrap_or(0);
            }
        }
        // Fetched pages are the turn's items in their final state; once
        // every item is held the turn is whole.
        Absorb::TurnItems { items } => {
            for item in items {
                if absorb_item(&item)? {
                    absorbed.stored.push(Record::Item(item));
                }
            }
        }
        Absorb::CaughtUp(revision) => {
            row.source_cursor = revision;
        }
    }
    let sent = sent.into_inner();
    if told.is_some() || !sent.is_empty() || oldest_kept > 0 {
        let held = rows.marks(agent, 0)?;
        let mut marks = told.unwrap_or_else(|| held.clone());
        if let Some(orders) = &mut marks {
            for order in sent {
                if let Err(at) = orders.binary_search(&order) {
                    orders.insert(at, order);
                }
            }
            orders.retain(|order| *order >= oldest_kept);
        }
        if marks != held {
            rows.put_marks(agent, marks)?;
        }
    }
    absorbed.listed = listing(&row) != listed;
    rows.upsert_agent(&row, AgentUpdate::Absorbed)?;
    Ok(absorbed)
}

#[cfg(test)]
mod tests {

    use super::*;

    const FIRST: &str = "CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT NOT NULL) STRICT;
                         INSERT INTO notes (body) VALUES ('made by the first');";
    const SECOND: &str = "ALTER TABLE notes ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;
                          CREATE TABLE tags (name TEXT PRIMARY KEY) STRICT;
                          UPDATE notes SET pinned = 1;";

    fn stamp(conn: &Connection) -> u32 {
        conn.pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap()
    }

    fn notes(conn: &Connection) -> i64 {
        conn.query_row("SELECT count(*) FROM notes", [], |row| row.get(0))
            .unwrap()
    }

    /// The case every schema change after a release is: a store an earlier
    /// build made is opened by a build that knows one migration more.
    #[test]
    fn a_store_an_earlier_build_made_is_given_the_migrations_it_lacks() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn, "store", &[FIRST]).unwrap();
        assert_eq!(stamp(&conn), 1);
        conn.execute("INSERT INTO notes (body) VALUES ('the person''s')", [])
            .unwrap();

        migrate(&mut conn, "store", &[FIRST, SECOND]).unwrap();

        assert_eq!(stamp(&conn), 2);
        assert_eq!(notes(&conn), 2, "the first migration did not run again");
        let pinned: i64 = conn
            .query_row("SELECT sum(pinned) FROM notes", [], |row| row.get(0))
            .unwrap();
        assert_eq!(pinned, 2, "the migration filled the column it added");
        conn.execute("INSERT INTO tags (name) VALUES ('new')", [])
            .unwrap();
    }

    /// Items stored before they said who sent them: a prompt and a steer
    /// were a person's, unless the body says who else's, or the agent was
    /// another agent's and this is the prompt it was started with.
    #[test]
    fn items_stored_before_the_flag_are_judged_by_what_was_kept() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn, "store", &MIGRATIONS[..5]).unwrap();
        let agents = [
            ("mine", "NULL", "NULL"),
            ("child", "x'01'", "NULL"),
            ("started", "NULL", "x'01'"),
        ];
        for (agent, parent, started_by) in agents {
            conn.execute_batch(&format!(
                "INSERT INTO agents (origin_host, agent_id, kind, provider, name, folder, parent_id, started_by_id, \
                 lifecycle, status, created_at_ms, incarnation) VALUES (x'00', CAST('{agent}' AS BLOB), 1, 'claude', \
                 '{agent}', '/src', {parent}, {started_by}, 1, x'', 0, 1)"
            ))
            .unwrap();
            // What each provider wrote for: a prompt, Claude's and the
            // others' steer, the continuation after a restart, a message
            // from another agent and from a person, and a prompt amux sent
            // no input for.
            let [theirs, persons] = [
                wire::sender::Value::Agent(wire::AgentSender::default()),
                wire::sender::Value::Person(wire::Person::default()),
            ]
            .map(|from| wire::AgentMessage {
                kind: wire::EnvelopeKind::Message as i32,
                from: Some(wire::Sender { value: Some(from) }),
                ..Default::default()
            });
            let claude = |message: &wire::AgentMessage| wire::ClaudeItem {
                kind: Some(wire::claude_item::Kind::AgentMessage(message.clone())),
            };
            let codex = wire::CodexItem {
                kind: Some(wire::codex_item::Kind::AgentMessage(persons.clone())),
            };
            let acp = wire::AcpItem {
                kind: Some(wire::acp_item::Kind::AgentMessage(persons.clone())),
            };
            let hex = |body: Vec<u8>| -> String {
                let digits: String = body.iter().map(|byte| format!("{byte:02x}")).collect();
                format!("x'{digits}'")
            };
            let message = hex(claude(&theirs).encode_to_vec());
            let sent = [
                hex(claude(&persons).encode_to_vec()),
                hex(codex.encode_to_vec()),
                hex(acp.encode_to_vec()),
            ];
            let rows = [
                ("first", 1, "x'01'", "x'0a00'"),
                ("steer", 1, "x'02'", "x'5a00'"),
                ("codex", 2, "x'03'", "x'2a00'"),
                ("continued", 1, "x'04'", "x'0a020a00'"),
                ("message", 1, "x'05'", &message),
                ("history", 1, "NULL", "x'0a00'"),
                ("later", 3, "x'06'", "x'0a00'"),
                ("sent1", 1, "x'07'", &sent[0]),
                ("sent2", 2, "x'08'", &sent[1]),
                ("sent3", 3, "x'09'", &sent[2]),
            ];
            for (at, (key, kind, input, body)) in rows.iter().enumerate() {
                conn.execute_batch(&format!(
                    "INSERT INTO items (origin_host, agent_id, key, position, revision, at_ms, input_id, text, \
                     kind, body, turn) VALUES (x'00', CAST('{agent}' AS BLOB), '{key}', {at}, {at}, 0, {input}, '', \
                     {kind}, {body}, 0)"
                ))
                .unwrap();
            }
        }

        migrate(&mut conn, "store", MIGRATIONS).unwrap();

        let sent = |agent: &str| -> Vec<String> {
            conn.prepare(
                "SELECT key FROM items WHERE agent_id = CAST(?1 AS BLOB) AND from_person = 1 ORDER BY position",
            )
            .unwrap()
            .query_map([agent], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
        };
        let after = ["steer", "codex", "later", "sent1", "sent2", "sent3"];
        assert_eq!(sent("mine"), [&["first"], &after[..]].concat());
        assert_eq!(sent("child"), after);
        assert_eq!(sent("started"), after);
    }

    #[test]
    fn a_fresh_store_is_given_every_migration() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn, "store", &[FIRST, SECOND]).unwrap();
        assert_eq!(stamp(&conn), 2);
        assert_eq!(notes(&conn), 1);
        conn.execute("INSERT INTO tags (name) VALUES ('new')", [])
            .unwrap();
    }

    #[test]
    fn a_store_that_is_up_to_date_is_left_alone() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn, "store", &[FIRST, SECOND]).unwrap();
        migrate(&mut conn, "store", &[FIRST, SECOND]).unwrap();
        assert_eq!(stamp(&conn), 2);
        assert_eq!(notes(&conn), 1);
    }

    /// A rollback: the previous release opens a store the release after it
    /// migrated. It runs nothing and leaves the stamp, so the newer build
    /// does not run its migration a second time when it returns.
    #[test]
    fn a_store_a_later_build_migrated_is_opened_as_it_is() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn, "store", &[FIRST, SECOND]).unwrap();

        migrate(&mut conn, "store", &[FIRST]).unwrap();
        assert_eq!(stamp(&conn), 2, "the stamp is the newer build's");
        // What the earlier build writes: it names its own columns.
        conn.execute("INSERT INTO notes (body) VALUES ('after the rollback')", [])
            .unwrap();

        migrate(&mut conn, "store", &[FIRST, SECOND]).unwrap();
        assert_eq!(notes(&conn), 2);
        let unpinned: i64 = conn
            .query_row("SELECT count(*) FROM notes WHERE pinned = 0", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(
            unpinned, 1,
            "a row written during the rollback holds the column's default"
        );
    }

    #[test]
    fn a_migration_that_fails_is_named_and_leaves_the_store_as_it_was() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn, "store", &[FIRST]).unwrap();
        let broken = "CREATE TABLE tags (name TEXT PRIMARY KEY) STRICT;
                      ALTER TABLE missing ADD COLUMN x TEXT;";

        let error = migrate(&mut conn, "the/store", &[FIRST, SECOND, broken]).unwrap_err();

        assert!(
            matches!(error, OpenError::Migration { migration: 3, .. }),
            "{error:?}"
        );
        assert!(error.to_string().contains("the/store"), "{error}");
        assert_eq!(stamp(&conn), 1, "the second migration was undone with it");
        let tables: i64 = conn
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE name = 'tags'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(tables, 0);
    }

    const OWN_HOST: &[u8] = b"own-host";
    const PEER_HOST: &[u8] = b"peer-host";

    /// Each pool's running total, which must be what a full count says.
    fn pools(store: &Sqlite) -> (u64, u64) {
        let held = |own| store.read(|rows| rows.pool_bytes(own)).unwrap();
        let counted = |own| store.read(|rows| rows.pool_bytes_counted(own)).unwrap();
        assert_eq!(
            held(true),
            counted(true),
            "the own pool's total is its count"
        );
        assert_eq!(
            held(false),
            counted(false),
            "the replica pool's total is its count"
        );
        (held(true), held(false))
    }

    fn item(key: &str, text: usize, body: usize) -> Item {
        Item {
            key: key.into(),
            text: "x".repeat(text),
            body: vec![7; body],
            kind: wire::Kind::Codex as i32,
            ..Item::default()
        }
    }

    fn step(items: Vec<Item>, appends: Vec<crate::Append>) -> Step {
        Step {
            items,
            appends,
            ..Step::default()
        }
    }

    const CLOCK: CommitClock = CommitClock {
        now_ms: 0,
        notify_delay_ms: 0,
    };

    /// The pools' totals follow every kind of write to `items`, own and
    /// replica, a write that rolls back included, and a store opened again
    /// counts them afresh.
    #[test]
    fn the_pools_totals_follow_every_write_and_are_counted_again_at_open() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.sqlite");
        let mut store = Sqlite::open(&path, OWN_HOST).unwrap();
        assert_eq!(pools(&store), (0, 0), "a fresh store holds nothing");

        let a = AgentKey::new(OWN_HOST, b"a".as_slice());
        let b = AgentKey::new(OWN_HOST, b"b".as_slice());
        for agent in [&a, &b] {
            store
                .put_agent(&AgentRow::new(agent.clone(), wire::Kind::Codex, "/src"))
                .unwrap();
        }
        // New keys: the upsert inserts.
        let fresh = (0..6)
            .map(|n| item(&format!("{n:02}"), 100 * (n + 1), 50))
            .collect();
        store
            .commit(&a, &[(1, step(fresh, vec![]))], CLOCK)
            .unwrap();
        let fresh = (0..30).map(|n| item(&format!("{n:02}"), 500, 10)).collect();
        store
            .commit(&b, &[(1, step(fresh, vec![]))], CLOCK)
            .unwrap();
        let (own, replica) = pools(&store);
        assert!(own > 0);
        assert_eq!(replica, 0);

        // Held keys rewritten larger and smaller, with an input id and
        // attachments: the upsert updates. Then text appended to one.
        let mut larger = item("00", 4000, 900);
        larger.input_id = b"input".to_vec();
        larger.attachments = vec![wire::Attachment::default()];
        let rewritten = vec![larger, item("01", 1, 0)];
        store
            .commit(&a, &[(2, step(rewritten, vec![]))], CLOCK)
            .unwrap();
        let grown = pools(&store).0;
        assert_ne!(grown, own, "the rewrites moved the total");
        let append = crate::Append {
            key: "02".into(),
            text: "y".repeat(777),
            ..crate::Append::default()
        };
        store
            .commit(&a, &[(3, step(vec![], vec![append]))], CLOCK)
            .unwrap();
        assert_eq!(pools(&store).0, grown + 777, "the append's bytes count");
        // A turn's row counts too, opened and then rewritten whole at its end.
        let turn = |ended: bool| Turn {
            id: 1,
            ended_at_ms: ended.then_some(5),
            answer: if ended { vec!["02".into()] } else { Vec::new() },
            body: if ended { vec![9; 40] } else { Vec::new() },
            ..Turn::default()
        };
        for (offset, ended) in [(4, false), (5, true)] {
            let turns = Step {
                turns: vec![turn(ended)],
                ..Step::default()
            };
            store.commit(&a, &[(offset, turns)], CLOCK).unwrap();
        }
        assert!(pools(&store).0 > grown + 777, "the turn's row counts");

        // Replica rows: a reset's tail, then live records, one too old to
        // be written, one newer and smaller.
        let r = AgentKey::new(PEER_HOST, b"r".as_slice());
        store
            .put_agent(&AgentRow::new(r.clone(), wire::Kind::Codex, "/src"))
            .unwrap();
        let tail = (1..=8)
            .map(|order| Item {
                order,
                revision: order,
                ..item(&format!("{order:02}"), 300, 20)
            })
            .collect();
        let snapshot = Snapshot {
            revision: 9,
            ..Snapshot::default()
        };
        store
            .absorb(
                &r,
                crate::Absorb::Reset {
                    tail,
                    turns: Vec::new(),
                    snapshot,
                    generation: 1,
                    marks: None,
                },
            )
            .unwrap();
        let (_, replica) = pools(&store);
        assert!(replica > 0);
        let events = vec![
            crate::Record::Item(Item {
                order: 1,
                revision: 1,
                ..item("01", 9000, 0)
            }),
            crate::Record::Item(Item {
                order: 2,
                revision: 10,
                ..item("02", 5, 0)
            }),
            crate::Record::Item(Item {
                order: 9,
                revision: 11,
                ..item("09", 40, 40)
            }),
        ];
        store
            .absorb(
                &r,
                crate::Absorb::Delta {
                    events,
                    shown: Vec::new(),
                    live: true,
                },
            )
            .unwrap();
        let (_, absorbed) = pools(&store);
        assert_ne!(absorbed, replica);

        // A commit that fails after it rewrote a held row: the whole
        // transaction rolls back, and the total with it.
        let before = pools(&store);
        store
            .connection()
            .execute_batch(
                "CREATE TEMP TRIGGER refuse BEFORE INSERT ON items WHEN NEW.key = 'refused' \
                 BEGIN SELECT RAISE(ABORT, 'refused'); END;",
            )
            .unwrap();
        let failing = step(vec![item("03", 6000, 600), item("refused", 1, 1)], vec![]);
        assert!(store.commit(&a, &[(6, failing)], CLOCK).is_err());
        store
            .connection()
            .execute_batch("DROP TRIGGER temp.refuse")
            .unwrap();
        assert_eq!(
            pools(&store),
            before,
            "the failed commit left no bytes behind"
        );

        // Trimming deletes: own rows past their budget, the largest agent
        // trimmed a chunk at a time, and replica rows trimmed to their tail.
        let sweep = store.sweep_own(own / 2, 2000, 4).unwrap();
        assert!(
            sweep
                .steps
                .iter()
                .any(|step| matches!(step, crate::SweepStep::Trimmed { .. })),
            "{sweep:?}"
        );
        assert_eq!(pools(&store).0, sweep.pool_after);
        let sourced = HashSet::from([r.clone()]);
        let sweep = store
            .sweep_replicas(1, 2, &sourced, &HashMap::new())
            .unwrap();
        assert!(!sweep.steps.is_empty(), "{sweep:?}");
        assert_eq!(pools(&store).1, sweep.pool_after);
        // And an unsourced replica evicted whole.
        let sweep = store
            .sweep_replicas(0, 2, &HashSet::new(), &HashMap::new())
            .unwrap();
        assert_eq!(sweep.removed, vec![r.clone()]);
        assert_eq!(pools(&store).1, 0);

        // An agent deleted with its rows.
        store.delete_agent(&b).unwrap();
        let (own, _) = pools(&store);
        assert!(own > 0, "a's rows are still counted");

        // A store opened again counts its totals afresh, by the host it is
        // opened for.
        let more = (1..=3)
            .map(|order| Item {
                order,
                revision: order,
                ..item(&format!("{order:02}"), 70, 7)
            })
            .collect();
        store
            .absorb(
                &r,
                crate::Absorb::Reset {
                    tail: more,
                    turns: Vec::new(),
                    snapshot: Snapshot {
                        revision: 20,
                        ..Snapshot::default()
                    },
                    generation: 1,
                    marks: None,
                },
            )
            .unwrap();
        let held = pools(&store);
        drop(store);
        let store = Sqlite::open(&path, OWN_HOST).unwrap();
        assert_eq!(pools(&store), held);
        drop(store);
        let store = Sqlite::open(&path, Vec::new()).unwrap();
        assert_eq!(
            pools(&store),
            (0, held.0 + held.1),
            "every row is a replica's"
        );
    }

    /// An explored store that loads a dump takes the dump's host as its
    /// own, and its pools split by that host.
    #[cfg(feature = "explore")]
    #[test]
    fn a_loaded_dump_splits_the_pools_by_its_host() {
        let mut origin = Sqlite::open_in_memory(OWN_HOST).unwrap();
        let a = AgentKey::new(OWN_HOST, b"a".as_slice());
        origin
            .put_agent(&AgentRow::new(a.clone(), wire::Kind::Codex, "/src"))
            .unwrap();
        let items = (0..4).map(|n| item(&format!("{n:02}"), 300, 30)).collect();
        origin
            .commit(&a, &[(1, step(items, vec![]))], CLOCK)
            .unwrap();
        let held = pools(&origin);
        assert!(held.0 > 0);

        let mut other = Sqlite::open_in_memory(PEER_HOST).unwrap();
        let p = AgentKey::new(PEER_HOST, b"p".as_slice());
        other
            .put_agent(&AgentRow::new(p.clone(), wire::Kind::Codex, "/src"))
            .unwrap();
        let items = (0..9).map(|n| item(&format!("{n:02}"), 50, 5)).collect();
        other
            .commit(&p, &[(1, step(items, vec![]))], CLOCK)
            .unwrap();
        assert!(pools(&other).0 > 0);

        other.load(&origin.dump().unwrap()).unwrap();
        assert_eq!(pools(&other), held);

        // Reloading a dump that contains items for the same host whose old
        // turns are still in `other` must not corrupt `item_pools` totals.
        let with_turn = Step {
            turns: vec![Turn {
                id: 1,
                ended_at_ms: Some(10),
                body: vec![9; 200],
                ..Turn::default()
            }],
            ..Step::default()
        };
        other.commit(&a, &[(2, with_turn)], CLOCK).unwrap();
        assert!(pools(&other).0 > held.0);
        other.load(&origin.dump().unwrap()).unwrap();
        assert_eq!(pools(&other), held);
    }
}

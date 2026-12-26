//! The store's SQL, inside one transaction.
//!
//! A commit's writes—its items, its appends, and its agent row with the
//! cursor—must stay `INSERT ... ON CONFLICT DO UPDATE`, never a bare
//! `UPDATE`: the daemon's crash-injection tests fail a commit with a
//! `BEFORE INSERT` trigger on `items` or `agents`, which a bare `UPDATE`
//! would slip past. Non-commit single-column mutations (`set_descendants`,
//! `set_unseen_turn`, `mark_seen`, `set_experimental`, `set_phase`, `end_open_turn`,
//! `rewind_cursor`, power-loss recovery, and `experiments::settle`) use
//! targeted `UPDATE` statements directly so they neither decode nor
//! re-encode unrelated protobuf columns.

use std::collections::BTreeMap;

use prost::Message as _;
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::{
    AgentKey, AgentRow, Delivery, Introduction, Item, KnownDevice, Notification, RecentDirectories,
    Snapshot, StoreError, TidiedWorktree, TrustedHost, Turn, WorktreeOffer, decode_attachments,
    decode_keys, encode_attachments, encode_keys,
};

macro_rules! agent_columns {
    () => {
        "origin_host, agent_id, kind, provider, name, folder, parent_host, \
         parent_id, lifecycle, exit_cause, exit_detail, status, title, snapshot, ingest_cursor, \
         next_revision, source_cursor, source_generation, complete_from_order, exhausted, owes_report, \
         created_at_ms, incarnation, descendants, filing, filed_at_ms, name_given, native, experimental, \
         parent_incarnation, exit_code, exit_signal, started_by_host, started_by_id, unseen_turn, unseen_failed, \
         review"
    };
}

macro_rules! item_columns {
    () => {
        "key, position, revision, at_ms, input_id, text, kind, attachments, body, turn, \
         from_person"
    };
}

macro_rules! turn_columns {
    () => {
        "turn, revision, first_position, last_position, started_at_ms, \
         ended_at_ms, outcome, opened_by, steers, answer, body, exit_cause, exit_detail, exit_code, \
         exit_signal, presented"
    };
}

/// Whether a row of `turns` is held with every item: as many items stamped
/// with it as its orders span, or it has none. Items of a turn are
/// contiguous by order, so the count says it. An unfinished turn with
/// items, whose row says no last order, is not: more may come.
macro_rules! whole_expr {
    () => {
        "(first_position IS NULL OR (last_position IS NOT NULL AND (SELECT COUNT(*) FROM items i \
          WHERE i.origin_host = turns.origin_host AND i.agent_id = turns.agent_id \
          AND i.turn = turns.turn) = last_position - first_position + 1))"
    };
}

/// What one held item row costs against a retention budget: the byte lengths
/// (not character counts) of its variable fields, 4 bytes for its kind and
/// a fixed 48 for the other integers and the index entries beside them.
/// Matches the `item_pools_*` triggers in [`crate::schema`].
macro_rules! item_bytes_expr {
    () => {
        "(length(CAST(key AS BLOB)) + length(CAST(text AS BLOB)) \
          + length(body) + IFNULL(length(attachments), 0) \
          + IFNULL(length(input_id), 0) + 4 + 48)"
    };
}

/// What one held turn row costs against a retention budget: its key lists and
/// body, and a fixed 48 for its integers and index entries.
/// Matches the `turn_pools_*` triggers in [`crate::schema`].
macro_rules! turn_bytes_expr {
    () => {
        "(IFNULL(length(opened_by), 0) + IFNULL(length(steers), 0) \
          + IFNULL(length(answer), 0) + IFNULL(length(body), 0) + 48)"
    };
}

/// A turn as retention weighs it.
pub(crate) struct WeighedTurn {
    pub(crate) id: u64,
    /// Its first item's order, zero with none.
    pub(crate) first: u64,
    /// Its last item's order, zero with none.
    pub(crate) last: u64,
    pub(crate) ended: bool,
    /// Held with every item: as many stamped with it as its orders span.
    pub(crate) whole: bool,
    /// Its row's [`turn_bytes_expr!`].
    pub(crate) bytes: u64,
}

macro_rules! registry_set {
    () => {
        "kind = excluded.kind, name = excluded.name, folder = excluded.folder, \
         parent_host = excluded.parent_host, parent_id = excluded.parent_id, \
         started_by_host = excluded.started_by_host, started_by_id = excluded.started_by_id, \
         lifecycle = excluded.lifecycle, exit_cause = excluded.exit_cause, \
         exit_detail = excluded.exit_detail, exit_code = excluded.exit_code, \
         exit_signal = excluded.exit_signal, created_at_ms = excluded.created_at_ms, \
         incarnation = excluded.incarnation, filing = excluded.filing, \
         filed_at_ms = excluded.filed_at_ms, title = excluded.title, \
         name_given = excluded.name_given, native = excluded.native, \
         provider = excluded.provider"
    };
}

macro_rules! agent_upsert_sql {
    ($update:expr) => {
        concat!(
            "INSERT INTO agents (",
            agent_columns!(),
            ") VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, \
             ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, \
             ?25, ?26, ?27, ?28, ?29, ?30, ?31, ?32, ?33, ?34, ?35, ?36, ?37) \
             ON CONFLICT (origin_host, agent_id) DO UPDATE SET ",
            $update
        )
    };
}

/// Which column set [`Rows::upsert_agent`] writes on conflict, each compiled
/// to a `&'static str` SQL statement for zero-allocation `prepare_cached` lookup.
#[derive(Clone, Copy)]
pub(crate) enum AgentUpdate {
    /// Own row registry write: takes registry columns, resets phase to
    /// starting (`?38`) and `owes_report = 1` when `incarnation` rises, and
    /// only ever raises `parent_incarnation`.
    RegistryOwn,
    /// Replica row registry/inventory write: takes registry columns, origin's
    /// `parent_incarnation`, `status`, `descendants`, `experimental` and
    /// `review`.
    RegistryReplica,
    /// Own host agent commit: envelope, exit cause, cursors, `owes_report`.
    Committed,
    /// Own provider subagent commit: `Committed` plus `lifecycle`/`filing`.
    SubagentCommitted,
    /// Replica absorb: envelope and block cursors.
    Absorbed,
    /// Retention trim: block floor and exhausted flag.
    Block,
    /// Retention evict: empty block and cleared source cursor/generation.
    Evicted,
}

impl AgentUpdate {
    const fn sql(self) -> &'static str {
        match self {
            Self::RegistryOwn => agent_upsert_sql!(concat!(
                registry_set!(),
                ", status = CASE WHEN excluded.incarnation > agents.incarnation \
                   THEN ?38 ELSE agents.status END, \
                 owes_report = CASE WHEN excluded.incarnation > agents.incarnation \
                   THEN 1 ELSE agents.owes_report END, \
                 parent_incarnation = MAX(agents.parent_incarnation, excluded.parent_incarnation)"
            )),
            Self::RegistryReplica => agent_upsert_sql!(concat!(
                registry_set!(),
                ", parent_incarnation = excluded.parent_incarnation, \
                 status = excluded.status, descendants = excluded.descendants, \
                 experimental = excluded.experimental, unseen_turn = excluded.unseen_turn, \
                 unseen_failed = excluded.unseen_failed, review = excluded.review"
            )),
            Self::Committed => agent_upsert_sql!(
                "exit_cause = excluded.exit_cause, exit_detail = excluded.exit_detail, \
                 exit_code = excluded.exit_code, exit_signal = excluded.exit_signal, \
                 status = excluded.status, title = excluded.title, \
                 snapshot = excluded.snapshot, ingest_cursor = excluded.ingest_cursor, \
                 next_revision = excluded.next_revision, owes_report = excluded.owes_report, \
                 unseen_turn = excluded.unseen_turn, unseen_failed = excluded.unseen_failed"
            ),
            Self::SubagentCommitted => agent_upsert_sql!(
                "exit_cause = excluded.exit_cause, exit_detail = excluded.exit_detail, \
                 exit_code = excluded.exit_code, exit_signal = excluded.exit_signal, \
                 status = excluded.status, title = excluded.title, \
                 snapshot = excluded.snapshot, ingest_cursor = excluded.ingest_cursor, \
                 next_revision = excluded.next_revision, owes_report = excluded.owes_report, \
                 lifecycle = excluded.lifecycle, filing = excluded.filing, \
                 filed_at_ms = excluded.filed_at_ms"
            ),
            Self::Absorbed => agent_upsert_sql!(
                "status = excluded.status, title = excluded.title, \
                 snapshot = excluded.snapshot, source_cursor = excluded.source_cursor, \
                 source_generation = excluded.source_generation, \
                 complete_from_order = excluded.complete_from_order, \
                 exhausted = excluded.exhausted"
            ),
            Self::Block => agent_upsert_sql!(
                "complete_from_order = excluded.complete_from_order, \
                 exhausted = excluded.exhausted"
            ),
            Self::Evicted => agent_upsert_sql!(
                "complete_from_order = excluded.complete_from_order, \
                 exhausted = excluded.exhausted, source_cursor = excluded.source_cursor, \
                 source_generation = excluded.source_generation"
            ),
        }
    }
}

/// An agents row with its status, snapshot, native, experimental and
/// review columns still encoded.
type RawAgent = (
    AgentRow,
    Vec<u8>,
    Option<Vec<u8>>,
    Option<Vec<u8>>,
    Option<Vec<u8>>,
    Option<Vec<u8>>,
);

/// The `experimental` column: a protobuf message whose one field is the
/// row's map, `map<string, bytes> entries = 1`. A map field encodes each
/// entry as the same key-and-value pair whichever message holds it, so the
/// column holds the entries exactly as `Agent.experimental` carries them on
/// the wire, any later build reads it knowing no experiment, and `protoc
/// --decode_raw` shows it. A row with no entries holds NULL, as every row
/// written before the column does.
#[derive(Clone, PartialEq, prost::Message)]
struct ExperimentalColumn {
    #[prost(btree_map = "string, bytes", tag = "1")]
    entries: std::collections::BTreeMap<String, Vec<u8>>,
}

/// The column's value for a row's map.
pub(crate) fn encode_experimental(
    map: &std::collections::BTreeMap<String, Vec<u8>>,
) -> Option<Vec<u8>> {
    (!map.is_empty()).then(|| {
        ExperimentalColumn {
            entries: map.clone(),
        }
        .encode_to_vec()
    })
}

/// The row's map from its column's value.
pub(crate) fn decode_experimental(
    column: Option<&[u8]>,
) -> Result<std::collections::BTreeMap<String, Vec<u8>>, prost::DecodeError> {
    match column {
        None => Ok(Default::default()),
        Some(bytes) => Ok(ExperimentalColumn::decode(bytes)?.entries),
    }
}

fn agent_row(row: &Row<'_>) -> rusqlite::Result<RawAgent> {
    let parent_host: Option<Vec<u8>> = row.get(6)?;
    let parent_id: Option<Vec<u8>> = row.get(7)?;
    let started_by_host: Option<Vec<u8>> = row.get(32)?;
    let started_by_id: Option<Vec<u8>> = row.get(33)?;
    Ok((
        AgentRow {
            agent: AgentKey::new(row.get::<_, Vec<u8>>(0)?, row.get::<_, Vec<u8>>(1)?),
            kind: row.get(2)?,
            provider: row.get(3)?,
            name: row.get(4)?,
            folder: row.get(5)?,
            parent: parent_id.map(|agent| AgentKey::new(parent_host.unwrap_or_default(), agent)),
            lifecycle: row.get(8)?,
            exit_cause: row.get(9)?,
            exit_detail: row.get(10)?,
            exit_code: row.get(30)?,
            exit_signal: row.get(31)?,
            status: wire::AgentStatus::default(),
            title: row.get(12)?,
            snapshot: None,
            ingest_cursor: row.get::<_, i64>(14)? as u64,
            next_revision: row.get::<_, i64>(15)? as u64,
            source_cursor: row.get::<_, i64>(16)? as u64,
            source_generation: row.get::<_, i64>(17)? as u64,
            complete_from_order: row.get::<_, Option<i64>>(18)?.map(|order| order as u64),
            exhausted: row.get::<_, i64>(19)? != 0,
            owes_report: row.get::<_, i64>(20)? != 0,
            created_at_ms: row.get(21)?,
            incarnation: row.get(22)?,
            descendants: row.get(23)?,
            filing: row.get(24)?,
            filed_at_ms: row.get(25)?,
            name_given: row.get(26)?,
            native: None,
            experimental: Default::default(),
            review: None,
            parent_incarnation: row.get(29)?,
            started_by: started_by_id
                .map(|agent| AgentKey::new(started_by_host.unwrap_or_default(), agent)),
            unseen_turn: row.get::<_, i64>(34)? as u64,
            unseen_failed: row.get(35)?,
        },
        row.get(11)?,
        row.get(13)?,
        row.get(27)?,
        row.get(28)?,
        row.get(36)?,
    ))
}

/// Decodes the message columns `agent_row` leaves as bytes.
fn finish_agent(
    (mut row, status, snapshot, native, experimental, review): RawAgent,
) -> Result<AgentRow, StoreError> {
    let corrupt = |error: prost::DecodeError| StoreError::Corrupt(error.to_string());
    row.status = wire::AgentStatus::decode(status.as_slice()).map_err(corrupt)?;
    row.snapshot = snapshot
        .map(|bytes| Snapshot::decode(bytes.as_slice()))
        .transpose()
        .map_err(corrupt)?;
    row.native = native
        .map(|bytes| wire::NativeChild::decode(bytes.as_slice()))
        .transpose()
        .map_err(corrupt)?;
    row.experimental = decode_experimental(experimental.as_deref()).map_err(corrupt)?;
    row.review = review
        .map(|bytes| wire::AgentReview::decode(bytes.as_slice()))
        .transpose()
        .map_err(corrupt)?;
    Ok(row)
}

fn item_row(row: &Row<'_>) -> rusqlite::Result<(Item, Option<Vec<u8>>)> {
    Ok((
        Item {
            key: row.get(0)?,
            order: row.get::<_, i64>(1)? as u64,
            revision: row.get::<_, i64>(2)? as u64,
            at_ms: row.get(3)?,
            input_id: row.get::<_, Option<Vec<u8>>>(4)?.unwrap_or_default(),
            text: row.get(5)?,
            kind: row.get(6)?,
            attachments: Vec::new(),
            body: row.get(8)?,
            turn: row.get::<_, i64>(9)? as u64,
            from_person: row.get(10)?,
        },
        row.get(7)?,
    ))
}

/// A turns row with its four key lists still encoded.
type RawTurn = (Turn, [Option<Vec<u8>>; 4]);

fn turn_row(row: &Row<'_>) -> rusqlite::Result<RawTurn> {
    let order = |at: usize| -> rusqlite::Result<u64> {
        Ok(row.get::<_, Option<i64>>(at)?.unwrap_or_default() as u64)
    };
    Ok((
        Turn {
            id: row.get::<_, i64>(0)? as u64,
            revision: row.get::<_, i64>(1)? as u64,
            first_order: order(2)?,
            last_order: order(3)?,
            started_at_ms: row.get(4)?,
            ended_at_ms: row.get(5)?,
            outcome: row.get(6)?,
            opened_by: Vec::new(),
            steers: Vec::new(),
            answer: Vec::new(),
            presented: Vec::new(),
            body: row.get::<_, Option<Vec<u8>>>(10)?.unwrap_or_default(),
            exit: match row.get::<_, Option<i32>>(11)? {
                Some(cause) => Some(wire::IncarnationEnd {
                    cause,
                    detail: row.get(12)?,
                    exit_code: row.get(13)?,
                    signal: row.get(14)?,
                }),
                None => None,
            },
        },
        [row.get(7)?, row.get(8)?, row.get(9)?, row.get(15)?],
    ))
}

fn finish_turn(
    (mut turn, [opened_by, steers, answer, presented]): RawTurn,
) -> Result<Turn, StoreError> {
    let keys = |column: Option<Vec<u8>>| decode_keys(column.as_deref().unwrap_or_default());
    turn.opened_by = keys(opened_by)?;
    turn.steers = keys(steers)?;
    turn.answer = keys(answer)?;
    turn.presented = keys(presented)?;
    Ok(turn)
}

fn finish_item((mut item, attachments): (Item, Option<Vec<u8>>)) -> Result<Item, StoreError> {
    item.attachments = decode_attachments(attachments.as_deref().unwrap_or_default())?;
    Ok(item)
}

fn delivery_row(row: &Row<'_>) -> rusqlite::Result<Delivery> {
    use wire::child_report::End;
    let end = if row.get::<_, i64>(6)? != 0 {
        End::Exited(wire::Exited {
            ended: Some(wire::IncarnationEnd {
                cause: row.get::<_, Option<i32>>(8)?.unwrap_or_default(),
                detail: row.get(9)?,
                exit_code: row.get(12)?,
                signal: row.get(13)?,
            }),
        })
    } else {
        End::TurnEnded(wire::TurnEnded {
            text: row.get::<_, Option<String>>(7)?.unwrap_or_default(),
            outcome: row.get::<_, Option<i32>>(10)?.unwrap_or_default(),
            last: row.get::<_, i64>(11)? != 0,
        })
    };
    Ok(Delivery {
        child_id: row.get(0)?,
        incarnation: row.get(1)?,
        turn_id: row.get::<_, i64>(2)? as u64,
        parent: AgentKey::new(row.get::<_, Vec<u8>>(3)?, row.get::<_, Vec<u8>>(4)?),
        parent_incarnation: row.get(5)?,
        end,
    })
}

fn notification_row(row: &Row<'_>) -> rusqlite::Result<Notification> {
    Ok(Notification {
        agent_id: row.get(0)?,
        revision: row.get::<_, i64>(1)? as u64,
        due_at_ms: row.get(2)?,
        name: row.get(3)?,
        notice: row.get(4)?,
    })
}

/// The most bytes of a message, and of its answer, a preview carries.
const PREVIEW_TEXT: u32 = 400;
const PREVIEW_ANSWER: u32 = 200;

/// `text`'s first `most` bytes, short of splitting a character.
fn start_of(mut text: String, most: u32) -> String {
    text.truncate(text.floor_char_boundary(most as usize));
    text
}

/// A revision or order as SQLite's signed integer, saturating.
fn signed(value: u64) -> i64 {
    value.min(i64::MAX as u64) as i64
}

/// The tables, inside one read or write transaction.
pub(crate) struct Rows<'a> {
    pub(crate) conn: &'a Connection,
    pub(crate) own_host: &'a [u8],
}

impl Rows<'_> {
    pub(crate) fn is_own(&self, agent: &AgentKey) -> bool {
        agent.host == self.own_host
    }

    fn query_agents(
        &self,
        sql: &str,
        params: impl rusqlite::Params,
    ) -> Result<Vec<AgentRow>, StoreError> {
        let mut statement = self.conn.prepare_cached(sql)?;
        let rows = statement
            .query_map(params, agent_row)?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter().map(finish_agent).collect()
    }

    pub(crate) fn agent(&self, agent: &AgentKey) -> Result<Option<AgentRow>, StoreError> {
        const SQL: &str = concat!(
            "SELECT ",
            agent_columns!(),
            " FROM agents WHERE origin_host = ?1 AND agent_id = ?2"
        );
        self.conn
            .prepare_cached(SQL)?
            .query_row(params![agent.host, agent.agent], agent_row)
            .optional()?
            .map(finish_agent)
            .transpose()
    }

    /// Reads only the encoded `status` column of `agent`, avoiding decoding
    /// `snapshot`, `native`, and `experimental`.
    fn agent_status(&self, agent: &AgentKey) -> Result<Option<wire::AgentStatus>, StoreError> {
        let bytes: Option<Vec<u8>> = self
            .conn
            .prepare_cached("SELECT status FROM agents WHERE origin_host = ?1 AND agent_id = ?2")?
            .query_row(params![agent.host, agent.agent], |row| row.get(0))
            .optional()?;
        bytes
            .map(|bytes| {
                wire::AgentStatus::decode(bytes.as_slice())
                    .map_err(|error| StoreError::Corrupt(error.to_string()))
            })
            .transpose()
    }

    pub(crate) fn agents(&self) -> Result<Vec<AgentRow>, StoreError> {
        const SQL: &str = concat!(
            "SELECT ",
            agent_columns!(),
            " FROM agents ORDER BY origin_host, agent_id"
        );
        self.query_agents(SQL, params![])
    }

    /// The row an agent id names, this host's own first.
    pub(crate) fn agent_by_id(&self, agent_id: &[u8]) -> Result<Option<AgentRow>, StoreError> {
        const SQL: &str = concat!(
            "SELECT ",
            agent_columns!(),
            " FROM agents WHERE agent_id = ?1 \
             ORDER BY origin_host = ?2 DESC, origin_host LIMIT 1"
        );
        self.conn
            .prepare_cached(SQL)?
            .query_row(params![agent_id, self.own_host], agent_row)
            .optional()?
            .map(finish_agent)
            .transpose()
    }

    pub(crate) fn agents_of_parent(&self, parent: &AgentKey) -> Result<Vec<AgentRow>, StoreError> {
        const SQL: &str = concat!(
            "SELECT ",
            agent_columns!(),
            " FROM agents WHERE parent_host = ?1 AND parent_id = ?2 \
             ORDER BY origin_host, agent_id"
        );
        self.query_agents(SQL, params![parent.host, parent.agent])
    }

    pub(crate) fn agents_named(&self, name: &str) -> Result<Vec<AgentRow>, StoreError> {
        const SQL: &str = concat!(
            "SELECT ",
            agent_columns!(),
            " FROM agents WHERE name = ?1 ORDER BY origin_host, agent_id"
        );
        self.query_agents(SQL, params![name])
    }

    /// Every 16-byte UUID row whose hex agent id begins with `prefix_hex`
    /// (case-insensitive ASCII hex).
    pub(crate) fn agents_by_id_prefix(
        &self,
        prefix_hex: &str,
    ) -> Result<Vec<AgentRow>, StoreError> {
        const SQL: &str = concat!(
            "SELECT ",
            agent_columns!(),
            " FROM agents WHERE length(agent_id) = 16 AND hex(agent_id) LIKE ?1 \
             ORDER BY origin_host, agent_id"
        );
        if prefix_hex.is_empty() || !prefix_hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Ok(Vec::new());
        }
        let pattern = format!("{}%", prefix_hex.to_ascii_uppercase());
        self.query_agents(SQL, params![pattern])
    }

    /// Targeted single-column update of `descendants`; false when absent.
    pub(crate) fn set_descendants(&self, agent: &AgentKey, count: u32) -> Result<bool, StoreError> {
        let changed = self
            .conn
            .prepare_cached(
                "UPDATE agents SET descendants = ?3 WHERE origin_host = ?1 AND agent_id = ?2",
            )?
            .execute(params![agent.host, agent.agent, count])?;
        Ok(changed > 0)
    }

    /// Writes an own row's newest unseen turn, and whether it failed.
    pub(crate) fn set_unseen_turn(
        &self,
        agent: &AgentKey,
        turn: u64,
        failed: bool,
    ) -> Result<(), StoreError> {
        self.conn
            .prepare_cached(
                "UPDATE agents SET unseen_turn = ?3, unseen_failed = ?4 \
                 WHERE origin_host = ?1 AND agent_id = ?2",
            )?
            .execute(params![agent.host, agent.agent, signed(turn), failed])?;
        Ok(())
    }

    /// Clears the newest unseen turn when it is `turn` or an older one;
    /// false when it was clear or is newer.
    pub(crate) fn mark_seen(&self, agent: &AgentKey, turn: u64) -> Result<bool, StoreError> {
        let changed = self
            .conn
            .prepare_cached(
                "UPDATE agents SET unseen_turn = 0, unseen_failed = 0 \
                 WHERE origin_host = ?1 AND agent_id = ?2 AND unseen_turn BETWEEN 1 AND ?3",
            )?
            .execute(params![agent.host, agent.agent, signed(turn)])?;
        Ok(changed > 0)
    }

    /// Targeted single-column update of `experimental`; false when absent.
    pub(crate) fn set_experimental(
        &self,
        agent: &AgentKey,
        map: &BTreeMap<String, Vec<u8>>,
    ) -> Result<bool, StoreError> {
        let changed = self
            .conn
            .prepare_cached(
                "UPDATE agents SET experimental = ?3 WHERE origin_host = ?1 AND agent_id = ?2",
            )?
            .execute(params![agent.host, agent.agent, encode_experimental(map)])?;
        Ok(changed > 0)
    }

    /// Whether an own row's workspace is still being made; false when absent.
    pub(crate) fn is_creating(&self, agent: &AgentKey) -> Result<bool, StoreError> {
        let creating: Option<i64> = self
            .conn
            .prepare_cached("SELECT creating FROM agents WHERE origin_host = ?1 AND agent_id = ?2")?
            .query_row(params![agent.host, agent.agent], |row| row.get(0))
            .optional()?;
        Ok(creating.unwrap_or(0) != 0)
    }

    /// Targeted single-column update of `creating`; false when absent.
    pub(crate) fn set_creating(
        &self,
        agent: &AgentKey,
        creating: bool,
    ) -> Result<bool, StoreError> {
        let changed = self
            .conn
            .prepare_cached(
                "UPDATE agents SET creating = ?3 WHERE origin_host = ?1 AND agent_id = ?2",
            )?
            .execute(params![agent.host, agent.agent, i64::from(creating)])?;
        Ok(changed > 0)
    }

    /// Targeted single-column update of `review`; false when absent.
    pub(crate) fn set_review(
        &self,
        agent: &AgentKey,
        review: Option<&wire::AgentReview>,
    ) -> Result<bool, StoreError> {
        let changed = self
            .conn
            .prepare_cached(
                "UPDATE agents SET review = ?3 WHERE origin_host = ?1 AND agent_id = ?2",
            )?
            .execute(params![
                agent.host,
                agent.agent,
                review.map(|review| review.encode_to_vec())
            ])?;
        Ok(changed > 0)
    }

    /// Targeted read-modify-write of ONLY the `status` column; false when absent.
    pub(crate) fn update_status(
        &self,
        agent: &AgentKey,
        update: impl FnOnce(&mut wire::AgentStatus),
    ) -> Result<bool, StoreError> {
        let Some(mut status) = self.agent_status(agent)? else {
            return Ok(false);
        };
        update(&mut status);
        let changed = self
            .conn
            .prepare_cached(
                "UPDATE agents SET status = ?3 WHERE origin_host = ?1 AND agent_id = ?2",
            )?
            .execute(params![agent.host, agent.agent, status.encode_to_vec()])?;
        Ok(changed > 0)
    }

    /// Atomically allocates and returns the next revision for `agent`.
    pub(crate) fn take_next_revision(&self, agent: &AgentKey) -> Result<Option<u64>, StoreError> {
        let revision: Option<i64> = self
            .conn
            .prepare_cached(
                "UPDATE agents SET next_revision = next_revision + 1 \
                 WHERE origin_host = ?1 AND agent_id = ?2 \
                 RETURNING next_revision - 1",
            )?
            .query_row(params![agent.host, agent.agent], |row| row.get(0))
            .optional()?;
        Ok(revision.map(|revision| revision as u64))
    }

    /// Inserts the row whole, or writes `update`'s column set over the held one.
    pub(crate) fn upsert_agent(
        &self,
        row: &AgentRow,
        update: AgentUpdate,
    ) -> Result<(), StoreError> {
        // What an own row moving to a new incarnation keeps of its status:
        // all of it but its phase, which is back at starting.
        let started = if matches!(update, AgentUpdate::RegistryOwn) {
            let held = self.agent_status(&row.agent)?;
            Some(
                wire::AgentStatus {
                    phase: wire::Phase::Starting as i32,
                    ..held.unwrap_or_else(|| row.status.clone())
                }
                .encode_to_vec(),
            )
        } else {
            None
        };
        self.conn
            .prepare_cached(update.sql())?
            .execute(rusqlite::params_from_iter(
                params![
                    row.agent.host,
                    row.agent.agent,
                    row.kind,
                    row.provider,
                    row.name,
                    row.folder,
                    row.parent.as_ref().map(|parent| &parent.host),
                    row.parent.as_ref().map(|parent| &parent.agent),
                    row.lifecycle,
                    row.exit_cause,
                    row.exit_detail,
                    row.status.encode_to_vec(),
                    row.title,
                    row.snapshot
                        .as_ref()
                        .map(|snapshot| snapshot.encode_to_vec()),
                    signed(row.ingest_cursor),
                    signed(row.next_revision),
                    signed(row.source_cursor),
                    signed(row.source_generation),
                    row.complete_from_order.map(signed),
                    i64::from(row.exhausted),
                    i64::from(row.owes_report),
                    row.created_at_ms,
                    row.incarnation,
                    row.descendants,
                    row.filing,
                    row.filed_at_ms,
                    row.name_given,
                    row.native.as_ref().map(|native| native.encode_to_vec()),
                    encode_experimental(&row.experimental),
                    row.parent_incarnation,
                    row.exit_code,
                    row.exit_signal,
                    row.started_by.as_ref().map(|agent| &agent.host),
                    row.started_by.as_ref().map(|agent| &agent.agent),
                    signed(row.unseen_turn),
                    row.unseen_failed,
                    row.review.as_ref().map(|review| review.encode_to_vec()),
                ]
                .iter()
                .copied()
                .chain(
                    started
                        .as_ref()
                        .map(|started| started as &dyn rusqlite::ToSql),
                ),
            ))?;
        Ok(())
    }

    /// The live agents below `parent`, as far as the rows held say: an own
    /// row is walked into, and a replica row counts itself and the
    /// descendants its origin counted, since its origin knows its family
    /// better than this host does.
    pub(crate) fn live_descendants(&self, parent: &AgentKey) -> Result<u32, StoreError> {
        let count: i64 = self
            .conn
            .prepare_cached(
                "WITH RECURSIVE below (origin_host, agent_id) AS ( \
                   SELECT origin_host, agent_id FROM agents \
                     WHERE parent_host = ?1 AND parent_id = ?2 \
                   UNION \
                   SELECT agents.origin_host, agents.agent_id FROM agents JOIN below \
                     ON agents.parent_host = below.origin_host \
                     AND agents.parent_id = below.agent_id \
                     WHERE below.origin_host = ?3 \
                 ) \
                 SELECT IFNULL(SUM((agents.lifecycle = ?4) \
                   + CASE WHEN agents.origin_host = ?3 THEN 0 ELSE agents.descendants END), 0) \
                 FROM below JOIN agents USING (origin_host, agent_id)",
            )?
            .query_row(
                params![
                    parent.host,
                    parent.agent,
                    self.own_host,
                    wire::Lifecycle::Live as i32
                ],
                |row| row.get(0),
            )?;
        Ok(count.clamp(0, i64::from(u32::MAX)) as u32)
    }

    /// Moves an own row's ingest cursor back to `cursor`, never forward.
    /// False when there is no such row.
    pub(crate) fn rewind_cursor(&self, agent: &AgentKey, cursor: u64) -> Result<bool, StoreError> {
        let changed = self
            .conn
            .prepare_cached(
                "UPDATE agents SET ingest_cursor = MIN(ingest_cursor, ?3) \
                 WHERE origin_host = ?1 AND agent_id = ?2",
            )?
            .execute(params![agent.host, agent.agent, signed(cursor)])?;
        Ok(changed > 0)
    }

    /// Removes the row, its items and turns, its deliveries and its
    /// notifications (and, for an own agent, its review and draft).
    pub(crate) fn remove_agent(&self, agent: &AgentKey) -> Result<(), StoreError> {
        self.conn
            .prepare_cached("DELETE FROM items WHERE origin_host = ?1 AND agent_id = ?2")?
            .execute(params![agent.host, agent.agent])?;
        self.conn
            .prepare_cached("DELETE FROM turns WHERE origin_host = ?1 AND agent_id = ?2")?
            .execute(params![agent.host, agent.agent])?;
        self.conn
            .prepare_cached("DELETE FROM agents WHERE origin_host = ?1 AND agent_id = ?2")?
            .execute(params![agent.host, agent.agent])?;
        if self.is_own(agent) {
            self.conn
                .prepare_cached("DELETE FROM deliveries WHERE child_id = ?1")?
                .execute(params![agent.agent])?;
            crate::reviews::remove_agent(self, &agent.agent)?;
            self.delete_draft(&agent.agent)?;
            self.remove_notifications(&agent.agent)?;
        }
        Ok(())
    }

    /// The incarnation an own agent's current run began at.
    pub(crate) fn run_start(&self, agent: &[u8]) -> Result<Option<u32>, StoreError> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT run_incarnation FROM agents WHERE origin_host = ?1 AND agent_id = ?2",
            )?
            .query_row(params![self.own_host, agent], |row| {
                row.get::<_, Option<u32>>(0)
            })
            .optional()?
            .flatten())
    }

    /// Records the incarnation an own agent's current run began at, or clears it.
    pub(crate) fn put_run_start(
        &self,
        agent: &[u8],
        incarnation: Option<u32>,
    ) -> Result<(), StoreError> {
        self.conn
            .prepare_cached(
                "UPDATE agents SET run_incarnation = ?3 WHERE origin_host = ?1 AND agent_id = ?2",
            )?
            .execute(params![self.own_host, agent, incarnation])?;
        Ok(())
    }

    fn query_items(
        &self,
        sql: &str,
        params: impl rusqlite::Params,
    ) -> Result<Vec<Item>, StoreError> {
        let mut statement = self.conn.prepare_cached(sql)?;
        let rows = statement
            .query_map(params, item_row)?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter().map(finish_item).collect()
    }

    pub(crate) fn item(&self, agent: &AgentKey, key: &str) -> Result<Option<Item>, StoreError> {
        const SQL: &str = concat!(
            "SELECT ",
            item_columns!(),
            " FROM items WHERE origin_host = ?1 AND agent_id = ?2 AND key = ?3"
        );
        self.conn
            .prepare_cached(SQL)?
            .query_row(params![agent.host, agent.agent, key], item_row)
            .optional()?
            .map(finish_item)
            .transpose()
    }

    /// Fetches multiple held items in a single SQL query, preserving `keys`
    /// order and omitting keys not held.
    pub(crate) fn items_by_keys(
        &self,
        agent: &AgentKey,
        keys: &[&str],
    ) -> Result<Vec<Item>, StoreError> {
        if keys.is_empty() {
            return Ok(Vec::new());
        }
        if keys.len() == 1 {
            return Ok(self.item(agent, keys[0])?.into_iter().collect());
        }
        let mut by_key = std::collections::HashMap::with_capacity(keys.len());
        for chunk in keys.chunks(256) {
            let mut sql = String::with_capacity(128 + chunk.len() * 4);
            sql.push_str(concat!(
                "SELECT ",
                item_columns!(),
                " FROM items WHERE origin_host = ?1 AND agent_id = ?2 AND key IN ("
            ));
            for i in 0..chunk.len() {
                if i > 0 {
                    sql.push(',');
                }
                sql.push('?');
            }
            sql.push(')');
            let mut statement = self.conn.prepare(&sql)?;
            let mut args: Vec<&dyn rusqlite::ToSql> = Vec::with_capacity(2 + chunk.len());
            args.push(&agent.host);
            args.push(&agent.agent);
            for key in chunk {
                args.push(key);
            }
            let rows = statement
                .query_map(args.as_slice(), item_row)?
                .collect::<Result<Vec<_>, _>>()?;
            for raw in rows {
                let item = finish_item(raw)?;
                by_key.insert(item.key.clone(), item);
            }
        }
        let mut ordered = Vec::with_capacity(keys.len());
        for (idx, key) in keys.iter().enumerate() {
            let item = if keys[idx + 1..].contains(key) {
                by_key.get(*key).cloned()
            } else {
                by_key.remove(*key)
            };
            if let Some(item) = item {
                ordered.push(item);
            }
        }
        Ok(ordered)
    }

    /// An item whose input id is `input_id`, if the agent holds one.
    pub(crate) fn item_by_input(
        &self,
        agent: &AgentKey,
        input_id: &[u8],
    ) -> Result<Option<Item>, StoreError> {
        const SQL: &str = concat!(
            "SELECT ",
            item_columns!(),
            " FROM items WHERE origin_host = ?1 AND agent_id = ?2 AND input_id = ?3 LIMIT 1"
        );
        self.conn
            .prepare_cached(SQL)?
            .query_row(params![agent.host, agent.agent, input_id], item_row)
            .optional()?
            .map(finish_item)
            .transpose()
    }

    /// One held item's text, empty when the key is not held.
    pub(crate) fn item_text(&self, agent: &AgentKey, key: &str) -> Result<String, StoreError> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT text FROM items WHERE origin_host = ?1 AND agent_id = ?2 AND key = ?3",
            )?
            .query_row(params![agent.host, agent.agent, key], |row| row.get(0))
            .optional()?
            .unwrap_or_default())
    }

    /// The turn a held key was first committed in; None when it is not
    /// held.
    pub(crate) fn item_turn(&self, agent: &AgentKey, key: &str) -> Result<Option<u64>, StoreError> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT turn FROM items WHERE origin_host = ?1 AND agent_id = ?2 AND key = ?3",
            )?
            .query_row(params![agent.host, agent.agent, key], |row| {
                row.get::<_, i64>(0)
            })
            .optional()?
            .map(|turn| turn as u64))
    }

    /// A held item's `(position, revision, turn)`.
    pub(crate) fn item_meta(
        &self,
        agent: &AgentKey,
        key: &str,
    ) -> Result<Option<(u64, u64, u64)>, StoreError> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT position, revision, turn FROM items \
                 WHERE origin_host = ?1 AND agent_id = ?2 AND key = ?3",
            )?
            .query_row(params![agent.host, agent.agent, key], |row| {
                Ok((
                    row.get::<_, i64>(0)? as u64,
                    row.get::<_, i64>(1)? as u64,
                    row.get::<_, i64>(2)? as u64,
                ))
            })
            .optional()?)
    }

    /// The orders of the agent's items a person sent, ascending. An own
    /// agent's are the rows themselves, from `floor` up, answered from the
    /// index alone. A copy holds only part of its chat, so its are what its
    /// origin said, and None until it has.
    pub(crate) fn marks(
        &self,
        agent: &AgentKey,
        floor: u64,
    ) -> Result<Option<Vec<u64>>, StoreError> {
        if !self.is_own(agent) {
            let held: Option<Vec<u8>> = self
                .conn
                .prepare_cached(
                    "SELECT marks FROM agents WHERE origin_host = ?1 AND agent_id = ?2",
                )?
                .query_row(params![agent.host, agent.agent], |row| row.get(0))
                .optional()?
                .flatten();
            return held
                .map(|bytes| {
                    wire::Marks::decode(bytes.as_slice())
                        .map(|marks| marks.orders)
                        .map_err(|error| StoreError::Corrupt(error.to_string()))
                })
                .transpose();
        }
        let mut statement = self.conn.prepare_cached(
            "SELECT position FROM items WHERE origin_host = ?1 AND agent_id = ?2 \
             AND from_person = 1 AND position >= ?3 ORDER BY position",
        )?;
        let orders = statement
            .query_map(params![agent.host, agent.agent, signed(floor)], |row| {
                Ok(row.get::<_, i64>(0)? as u64)
            })?
            .collect::<Result<_, _>>()?;
        Ok(Some(orders))
    }

    /// Writes what a copy knows of its origin's marks; None is nothing.
    pub(crate) fn put_marks(
        &self,
        agent: &AgentKey,
        orders: Option<Vec<u64>>,
    ) -> Result<(), StoreError> {
        self.conn
            .prepare_cached(
                "UPDATE agents SET marks = ?3 WHERE origin_host = ?1 AND agent_id = ?2",
            )?
            .execute(params![
                agent.host,
                agent.agent,
                orders.map(|orders| wire::Marks { orders }.encode_to_vec())
            ])?;
        Ok(())
    }

    /// The person's message at `order`, when it is held, cut to a preview:
    /// the text is cut as SQLite reads it, so a long one is never copied
    /// whole.
    pub(crate) fn message_preview(
        &self,
        agent: &AgentKey,
        order: u64,
    ) -> Result<Option<wire::MessagePreview>, StoreError> {
        let preview = self
            .conn
            .prepare_cached(
                "SELECT key, at_ms, substr(text, 1, ?4), turn FROM items \
                 WHERE origin_host = ?1 AND agent_id = ?2 AND position = ?3 AND from_person = 1",
            )?
            .query_row(
                params![agent.host, agent.agent, signed(order), PREVIEW_TEXT],
                |row| {
                    Ok(wire::MessagePreview {
                        order,
                        key: row.get(0)?,
                        at_ms: row.get(1)?,
                        text: start_of(row.get(2)?, PREVIEW_TEXT),
                        turn: row.get::<_, i64>(3)? as u64,
                        answer: String::new(),
                    })
                },
            )
            .optional()?;
        let Some(mut preview) = preview else {
            return Ok(None);
        };
        let answer = self
            .conn
            .prepare_cached(
                "SELECT answer FROM turns WHERE origin_host = ?1 AND agent_id = ?2 AND turn = ?3 \
                 AND ended_at_ms IS NOT NULL",
            )?
            .query_row(
                params![agent.host, agent.agent, signed(preview.turn)],
                |row| row.get::<_, Option<Vec<u8>>>(0),
            )
            .optional()?
            .flatten();
        for key in decode_keys(answer.as_deref().unwrap_or_default())? {
            let text: Option<String> = self
                .conn
                .prepare_cached(
                    "SELECT substr(text, 1, ?4) FROM items \
                     WHERE origin_host = ?1 AND agent_id = ?2 AND key = ?3",
                )?
                .query_row(
                    params![agent.host, agent.agent, key, PREVIEW_ANSWER],
                    |row| row.get(0),
                )
                .optional()?;
            if let Some(text) = text.filter(|text| !text.trim().is_empty()) {
                preview.answer = start_of(text, PREVIEW_ANSWER);
                break;
            }
        }
        Ok(Some(preview))
    }

    /// Writes an own item: a new key takes `next_position` and the item's
    /// turn and sender, a held key keeps the position, the turn and whether
    /// a person sent it from its first commit. Returns the three the item
    /// has.
    pub(crate) fn commit_item(
        &self,
        agent: &AgentKey,
        item: &Item,
        next_position: u64,
    ) -> Result<(u64, u64, bool), StoreError> {
        const SQL: &str = concat!(
            "INSERT INTO items (origin_host, agent_id, ",
            item_columns!(),
            ") VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13) \
             ON CONFLICT (origin_host, agent_id, key) DO UPDATE SET \
             revision = excluded.revision, at_ms = excluded.at_ms, \
             input_id = excluded.input_id, text = excluded.text, kind = excluded.kind, \
             attachments = excluded.attachments, body = excluded.body \
             RETURNING position, turn, from_person"
        );
        let input_id = (!item.input_id.is_empty()).then_some(&item.input_id);
        let attachments =
            (!item.attachments.is_empty()).then(|| encode_attachments(&item.attachments));
        let (position, turn, from_person): (i64, i64, bool) =
            self.conn.prepare_cached(SQL)?.query_row(
                params![
                    agent.host,
                    agent.agent,
                    item.key,
                    signed(next_position),
                    signed(item.revision),
                    item.at_ms,
                    input_id,
                    item.text,
                    item.kind,
                    attachments,
                    item.body,
                    signed(item.turn),
                    item.from_person,
                ],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )?;
        Ok((position as u64, turn as u64, from_person))
    }

    /// Writes a replica item unless a revision at least as new is held.
    /// Returns whether it was written.
    pub(crate) fn absorb_item(&self, agent: &AgentKey, item: &Item) -> Result<bool, StoreError> {
        const SQL: &str = concat!(
            "INSERT INTO items (origin_host, agent_id, ",
            item_columns!(),
            ") VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13) \
             ON CONFLICT (origin_host, agent_id, key) DO UPDATE SET \
             position = excluded.position, turn = excluded.turn, revision = excluded.revision, \
             at_ms = excluded.at_ms, input_id = excluded.input_id, \
             text = excluded.text, kind = excluded.kind, \
             attachments = excluded.attachments, body = excluded.body, \
             from_person = excluded.from_person \
             WHERE excluded.revision > items.revision"
        );
        let input_id = (!item.input_id.is_empty()).then_some(&item.input_id);
        let attachments =
            (!item.attachments.is_empty()).then(|| encode_attachments(&item.attachments));
        let changed = self.conn.prepare_cached(SQL)?.execute(params![
            agent.host,
            agent.agent,
            item.key,
            signed(item.order),
            signed(item.revision),
            item.at_ms,
            input_id,
            item.text,
            item.kind,
            attachments,
            item.body,
            signed(item.turn),
            item.from_person,
        ])?;
        Ok(changed > 0)
    }

    /// Appends `text` to a held item at known `position` and stamps `revision`,
    /// using `INSERT ... ON CONFLICT DO UPDATE` so `BEFORE INSERT ON items`
    /// crash-injection triggers still fire.
    pub(crate) fn extend_at(
        &self,
        agent: &AgentKey,
        key: &str,
        position: u64,
        text: &str,
        revision: u64,
    ) -> Result<(), StoreError> {
        self.conn
            .prepare_cached(
                "INSERT INTO items (origin_host, agent_id, key, position, revision, at_ms, \
                 text, kind, body) \
                 VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6, 0, x'') \
                 ON CONFLICT (origin_host, agent_id, key) DO UPDATE SET \
                 text = items.text || excluded.text, revision = excluded.revision",
            )?
            .execute(params![
                agent.host,
                agent.agent,
                key,
                signed(position),
                signed(revision),
                text
            ])?;
        Ok(())
    }

    /// One turn of the agent's, as its row holds it.
    pub(crate) fn turn(&self, agent: &AgentKey, turn: u64) -> Result<Option<Turn>, StoreError> {
        const SQL: &str = concat!(
            "SELECT ",
            turn_columns!(),
            " FROM turns WHERE origin_host = ?1 AND agent_id = ?2 AND turn = ?3"
        );
        self.conn
            .prepare_cached(SQL)?
            .query_row(params![agent.host, agent.agent, signed(turn)], turn_row)
            .optional()?
            .map(finish_turn)
            .transpose()
    }

    /// The agent's turn with the highest id, if it has any.
    pub(crate) fn newest_turn(&self, agent: &AgentKey) -> Result<Option<Turn>, StoreError> {
        const SQL: &str = concat!(
            "SELECT ",
            turn_columns!(),
            " FROM turns WHERE origin_host = ?1 AND agent_id = ?2 ORDER BY turn DESC LIMIT 1"
        );
        self.conn
            .prepare_cached(SQL)?
            .query_row(params![agent.host, agent.agent], turn_row)
            .optional()?
            .map(finish_turn)
            .transpose()
    }

    /// Writes a turn's row whole, its revision and orders as `turn` has
    /// them; zero orders are none.
    pub(crate) fn put_turn(&self, agent: &AgentKey, turn: &Turn) -> Result<(), StoreError> {
        const SQL: &str = concat!(
            "INSERT INTO turns (origin_host, agent_id, ",
            turn_columns!(),
            ") VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18) \
             ON CONFLICT (origin_host, agent_id, turn) DO UPDATE SET \
             revision = excluded.revision, first_position = excluded.first_position, \
             last_position = excluded.last_position, started_at_ms = excluded.started_at_ms, \
             ended_at_ms = excluded.ended_at_ms, outcome = excluded.outcome, \
             opened_by = excluded.opened_by, steers = excluded.steers, \
             answer = excluded.answer, body = excluded.body, \
             exit_cause = excluded.exit_cause, exit_detail = excluded.exit_detail, \
             exit_code = excluded.exit_code, exit_signal = excluded.exit_signal, \
             presented = excluded.presented"
        );
        let order = |order: u64| (order != 0).then(|| signed(order));
        let exit = turn.exit.as_ref();
        self.conn.prepare_cached(SQL)?.execute(params![
            agent.host,
            agent.agent,
            signed(turn.id),
            signed(turn.revision),
            order(turn.first_order),
            order(turn.last_order),
            turn.started_at_ms,
            turn.ended_at_ms,
            turn.outcome,
            encode_keys(&turn.opened_by),
            encode_keys(&turn.steers),
            encode_keys(&turn.answer),
            (!turn.body.is_empty()).then_some(&turn.body),
            exit.map(|exit| exit.cause),
            exit.and_then(|exit| exit.detail.as_deref()),
            exit.and_then(|exit| exit.exit_code),
            exit.and_then(|exit| exit.signal),
            encode_keys(&turn.presented),
        ])?;
        Ok(())
    }

    /// Writes a replica's turn record unless a revision at least as new is
    /// held. Returns whether it was written.
    pub(crate) fn absorb_turn(&self, agent: &AgentKey, turn: &Turn) -> Result<bool, StoreError> {
        const SQL: &str = concat!(
            "INSERT INTO turns (origin_host, agent_id, ",
            turn_columns!(),
            ") VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18) \
             ON CONFLICT (origin_host, agent_id, turn) DO UPDATE SET \
             revision = excluded.revision, first_position = excluded.first_position, \
             last_position = excluded.last_position, started_at_ms = excluded.started_at_ms, \
             ended_at_ms = excluded.ended_at_ms, outcome = excluded.outcome, \
             opened_by = excluded.opened_by, steers = excluded.steers, \
             answer = excluded.answer, body = excluded.body, \
             exit_cause = excluded.exit_cause, exit_detail = excluded.exit_detail, \
             exit_code = excluded.exit_code, exit_signal = excluded.exit_signal, \
             presented = excluded.presented \
             WHERE excluded.revision > turns.revision"
        );
        let order = |order: u64| (order != 0).then(|| signed(order));
        let exit = turn.exit.as_ref();
        let changed = self.conn.prepare_cached(SQL)?.execute(params![
            agent.host,
            agent.agent,
            signed(turn.id),
            signed(turn.revision),
            order(turn.first_order),
            order(turn.last_order),
            turn.started_at_ms,
            turn.ended_at_ms,
            turn.outcome,
            encode_keys(&turn.opened_by),
            encode_keys(&turn.steers),
            encode_keys(&turn.answer),
            (!turn.body.is_empty()).then_some(&turn.body),
            exit.map(|exit| exit.cause),
            exit.and_then(|exit| exit.detail.as_deref()),
            exit.and_then(|exit| exit.exit_code),
            exit.and_then(|exit| exit.signal),
            encode_keys(&turn.presented),
        ])?;
        Ok(changed > 0)
    }

    /// Whether the store holds every item of the turn: as many stamped with
    /// it as its orders span, or it has none. What a copy holds of a
    /// finished turn is always in its final state, so that is whole. None
    /// when it holds no such turn.
    pub(crate) fn turn_whole(
        &self,
        agent: &AgentKey,
        turn: u64,
    ) -> Result<Option<bool>, StoreError> {
        const SQL: &str = concat!(
            "SELECT ",
            whole_expr!(),
            " FROM turns WHERE origin_host = ?1 AND agent_id = ?2 AND turn = ?3"
        );
        Ok(self
            .conn
            .prepare_cached(SQL)?
            .query_row(params![agent.host, agent.agent, signed(turn)], |row| {
                row.get(0)
            })
            .optional()?)
    }

    /// Items stamped with `turn` (0: loose items), with
    /// `floor <= position < below`, newest first: a walk down
    /// `items_by_turn`, already in position order, which reads no item's
    /// body to judge its turn.
    pub(crate) fn items_of_turn_desc(
        &self,
        agent: &AgentKey,
        turn: u64,
        below: u64,
        floor: u64,
        limit: u32,
    ) -> Result<Vec<Item>, StoreError> {
        const SQL: &str = concat!(
            "SELECT ",
            item_columns!(),
            " FROM items WHERE origin_host = ?1 AND agent_id = ?2 \
             AND turn = ?3 AND position >= ?4 AND position < ?5 \
             ORDER BY position DESC LIMIT ?6"
        );
        self.query_items(
            SQL,
            params![
                agent.host,
                agent.agent,
                signed(turn),
                signed(floor),
                signed(below),
                limit
            ],
        )
    }

    /// One turn's items above `after`, oldest first.
    pub(crate) fn turn_items_asc(
        &self,
        agent: &AgentKey,
        turn: u64,
        after: u64,
        limit: u32,
    ) -> Result<Vec<Item>, StoreError> {
        const SQL: &str = concat!(
            "SELECT ",
            item_columns!(),
            " FROM items WHERE origin_host = ?1 AND agent_id = ?2 \
             AND turn = ?3 AND position > ?4 ORDER BY position LIMIT ?5"
        );
        self.query_items(
            SQL,
            params![agent.host, agent.agent, signed(turn), signed(after), limit],
        )
    }

    fn query_turns(
        &self,
        sql: &str,
        params: impl rusqlite::Params,
    ) -> Result<Vec<Turn>, StoreError> {
        let mut statement = self.conn.prepare_cached(sql)?;
        let rows = statement
            .query_map(params, turn_row)?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter().map(finish_turn).collect()
    }

    /// Every turn of `agent`, oldest first.
    #[cfg(feature = "explore")]
    pub(crate) fn all_turns(&self, agent: &AgentKey) -> Result<Vec<Turn>, StoreError> {
        const SQL: &str = concat!(
            "SELECT ",
            turn_columns!(),
            " FROM turns WHERE origin_host = ?1 AND agent_id = ?2 ORDER BY turn"
        );
        self.query_turns(SQL, params![agent.host, agent.agent])
    }

    /// Finished turns with items from `floor` up and wholly below `below`
    /// (their last order too), newest first.
    pub(crate) fn finished_turns_desc(
        &self,
        agent: &AgentKey,
        below: u64,
        floor: u64,
        limit: u32,
    ) -> Result<Vec<Turn>, StoreError> {
        const SQL: &str = concat!(
            "SELECT ",
            turn_columns!(),
            " FROM turns WHERE origin_host = ?1 AND agent_id = ?2 \
             AND ended_at_ms IS NOT NULL AND first_position >= ?3 AND first_position < ?4 \
             AND last_position < ?4 ORDER BY first_position DESC LIMIT ?5"
        );
        self.query_turns(
            SQL,
            params![agent.host, agent.agent, signed(floor), signed(below), limit],
        )
    }

    /// Items whose revision is above `revision` and that no finished turn
    /// holds, oldest revision first: what an outline carries as items.
    pub(crate) fn open_items_after(
        &self,
        agent: &AgentKey,
        revision: u64,
        limit: u32,
    ) -> Result<Vec<Item>, StoreError> {
        const SQL: &str = concat!(
            "SELECT ",
            item_columns!(),
            " FROM items WHERE origin_host = ?1 AND agent_id = ?2 \
             AND revision > ?3 AND NOT EXISTS (SELECT 1 FROM turns t \
             WHERE t.origin_host = items.origin_host AND t.agent_id = items.agent_id \
             AND t.turn = items.turn AND t.ended_at_ms IS NOT NULL) \
             ORDER BY revision LIMIT ?4"
        );
        self.query_items(
            SQL,
            params![agent.host, agent.agent, signed(revision), limit],
        )
    }

    /// Turns whose revision is above `revision`, oldest revision first.
    pub(crate) fn turns_after(
        &self,
        agent: &AgentKey,
        revision: u64,
        limit: u32,
    ) -> Result<Vec<Turn>, StoreError> {
        const SQL: &str = concat!(
            "SELECT ",
            turn_columns!(),
            " FROM turns WHERE origin_host = ?1 AND agent_id = ?2 \
             AND revision > ?3 ORDER BY revision LIMIT ?4"
        );
        self.query_turns(
            SQL,
            params![agent.host, agent.agent, signed(revision), limit],
        )
    }

    /// The lowest and highest order of the items stamped with `turn`.
    ///
    /// Uses two `ORDER BY position ... LIMIT 1` subqueries so SQLite resolves
    /// each endpoint with a single seek on `items_by_turn` (`O(log N)`) rather
    /// than scanning every item in the turn to compute `MIN`/`MAX`/`COUNT(*)`.
    pub(crate) fn turn_span(
        &self,
        agent: &AgentKey,
        turn: u64,
    ) -> Result<Option<(u64, u64)>, StoreError> {
        let span: (Option<i64>, Option<i64>) = self
            .conn
            .prepare_cached(
                "SELECT \
                 (SELECT position FROM items \
                  WHERE origin_host = ?1 AND agent_id = ?2 AND turn = ?3 \
                  ORDER BY position ASC LIMIT 1), \
                 (SELECT position FROM items \
                  WHERE origin_host = ?1 AND agent_id = ?2 AND turn = ?3 \
                  ORDER BY position DESC LIMIT 1)",
            )?
            .query_row(params![agent.host, agent.agent, signed(turn)], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?;
        Ok(match span {
            (Some(lowest), Some(highest)) => Some((lowest as u64, highest as u64)),
            _ => None,
        })
    }

    /// The lowest and highest order of the items held stamped with
    /// `turn`, and how many there are; zeros with none.
    pub(crate) fn turn_held(
        &self,
        agent: &AgentKey,
        turn: u64,
    ) -> Result<(u64, u64, u64), StoreError> {
        let held: (Option<i64>, Option<i64>, i64) = self
            .conn
            .prepare_cached(
                "SELECT MIN(position), MAX(position), COUNT(*) FROM items \
                 WHERE origin_host = ?1 AND agent_id = ?2 AND turn = ?3",
            )?
            .query_row(params![agent.host, agent.agent, signed(turn)], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?;
        Ok((
            held.0.unwrap_or(0) as u64,
            held.1.unwrap_or(0) as u64,
            held.2 as u64,
        ))
    }

    /// When the item at `position` happened, if one is held there.
    pub(crate) fn item_at_ms(
        &self,
        agent: &AgentKey,
        position: u64,
    ) -> Result<Option<i64>, StoreError> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT at_ms FROM items WHERE origin_host = ?1 AND agent_id = ?2 \
                 AND position = ?3",
            )?
            .query_row(params![agent.host, agent.agent, signed(position)], |row| {
                row.get(0)
            })
            .optional()?)
    }

    pub(crate) fn max_position(&self, agent: &AgentKey) -> Result<Option<u64>, StoreError> {
        let max: Option<i64> = self
            .conn
            .prepare_cached(
                "SELECT MAX(position) FROM items WHERE origin_host = ?1 AND agent_id = ?2",
            )?
            .query_row(params![agent.host, agent.agent], |row| row.get(0))?;
        Ok(max.map(|position| position as u64))
    }

    /// Items with `min_position <= position < below`, newest first.
    pub(crate) fn items_desc(
        &self,
        agent: &AgentKey,
        below: Option<u64>,
        min_position: u64,
        limit: u32,
    ) -> Result<Vec<Item>, StoreError> {
        const SQL: &str = concat!(
            "SELECT ",
            item_columns!(),
            " FROM items WHERE origin_host = ?1 AND agent_id = ?2 \
             AND position >= ?3 AND position < ?4 ORDER BY position DESC LIMIT ?5"
        );
        let below = below.map_or(i64::MAX, signed);
        self.query_items(
            SQL,
            params![agent.host, agent.agent, signed(min_position), below, limit],
        )
    }

    pub(crate) fn put_delivery(&self, delivery: &Delivery) -> Result<(), StoreError> {
        use wire::child_report::End;
        let (text, ended, outcome, last) = match &delivery.end {
            End::TurnEnded(turn) => (Some(turn.text.clone()), None, Some(turn.outcome), turn.last),
            End::Exited(exited) => (None, exited.ended.clone(), None, false),
        };
        self.conn
            .prepare_cached(
                "INSERT INTO deliveries (child_id, incarnation, turn_id, parent_incarnation, \
                 exited, text, exit_cause, exit_detail, outcome, last, exit_code, exit_signal) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12) \
                 ON CONFLICT (child_id, incarnation, exited, turn_id) DO UPDATE SET \
                 parent_incarnation = excluded.parent_incarnation, text = excluded.text, \
                 exit_cause = excluded.exit_cause, exit_detail = excluded.exit_detail, \
                 outcome = excluded.outcome, last = excluded.last, \
                 exit_code = excluded.exit_code, exit_signal = excluded.exit_signal",
            )?
            .execute(params![
                delivery.child_id,
                delivery.incarnation,
                signed(delivery.turn_id),
                delivery.parent_incarnation,
                i64::from(delivery.is_exit()),
                text,
                ended.as_ref().map(|end| end.cause),
                ended.as_ref().and_then(|end| end.detail.clone()),
                outcome,
                i64::from(last),
                ended.as_ref().and_then(|end| end.exit_code),
                ended.as_ref().and_then(|end| end.signal),
            ])?;
        Ok(())
    }

    pub(crate) fn deliveries(&self) -> Result<Vec<Delivery>, StoreError> {
        let mut statement = self.conn.prepare_cached(
            "SELECT d.child_id, d.incarnation, d.turn_id, IFNULL(a.parent_host, x''), \
             a.parent_id, d.parent_incarnation, d.exited, d.text, d.exit_cause, d.exit_detail, \
             d.outcome, d.last, d.exit_code, d.exit_signal FROM deliveries d JOIN agents a \
             ON a.origin_host = ?1 AND a.agent_id = d.child_id AND a.parent_id IS NOT NULL \
             ORDER BY d.child_id, d.incarnation, d.exited, d.turn_id",
        )?;
        let rows = statement
            .query_map([self.own_host], delivery_row)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub(crate) fn remove_delivery(&self, delivery: &Delivery) -> Result<(), StoreError> {
        self.conn
            .prepare_cached(
                "DELETE FROM deliveries WHERE child_id = ?1 AND incarnation = ?2 AND exited = ?3 \
                 AND turn_id = ?4",
            )?
            .execute(params![
                delivery.child_id,
                delivery.incarnation,
                i64::from(delivery.is_exit()),
                signed(delivery.turn_id)
            ])?;
        Ok(())
    }

    pub(crate) fn put_notification(&self, notification: &Notification) -> Result<(), StoreError> {
        self.conn
            .prepare_cached(
                "INSERT INTO notifications (agent_id, revision, due_at_ms, name, notice) \
                 VALUES (?1, ?2, ?3, ?4, ?5) \
                 ON CONFLICT (agent_id, revision) DO UPDATE SET due_at_ms = excluded.due_at_ms, \
                 name = excluded.name, notice = excluded.notice",
            )?
            .execute(params![
                notification.agent_id,
                signed(notification.revision),
                notification.due_at_ms,
                notification.name,
                notification.notice,
            ])?;
        Ok(())
    }

    pub(crate) fn notifications(&self) -> Result<Vec<Notification>, StoreError> {
        let mut statement = self.conn.prepare_cached(
            "SELECT agent_id, revision, due_at_ms, name, notice FROM notifications \
             ORDER BY agent_id, revision",
        )?;
        let rows = statement
            .query_map([], notification_row)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub(crate) fn remove_notifications(&self, agent_id: &[u8]) -> Result<(), StoreError> {
        self.conn
            .prepare_cached("DELETE FROM notifications WHERE agent_id = ?1")?
            .execute(params![agent_id])?;
        Ok(())
    }

    pub(crate) fn remove_notification(
        &self,
        agent_id: &[u8],
        revision: u64,
    ) -> Result<(), StoreError> {
        self.conn
            .prepare_cached("DELETE FROM notifications WHERE agent_id = ?1 AND revision = ?2")?
            .execute(params![agent_id, signed(revision)])?;
        Ok(())
    }

    pub(crate) fn trusted_hosts(&self) -> Result<Vec<TrustedHost>, StoreError> {
        let mut read = self.conn.prepare_cached(
            "SELECT host_id, pubkey, name, on_account, signed_in, platform, ssh, direct, listed, \
             push_key, paired_at_ms, last_seen_ms, introduced_by, seen, role, started_for \
             FROM trusted_hosts ORDER BY host_id",
        )?;
        let hosts = read
            .query_map([], |row| {
                Ok(TrustedHost {
                    host_id: row.get(0)?,
                    pubkey: row.get(1)?,
                    name: row.get(2)?,
                    on_account: row.get(3)?,
                    signed_in: row.get(4)?,
                    platform: row.get(5)?,
                    ssh: row.get(6)?,
                    direct: row.get(7)?,
                    listed: row.get(8)?,
                    push_key: row.get(9)?,
                    paired_at_ms: row.get(10)?,
                    last_seen_ms: row.get(11)?,
                    introduced_by: row.get(12)?,
                    seen: row.get(13)?,
                    role: row.get(14)?,
                    started_for: row.get(15)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(hosts)
    }

    pub(crate) fn put_trusted_host(&self, host: &TrustedHost) -> Result<(), StoreError> {
        self.conn
            .prepare_cached(
                "INSERT INTO trusted_hosts (host_id, pubkey, name, on_account, \
                 signed_in, platform, ssh, direct, listed, push_key, paired_at_ms, last_seen_ms, \
                 introduced_by, seen, role, started_for) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16) \
                 ON CONFLICT (host_id) DO UPDATE SET pubkey = excluded.pubkey, \
                 name = excluded.name, on_account = excluded.on_account, signed_in = excluded.signed_in, \
                 platform = excluded.platform, ssh = excluded.ssh, direct = excluded.direct, \
                 listed = excluded.listed, push_key = excluded.push_key, \
                 paired_at_ms = excluded.paired_at_ms, last_seen_ms = excluded.last_seen_ms, \
                 introduced_by = excluded.introduced_by, seen = excluded.seen, \
                 role = excluded.role, started_for = excluded.started_for",
            )?
            .execute(params![
                host.host_id,
                host.pubkey,
                host.name,
                host.on_account,
                host.signed_in,
                host.platform,
                host.ssh,
                host.direct,
                host.listed,
                host.push_key,
                host.paired_at_ms,
                host.last_seen_ms,
                host.introduced_by,
                host.seen,
                host.role,
                host.started_for,
            ])?;
        self.remove_known_device(&host.host_id)
    }

    pub(crate) fn set_last_seen(&self, host: &[u8], at_ms: i64) -> Result<(), StoreError> {
        self.conn
            .prepare_cached("UPDATE trusted_hosts SET last_seen_ms = ?2 WHERE host_id = ?1")?
            .execute(params![host, at_ms])?;
        Ok(())
    }

    pub(crate) fn introductions(&self) -> Result<Vec<Introduction>, StoreError> {
        let mut read = self.conn.prepare_cached(
            "SELECT told, about, forget, stored, unpaired_at_ms FROM introductions \
             ORDER BY told, about",
        )?;
        let rows = read
            .query_map([], |row| {
                Ok(Introduction {
                    told: row.get(0)?,
                    about: row.get(1)?,
                    forget: row.get(2)?,
                    stored: row.get(3)?,
                    unpaired_at_ms: row.get(4)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    pub(crate) fn put_introduction(&self, row: &Introduction) -> Result<(), StoreError> {
        self.conn
            .prepare_cached(
                "INSERT INTO introductions \
                 (told, about, forget, stored, unpaired_at_ms) VALUES (?1, ?2, ?3, ?4, ?5) \
                 ON CONFLICT (told, about) DO UPDATE SET \
                 forget = excluded.forget, stored = excluded.stored, \
                 unpaired_at_ms = excluded.unpaired_at_ms",
            )?
            .execute(params![
                row.told,
                row.about,
                row.forget,
                row.stored,
                row.unpaired_at_ms
            ])?;
        Ok(())
    }

    pub(crate) fn remove_introduction(&self, told: &[u8], about: &[u8]) -> Result<(), StoreError> {
        self.conn
            .prepare_cached("DELETE FROM introductions WHERE told = ?1 AND about = ?2")?
            .execute(params![told, about])?;
        Ok(())
    }

    pub(crate) fn known_devices(&self) -> Result<Vec<KnownDevice>, StoreError> {
        let mut read = self.conn.prepare_cached(
            "SELECT host_id, name, platform, ignored FROM known_devices ORDER BY host_id",
        )?;
        let known = read
            .query_map([], |row| {
                Ok(KnownDevice {
                    host_id: row.get(0)?,
                    name: row.get(1)?,
                    platform: row.get(2)?,
                    ignored: row.get(3)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(known)
    }

    pub(crate) fn put_known_device(&self, device: &KnownDevice) -> Result<(), StoreError> {
        self.conn
            .prepare_cached(
                "INSERT INTO known_devices (host_id, name, platform, ignored) \
                 VALUES (?1, ?2, ?3, ?4) \
                 ON CONFLICT (host_id) DO UPDATE SET name = excluded.name, \
                 platform = excluded.platform, ignored = excluded.ignored",
            )?
            .execute(params![
                device.host_id,
                device.name,
                device.platform,
                device.ignored,
            ])?;
        Ok(())
    }

    pub(crate) fn remove_known_device(&self, host: &[u8]) -> Result<(), StoreError> {
        self.conn
            .prepare_cached("DELETE FROM known_devices WHERE host_id = ?1")?
            .execute(params![host])?;
        Ok(())
    }

    pub(crate) fn remove_trusted_host(&self, host: &[u8]) -> Result<(), StoreError> {
        self.conn
            .prepare_cached(
                "INSERT INTO known_devices (host_id, name, platform, ignored) \
                 SELECT host_id, name, platform, 0 FROM trusted_hosts WHERE host_id = ?1 \
                 ON CONFLICT (host_id) DO UPDATE SET \
                 name = excluded.name, platform = excluded.platform, ignored = 0",
            )?
            .execute(params![host])?;
        self.conn
            .prepare_cached("DELETE FROM trusted_hosts WHERE host_id = ?1")?
            .execute(params![host])?;
        self.conn
            .prepare_cached("DELETE FROM hosts WHERE host_id = ?1")?
            .execute(params![host])?;
        self.conn
            .prepare_cached("DELETE FROM host_providers WHERE host_id = ?1")?
            .execute(params![host])?;
        Ok(())
    }

    pub(crate) fn draft(&self, agent_id: &[u8]) -> Result<Option<Vec<u8>>, StoreError> {
        Ok(self
            .conn
            .prepare_cached("SELECT draft FROM drafts WHERE agent_id = ?1")?
            .query_row(params![agent_id], |row| row.get(0))
            .optional()?)
    }

    pub(crate) fn drafted(&self) -> Result<Vec<Vec<u8>>, StoreError> {
        let mut agents = self.conn.prepare_cached("SELECT agent_id FROM drafts")?;
        let agents = agents.query_map([], |row| row.get(0))?;
        Ok(agents.collect::<Result<_, _>>()?)
    }

    pub(crate) fn put_draft(&self, agent_id: &[u8], draft: &[u8]) -> Result<(), StoreError> {
        self.conn
            .prepare_cached(
                "INSERT INTO drafts (agent_id, draft) VALUES (?1, ?2) \
                 ON CONFLICT (agent_id) DO UPDATE SET draft = excluded.draft",
            )?
            .execute(params![agent_id, draft])?;
        Ok(())
    }

    pub(crate) fn delete_draft(&self, agent_id: &[u8]) -> Result<bool, StoreError> {
        Ok(self
            .conn
            .prepare_cached("DELETE FROM drafts WHERE agent_id = ?1")?
            .execute(params![agent_id])?
            > 0)
    }

    pub(crate) fn record_recent_directory(&self, path: &str, at_ms: i64) -> Result<(), StoreError> {
        self.conn
            .prepare_cached(
                "INSERT INTO recent_directories (path, last_used_ms) VALUES (?1, ?2) \
                 ON CONFLICT (path) DO UPDATE SET \
                 last_used_ms = max(last_used_ms, excluded.last_used_ms), removed = 0",
            )?
            .execute(params![path, at_ms])?;
        self.trim_recent_directories()
    }

    pub(crate) fn remove_recent_directory(&self, path: &str, at_ms: i64) -> Result<(), StoreError> {
        self.conn
            .prepare_cached(
                "INSERT INTO recent_directories (path, last_used_ms, removed) VALUES (?1, ?2, 1) \
                 ON CONFLICT (path) DO UPDATE SET \
                 last_used_ms = max(last_used_ms, excluded.last_used_ms), removed = 1",
            )?
            .execute(params![path, at_ms])?;
        self.trim_recent_directories()
    }

    fn trim_recent_directories(&self) -> Result<(), StoreError> {
        self.conn
            .prepare_cached(
                "DELETE FROM recent_directories WHERE path NOT IN \
                 (SELECT path FROM recent_directories ORDER BY last_used_ms DESC, path LIMIT ?1)",
            )?
            .execute(params![crate::RECENT_DIRECTORIES as i64])?;
        Ok(())
    }

    pub(crate) fn recent_directories(&self) -> Result<RecentDirectories, StoreError> {
        let mut read = self.conn.prepare_cached(
            "SELECT path, last_used_ms, removed FROM recent_directories \
             ORDER BY last_used_ms DESC, path",
        )?;
        let mut directories = RecentDirectories::default();
        let mut rows = read.query([])?;
        while let Some(row) = rows.next()? {
            let path = row.get(0)?;
            if row.get(2)? {
                directories.removed.insert(path);
            } else {
                directories.used.push((path, row.get(1)?));
            }
        }
        Ok(directories)
    }

    pub(crate) fn put_tidied_worktree(&self, tidied: &TidiedWorktree) -> Result<(), StoreError> {
        self.conn
            .prepare_cached(
                "INSERT OR REPLACE INTO tidied_worktrees \
                 (path, by_wt, repository, branch, head, interrupted) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?
            .execute(params![
                tidied.path,
                tidied.by_wt,
                tidied.repository,
                tidied.branch,
                tidied.head,
                tidied.interrupted
            ])?;
        Ok(())
    }

    pub(crate) fn remove_tidied_worktree(&self, path: &str) -> Result<(), StoreError> {
        self.conn
            .prepare_cached("DELETE FROM tidied_worktrees WHERE path = ?1")?
            .execute(params![path])?;
        Ok(())
    }

    pub(crate) fn tidied_worktrees(&self) -> Result<Vec<TidiedWorktree>, StoreError> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT path, by_wt, repository, branch, head, interrupted FROM tidied_worktrees \
                 ORDER BY path",
            )?
            .query_map([], |row| {
                Ok(TidiedWorktree {
                    path: row.get(0)?,
                    by_wt: row.get(1)?,
                    repository: row.get(2)?,
                    branch: row.get(3)?,
                    head: row.get(4)?,
                    interrupted: row.get(5)?,
                })
            })?
            .collect::<Result<_, _>>()?)
    }

    pub(crate) fn worktree_offer(&self) -> Result<Option<WorktreeOffer>, StoreError> {
        Ok(self
            .conn
            .prepare_cached("SELECT settled_before_ms, answered FROM worktree_offer")?
            .query_row([], |row| {
                Ok(WorktreeOffer {
                    settled_before_ms: row.get(0)?,
                    answered: row.get(1)?,
                })
            })
            .optional()?)
    }

    pub(crate) fn put_worktree_offer(&self, offer: WorktreeOffer) -> Result<(), StoreError> {
        self.conn
            .prepare_cached(
                "INSERT OR REPLACE INTO worktree_offer (id, settled_before_ms, answered) \
                 VALUES (1, ?1, ?2)",
            )?
            .execute(params![offer.settled_before_ms, offer.answered])?;
        Ok(())
    }

    pub(crate) fn host_generation(&self, host: &[u8]) -> Result<Option<u64>, StoreError> {
        Ok(self
            .conn
            .prepare_cached("SELECT generation FROM hosts WHERE host_id = ?1")?
            .query_row(params![host], |row| row.get::<_, i64>(0))
            .optional()?
            .map(|generation| generation as u64))
    }

    pub(crate) fn set_host_generation(
        &self,
        host: &[u8],
        generation: u64,
    ) -> Result<(), StoreError> {
        self.conn
            .prepare_cached(
                "INSERT INTO hosts (host_id, generation) VALUES (?1, ?2) \
                 ON CONFLICT (host_id) DO UPDATE SET generation = excluded.generation",
            )?
            .execute(params![host, signed(generation)])?;
        Ok(())
    }

    /// The bytes own rows (or replica rows) hold, from the persisted
    /// `item_pools` table maintained by triggers on `items` and `turns`.
    pub(crate) fn pool_bytes(&self, own: bool) -> Result<u64, StoreError> {
        let bytes: i64 = self
            .conn
            .prepare_cached(
                "SELECT IFNULL(SUM(bytes), 0) FROM item_pools \
                 WHERE (origin_host = ?1) = ?2",
            )?
            .query_row(params![self.own_host, own], |row| row.get(0))?;
        Ok(bytes as u64)
    }

    /// The bytes own rows (or replica rows) hold, summed over every row of
    /// `items` and `turns`: what [`Rows::pool_bytes`] must always equal.
    #[cfg(test)]
    pub(crate) fn pool_bytes_counted(&self, own: bool) -> Result<u64, StoreError> {
        const ITEMS_SQL: &str = concat!(
            "SELECT IFNULL(SUM(",
            item_bytes_expr!(),
            "), 0) FROM items WHERE (origin_host = ?1) = ?2"
        );
        const TURNS_SQL: &str = concat!(
            "SELECT IFNULL(SUM(",
            turn_bytes_expr!(),
            "), 0) FROM turns WHERE (origin_host = ?1) = ?2"
        );
        let items: i64 = self
            .conn
            .prepare_cached(ITEMS_SQL)?
            .query_row(params![self.own_host, own], |row| row.get(0))?;
        let turns: i64 = self
            .conn
            .prepare_cached(TURNS_SQL)?
            .query_row(params![self.own_host, own], |row| row.get(0))?;
        Ok((items + turns) as u64)
    }

    /// The agent's held rows: the [`item_bytes_expr!`] and [`turn_bytes_expr!`]
    /// of its items and turns together, and how many items and turns it holds.
    pub(crate) fn agent_bytes(&self, agent: &AgentKey) -> Result<(u64, u64), StoreError> {
        const ITEMS_SQL: &str = concat!(
            "SELECT IFNULL(SUM(",
            item_bytes_expr!(),
            "), 0), COUNT(*) FROM items WHERE origin_host = ?1 AND agent_id = ?2"
        );
        const TURNS_SQL: &str = concat!(
            "SELECT IFNULL(SUM(",
            turn_bytes_expr!(),
            "), 0), COUNT(*) FROM turns WHERE origin_host = ?1 AND agent_id = ?2"
        );
        let (ib, ic): (i64, i64) = self
            .conn
            .prepare_cached(ITEMS_SQL)?
            .query_row(params![agent.host, agent.agent], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?;
        let (tb, tc): (i64, i64) = self
            .conn
            .prepare_cached(TURNS_SQL)?
            .query_row(params![agent.host, agent.agent], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?;
        Ok(((ib + tb) as u64, (ic + tc) as u64))
    }

    /// The agent's held items from `floor` up, oldest first, as retention
    /// weighs them: each one's order, byte cost, and turn.
    pub(crate) fn items_weighed(
        &self,
        agent: &AgentKey,
        floor: u64,
    ) -> Result<Vec<(u64, u64, u64)>, StoreError> {
        const SQL: &str = concat!(
            "SELECT position, ",
            item_bytes_expr!(),
            ", turn FROM items WHERE origin_host = ?1 AND agent_id = ?2 \
             AND position >= ?3 ORDER BY position"
        );
        let mut statement = self.conn.prepare_cached(SQL)?;
        let rows = statement
            .query_map(params![agent.host, agent.agent, signed(floor)], |row| {
                Ok((
                    row.get::<_, i64>(0)? as u64,
                    row.get::<_, i64>(1)? as u64,
                    row.get::<_, i64>(2)? as u64,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Each of the agent's turns, as retention weighs it.
    pub(crate) fn turns_weighed(&self, agent: &AgentKey) -> Result<Vec<WeighedTurn>, StoreError> {
        const SQL: &str = concat!(
            "SELECT turn, IFNULL(first_position, 0), IFNULL(last_position, 0), \
             ended_at_ms IS NOT NULL, ",
            whole_expr!(),
            ", ",
            turn_bytes_expr!(),
            " FROM turns WHERE origin_host = ?1 AND agent_id = ?2 ORDER BY turn"
        );
        let mut statement = self.conn.prepare_cached(SQL)?;
        let rows = statement
            .query_map(params![agent.host, agent.agent], |row| {
                Ok(WeighedTurn {
                    id: row.get::<_, i64>(0)? as u64,
                    first: row.get::<_, i64>(1)? as u64,
                    last: row.get::<_, i64>(2)? as u64,
                    ended: row.get(3)?,
                    whole: row.get(4)?,
                    bytes: row.get::<_, i64>(5)? as u64,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Removes the turns that hold no item from `floor` up: those whose
    /// newest item is below it, and a finished turn with no items that is
    /// not the agent's newest (the newest stays, so the end of the turn
    /// last said is still known).
    pub(crate) fn remove_turns_below(
        &self,
        agent: &AgentKey,
        floor: u64,
    ) -> Result<(), StoreError> {
        self.conn
            .prepare_cached(
                "DELETE FROM turns WHERE origin_host = ?1 AND agent_id = ?2 AND (last_position < ?3 \
                 OR (last_position IS NULL AND ended_at_ms IS NOT NULL AND turn < (SELECT MAX(turn) \
                 FROM turns WHERE origin_host = ?1 AND agent_id = ?2)))",
            )?
            .execute(params![agent.host, agent.agent, signed(floor)])?;
        Ok(())
    }

    /// Removes a turn's items except those keyed in `keep`, in a single SQL
    /// statement without fetching item `text`/`body` blobs. Returns how many
    /// it removed.
    pub(crate) fn keep_of_turn(
        &self,
        agent: &AgentKey,
        turn: u64,
        keep: &[&str],
    ) -> Result<u64, StoreError> {
        if keep.is_empty() {
            let removed = self
                .conn
                .prepare_cached(
                    "DELETE FROM items WHERE origin_host = ?1 AND agent_id = ?2 AND turn = ?3",
                )?
                .execute(params![agent.host, agent.agent, signed(turn)])?;
            return Ok(removed as u64);
        }
        if keep.len() <= 512 {
            let mut sql = String::with_capacity(96 + keep.len() * 2);
            sql.push_str(
                "DELETE FROM items WHERE origin_host = ?1 AND agent_id = ?2 AND turn = ?3 \
                 AND key NOT IN (",
            );
            for i in 0..keep.len() {
                if i > 0 {
                    sql.push(',');
                }
                sql.push('?');
            }
            sql.push(')');
            let turn_signed = signed(turn);
            let mut args: Vec<&dyn rusqlite::ToSql> = Vec::with_capacity(3 + keep.len());
            args.push(&agent.host);
            args.push(&agent.agent);
            args.push(&turn_signed);
            for key in keep {
                args.push(key);
            }
            let removed = self.conn.prepare(&sql)?.execute(args.as_slice())?;
            return Ok(removed as u64);
        }
        // Fallback for abnormally huge keep lists: fetch ONLY keys, never blobs.
        let keep_set: std::collections::HashSet<&str> = keep.iter().copied().collect();
        let keys: Vec<String> = self
            .conn
            .prepare_cached(
                "SELECT key FROM items WHERE origin_host = ?1 AND agent_id = ?2 AND turn = ?3",
            )?
            .query_map(params![agent.host, agent.agent, signed(turn)], |row| {
                row.get(0)
            })?
            .collect::<Result<_, _>>()?;
        let mut delete = self.conn.prepare_cached(
            "DELETE FROM items WHERE origin_host = ?1 AND agent_id = ?2 AND key = ?3",
        )?;
        let mut removed = 0u64;
        for key in keys {
            if !keep_set.contains(key.as_str()) {
                removed += delete.execute(params![agent.host, agent.agent, key])? as u64;
            }
        }
        Ok(removed)
    }

    /// Removes the items of every turn not held finished: what a copy heard
    /// of a turn while it ran, which may have changed since.
    pub(crate) fn remove_unfinished_items(&self, agent: &AgentKey) -> Result<(), StoreError> {
        self.conn
            .prepare_cached(
                "DELETE FROM items WHERE origin_host = ?1 AND agent_id = ?2 AND turn != 0 \
                 AND NOT EXISTS (SELECT 1 FROM turns t WHERE t.origin_host = items.origin_host \
                 AND t.agent_id = items.agent_id AND t.turn = items.turn \
                 AND t.ended_at_ms IS NOT NULL)",
            )?
            .execute(params![agent.host, agent.agent])?;
        Ok(())
    }

    /// Removes the records of the turns that have not ended.
    pub(crate) fn remove_unfinished_turns(&self, agent: &AgentKey) -> Result<(), StoreError> {
        self.conn
            .prepare_cached(
                "DELETE FROM turns WHERE origin_host = ?1 AND agent_id = ?2 \
                 AND ended_at_ms IS NULL",
            )?
            .execute(params![agent.host, agent.agent])?;
        Ok(())
    }

    pub(crate) fn remove_items_below(
        &self,
        agent: &AgentKey,
        position: u64,
    ) -> Result<(), StoreError> {
        self.conn
            .prepare_cached(
                "DELETE FROM items WHERE origin_host = ?1 AND agent_id = ?2 AND position < ?3",
            )?
            .execute(params![agent.host, agent.agent, signed(position)])?;
        Ok(())
    }

    /// Removes every item the agent holds.
    pub(crate) fn remove_items(&self, agent: &AgentKey) -> Result<(), StoreError> {
        self.conn
            .prepare_cached("DELETE FROM items WHERE origin_host = ?1 AND agent_id = ?2")?
            .execute(params![agent.host, agent.agent])?;
        Ok(())
    }

    /// Removes every turn the agent holds.
    pub(crate) fn remove_turns(&self, agent: &AgentKey) -> Result<(), StoreError> {
        self.conn
            .prepare_cached("DELETE FROM turns WHERE origin_host = ?1 AND agent_id = ?2")?
            .execute(params![agent.host, agent.agent])?;
        Ok(())
    }
}

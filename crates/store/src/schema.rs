//! The store's schema, as the migrations that make it.
//!
//! A store is made and changed by one ordered list of SQL texts. Opening a
//! file runs the entries it has not had, in one transaction, and stamps it
//! with how many it now holds, so a change to the schema reaches every store
//! the next time amux starts.
//!
//! To change the schema, append an entry to [`MIGRATIONS`]. Two rules keep
//! every build able to open every store:
//!
//! - An entry only adds: a table, an index, or a column that is nullable or
//!   has a default. It may fill what it added. Nothing is dropped, renamed
//!   or retyped, so a build from before the entry still reads and writes
//!   the file, which is what a rollback to the previous release does.
//! - An entry that a release shipped never changes. A store that ran it is
//!   never given it again.
//!
//! `just store-check` holds both against the latest release. Code that reads
//! a column an entry added takes its default, or NULL, to mean what builds
//! before the entry did: a row an older build wrote after the entry ran
//! holds nothing else.

/// How many migrations this build knows: the stamp it leaves in the
/// `user_version` of a store it made or brought up to date.
pub const SCHEMA_VERSION: u32 = MIGRATIONS.len() as u32;

/// Every migration, oldest first. A store's `user_version` is how many of
/// them it has had.
pub(crate) const MIGRATIONS: &[&str] = &[
    // 1: the store as amux 0.11.0 made it.
    r#"
-- One profile's store: this host's own agents and the replicas it follows.
-- Enum-valued columns hold the wire integer and are never interpreted by
-- the store, so a value this binary does not know is stored and served.
-- Every table is STRICT: a value of the wrong type is refused, not stored.
CREATE TABLE agents (
  origin_host         BLOB    NOT NULL,  -- the host that runs the agent
  agent_id            BLOB    NOT NULL,  -- the agent's id, unique across hosts
  kind                INTEGER NOT NULL,  -- amux.v1.Kind
  provider            TEXT    NOT NULL,  -- the provider id: claude, codex, or an ACP agent's
  name                TEXT    NOT NULL,  -- every agent has one: given, or chosen by the daemon
  folder              TEXT    NOT NULL,  -- where the agent was started, a canonical path on its host
  parent_host         BLOB,              -- the parent's host and id, when it has one
  parent_id           BLOB,
  started_by_host     BLOB,              -- the agent that started this one with no parent, when an agent did
  started_by_id       BLOB,
  lifecycle           INTEGER NOT NULL,  -- amux.v1.Lifecycle
  exit_cause          INTEGER NOT NULL DEFAULT 0, -- amux.v1.ExitCause; 0 while live or unknown
  exit_detail         TEXT,              -- the cause's own words, when it has any
  exit_code           INTEGER,           -- a provider's own end: its exit code, when it gave one
  exit_signal         INTEGER,           -- a provider's own end: the signal that ended it, when one did
  status              BLOB    NOT NULL,  -- amux.v1.AgentStatus, copied from the newest snapshot, its title apart
  title               TEXT,              -- what a person reads the agent as, when it is not the name; a rename clears it
  snapshot            BLOB,              -- amux.v1.Snapshot, body opaque; carries its revision
  ingest_cursor       INTEGER NOT NULL DEFAULT 0, -- own rows: the journal offset committed through
  next_revision       INTEGER NOT NULL DEFAULT 1, -- own rows: the next revision to mint
  source_cursor       INTEGER NOT NULL DEFAULT 0, -- replica rows: the origin revision complete through
  source_generation   INTEGER NOT NULL DEFAULT 0, -- replica rows: the origin generation of the block
  complete_from_order INTEGER,           -- the block runs from here; NULL means all history (own) or no block (replica)
  exhausted           INTEGER NOT NULL DEFAULT 0, -- no older history exists (replica) or retention trimmed it (own)
  marks               BLOB,              -- replica rows: amux.v1.Marks, every item a person sent; NULL until told
  owes_report         INTEGER NOT NULL DEFAULT 0, -- own rows: the incarnation has not sent its parent its last report
  created_at_ms       INTEGER NOT NULL,  -- when the agent was created, on its origin's clock
  incarnation         INTEGER NOT NULL,  -- the agent's spec.<n>, counting resumes from 1
  -- The newest incarnation of the parent the agent's host heard from the
  -- parent itself, on the create and on each message, input or resume it
  -- sent since: its reports are for it, and a parent waits only for the
  -- children it engaged in its current run. An own row's only rises; a
  -- replica's is its origin's. 0 with no parent.
  parent_incarnation  INTEGER NOT NULL DEFAULT 0,
  descendants         INTEGER NOT NULL DEFAULT 0, -- live agents below this one: own rows counted here, replicas as their origin counts
  filing              INTEGER NOT NULL DEFAULT 1, -- amux.v1.Filing: how the person filed the agent, apart from its lifecycle
  filed_at_ms         INTEGER NOT NULL DEFAULT 0, -- when the filing last changed, on the origin's clock; pins list in this order
  name_given          INTEGER NOT NULL DEFAULT 0, -- a person or a parent chose the name
  unseen_turn         INTEGER NOT NULL DEFAULT 0, -- newest finished turn the person has not seen, by turn id; 0 for none
  unseen_failed       INTEGER NOT NULL DEFAULT 0, -- 1: that turn failed or was cut short
  native              BLOB,              -- amux.v1.NativeChild: set on a provider subagent; NULL on an agent amux started
  review              BLOB,              -- amux.v1.AgentReview: what the row says of its person's review; NULL without one
  creating            INTEGER NOT NULL DEFAULT 0, -- own rows: workspace is still being made
  run_incarnation     INTEGER,           -- own rows: the incarnation the current run began at
  -- What the row says to everyone under each experiment, version to encoded
  -- message, as its origin wrote it: an own row's, written by the
  -- experiments this host runs, and a replica's, replaced whole from its
  -- origin's row whatever this host runs. NULL holds none.
  experimental        BLOB,
  PRIMARY KEY (origin_host, agent_id)
) STRICT;
CREATE INDEX agents_by_parent ON agents (parent_host, parent_id);
CREATE INDEX agents_by_id ON agents (agent_id);
CREATE INDEX agents_by_name ON agents (name, origin_host, agent_id);

-- A child's reports owed to its parent, kept until delivered.
CREATE TABLE deliveries (
  child_id            BLOB    NOT NULL,  -- the own agent whose turn or incarnation ended
  incarnation         INTEGER NOT NULL,  -- the child's incarnation that ended it
  turn_id             INTEGER NOT NULL,  -- the turn that ended; 0 for an exit report
  parent_incarnation  INTEGER NOT NULL,  -- the parent's the report is for: the child row's parent_incarnation when it was written
  exited              INTEGER NOT NULL,  -- 1: the incarnation exited without a turn end; 0: a turn ended
  text                TEXT,              -- turn: the child's last message
  exit_cause          INTEGER,           -- exit: amux.v1.ExitCause, how the incarnation ended
  exit_detail         TEXT,              -- exit: the cause's own words, when it has any
  exit_code           INTEGER,           -- exit: a provider's own end's exit code, when it gave one
  exit_signal         INTEGER,           -- exit: the signal that ended the provider, when one did
  outcome             INTEGER,           -- turn: amux.v1.TurnOutcome, how the turn ended
  last                INTEGER NOT NULL DEFAULT 0, -- turn: it was the incarnation's last (an exit report always is)
  PRIMARY KEY (child_id, incarnation, exited, turn_id)
) STRICT;

-- A notice owed to the person, keyed by the revision that raised it.
CREATE TABLE notifications (
  agent_id            BLOB    NOT NULL,  -- the own agent that wants the person
  revision            INTEGER NOT NULL,  -- the revision that raised it
  due_at_ms           INTEGER NOT NULL,  -- sent no earlier, so an answer at the desk cancels it
  name                TEXT    NOT NULL,  -- the agent's name when it was raised
  notice              BLOB    NOT NULL,  -- amux.v1.Notice
  PRIMARY KEY (agent_id, revision)
) STRICT;

-- The generation last seen from each origin; bumped only after that
-- host's unclean reboot.
CREATE TABLE hosts (
  host_id             BLOB    PRIMARY KEY, -- a paired host, never this one
  generation          INTEGER NOT NULL   -- the generation its inventory last reported
) STRICT;

-- The hosts this profile is paired with: each one's pinned key, its name,
-- how it was last reached and what it last said of itself.
CREATE TABLE trusted_hosts (
  host_id             BLOB    PRIMARY KEY, -- a paired host, never this one
  pubkey              BLOB    NOT NULL,  -- its pinned ML-DSA-65 key
  name                TEXT    NOT NULL,  -- what it is called here
  on_account          INTEGER NOT NULL,  -- the account's relay reaches it
  signed_in           INTEGER,           -- NULL: the host never said
  platform            INTEGER NOT NULL,  -- amux.v1.Platform, last it said one
  ssh                 TEXT,              -- the SSH destination it paired at, when it paired that way
  direct              TEXT    NOT NULL,  -- JSON: the addresses it last answered at directly
  listed              TEXT    NOT NULL,  -- JSON: every address it last listed, with where each came from
  push_key            BLOB,              -- the public key notifications are sealed to: it wants them
  paired_at_ms        INTEGER NOT NULL DEFAULT 0, -- 0: paired before amux kept it
  last_seen_ms        INTEGER,           -- when a link of its own was last up; NULL: never since it was paired
  introduced_by       BLOB,              -- the host that introduced it, when one did
  seen                INTEGER NOT NULL DEFAULT 1 -- a person has looked at the list since it was introduced
) STRICT;

-- Hosts this profile is not paired with and still knows something of: the
-- person looked at the list while it was new there, or ignores it.
CREATE TABLE known_devices (
  host_id             BLOB    PRIMARY KEY, -- never a paired host
  name                TEXT    NOT NULL,  -- what it last called itself
  platform            INTEGER NOT NULL,  -- amux.v1.Platform, last it said one
  ignored             INTEGER NOT NULL   -- 1: not offered, and its asks are declined
) STRICT;

-- What this host has still to tell a paired host about another of the
-- person's: to pair with it, or to forget it. One row for each told and
-- about, so a newer word replaces an older one.
CREATE TABLE introductions (
  told                BLOB    NOT NULL,  -- the paired host to tell
  about               BLOB    NOT NULL,  -- the host it is told of
  forget              INTEGER NOT NULL,  -- 0: pair with it; 1: forget it
  stored              INTEGER,           -- NULL: not told yet. 1: it stored the key on our word; 0: it was paired already. Kept until the other half is told
  unpaired_at_ms      INTEGER,           -- when the person unpaired the one to forget. NULL: an introduction taken back
  PRIMARY KEY (told, about)
) STRICT;

-- An unsent draft per agent, kept for this machine's clients.
CREATE TABLE drafts (
  agent_id            BLOB    PRIMARY KEY,
  draft               BLOB    NOT NULL   -- amux.v1.Draft
) STRICT;

-- The directories agents were started in, newest first, outliving the
-- agents that used them. A folder its person took off the recent ones is
-- kept, marked, until an agent starts there again: the Claude Code and
-- Codex sessions the host also offers folders from would otherwise bring
-- it back. `last_used_ms` is then when it was taken off.
CREATE TABLE recent_directories (
  path                TEXT    PRIMARY KEY,
  last_used_ms        INTEGER NOT NULL,
  removed             INTEGER NOT NULL DEFAULT 0
) STRICT;
CREATE INDEX recent_directories_by_use ON recent_directories (last_used_ms DESC, path);

-- The provider accounts this host knows: what its providers are signed in
-- to, and what its agents ran on.
CREATE TABLE accounts (
  key                 BLOB    PRIMARY KEY, -- amux.v1.AccountOnHost.key
  provider            TEXT    NOT NULL,  -- the provider id
  account             BLOB    NOT NULL,  -- amux.v1.ProviderAccount
  limits              BLOB,              -- amux.v1.Limits, the newest word on each window; NULL until one is heard
  current             INTEGER NOT NULL   -- the provider is signed in to it on this host
) STRICT;

-- What this host's own agents used, by quarter of an hour.
CREATE TABLE activity (
  stretch             INTEGER NOT NULL,  -- the quarter of an hour, counted from the epoch
  agent_id            BLOB    NOT NULL,  -- the own agent, which may be gone from agents
  account             BLOB    NOT NULL,  -- accounts.key
  model               TEXT    NOT NULL,  -- the provider's id for the model; empty on the row that holds the time worked
  input               INTEGER NOT NULL,  -- tokens, neither read from the provider's cache nor written to it
  cache_read          INTEGER NOT NULL,
  cache_write         INTEGER NOT NULL,
  output              INTEGER NOT NULL,  -- reasoning included
  reasoning           INTEGER NOT NULL,
  work_ms             INTEGER NOT NULL,  -- how long the turns that ended in it had run
  cost_micros         INTEGER,           -- the provider's word on what it cost, in millionths of a dollar; NULL where it gave none
  PRIMARY KEY (stretch, agent_id, account, model)
) STRICT, WITHOUT ROWID;

-- The agents activity is filed under, as they were last known: they outlive
-- their rows in agents.
CREATE TABLE activity_agents (
  agent_id            BLOB    PRIMARY KEY,
  provider            TEXT    NOT NULL,
  name                TEXT    NOT NULL,  -- what a person read it as
  repository          TEXT    NOT NULL   -- its checkout's remote, else the folder it was started in
) STRICT;

-- What each paired host last said its providers offer, shown until it says
-- more.
CREATE TABLE host_providers (
  host_id             BLOB    PRIMARY KEY, -- a paired host, never this one
  providers           BLOB    NOT NULL   -- amux.v1.HostEntry holding providers alone
) STRICT;

-- Items: full state per key, newest revision only.
CREATE TABLE items (
  origin_host         BLOB    NOT NULL,  -- the agent's row this item belongs to
  agent_id            BLOB    NOT NULL,
  key                 TEXT    NOT NULL,  -- the interpreter's key
  position            INTEGER NOT NULL,  -- the wire `order`: once per key, in arrival order
  revision            INTEGER NOT NULL,  -- on every upsert
  at_ms               INTEGER NOT NULL,  -- when it happened, from the envelope
  input_id            BLOB,              -- the prompt or message this item reflects, when any
  text                TEXT    NOT NULL DEFAULT '', -- the one appendable field
  kind                INTEGER NOT NULL,  -- amux.v1.Kind: which per-kind body this is
  attachments         BLOB,              -- amux.v1.Attachment list, length-delimited
  body                BLOB    NOT NULL,  -- the per-kind item, opaque
  turn                INTEGER NOT NULL DEFAULT 0, -- the turn it was first committed in; 0 between turns
  from_person         INTEGER NOT NULL DEFAULT 0, -- 1: a person sent these words, kept from the first commit
  PRIMARY KEY (origin_host, agent_id, key)
) STRICT;
CREATE UNIQUE INDEX items_by_position ON items (origin_host, agent_id, position);
CREATE INDEX items_by_revision ON items (origin_host, agent_id, revision);
CREATE INDEX items_by_input ON items (origin_host, agent_id, input_id) WHERE input_id IS NOT NULL;
CREATE INDEX items_by_turn ON items (origin_host, agent_id, turn, position);
CREATE INDEX items_from_person ON items (origin_host, agent_id, position) WHERE from_person = 1;

-- One row per turn of an agent the store holds, own or replica: one
-- stretch of the provider's work, as its interpreter stated it. A turn's
-- items begin at first_position, and a finished turn's are the orders
-- first_position through last_position. A finished turn never changes
-- after its end is written.
CREATE TABLE turns (
  origin_host         BLOB    NOT NULL,
  agent_id            BLOB    NOT NULL,
  turn                INTEGER NOT NULL,  -- the interpreter's id, from 1
  revision            INTEGER NOT NULL,  -- the origin's revision of its newest write
  first_position      INTEGER,           -- its first item's order; NULL until it has one
  last_position       INTEGER,           -- its last item's order; NULL until it ends
  started_at_ms       INTEGER NOT NULL,
  ended_at_ms         INTEGER,           -- NULL while unfinished
  outcome             INTEGER NOT NULL DEFAULT 0, -- amux.v1.TurnOutcome
  opened_by           BLOB,              -- item keys, length-delimited, oldest first
  steers              BLOB,              -- item keys, length-delimited, oldest first
  answer              BLOB,              -- item keys, length-delimited, oldest first
  body                BLOB,              -- amux.v1.TurnBody, opaque
  exit_cause          INTEGER,           -- ended exited: amux.v1.ExitCause of the incarnation it went with
  exit_detail         TEXT,              -- ended exited: the cause's own words, when it has any
  exit_code           INTEGER,           -- ended exited: the provider's exit code, when it gave one
  exit_signal         INTEGER,           -- ended exited: the signal that ended the provider, when one did
  PRIMARY KEY (origin_host, agent_id, turn)
) STRICT;
CREATE INDEX turns_by_position ON turns (origin_host, agent_id, first_position);
CREATE INDEX turns_by_revision ON turns (origin_host, agent_id, revision);
CREATE INDEX turns_unfinished ON turns (origin_host, agent_id) WHERE ended_at_ms IS NULL;

-- A person's review of an own agent's changes, at most one for each: round
-- by round on snapshots of its working tree, commits kept in a git store in
-- the agent's directory.
CREATE TABLE reviews (
  id                  BLOB    PRIMARY KEY, -- made when the review began; a review started over has a new one
  agent_id            BLOB    NOT NULL UNIQUE, -- one of this host's own agents
  base_branch         TEXT    NOT NULL,  -- the branch its changes are compared with
  began_at            TEXT    NOT NULL,  -- the commit HEAD was at when it began; empty before the first commit
  common_dir          TEXT    NOT NULL,  -- the repository's common git directory
  created_ms          INTEGER NOT NULL
) STRICT;
CREATE TABLE review_snapshots (
  review_id           BLOB    NOT NULL,
  snapshot            TEXT    NOT NULL,  -- the snapshot's commit
  base_commit         TEXT    NOT NULL,  -- the commit its all changes run from, as found when it was taken
  base_name           TEXT    NOT NULL,  -- the base branch as a summary names it, found with base_commit
  taken_ms            INTEGER NOT NULL,
  omitted             BLOB    NOT NULL,  -- the paths left out for their size, each ended by a NUL
  merging             INTEGER NOT NULL,  -- a merge or rebase was under way when it was taken
  PRIMARY KEY (review_id, snapshot)
) STRICT;
CREATE TABLE review_bases (
  review_id           BLOB    NOT NULL,
  snapshot            TEXT    NOT NULL,  -- a snapshot the review keeps
  base_commit         TEXT    NOT NULL,  -- a commit a summary showed it against, its current base among them
  PRIMARY KEY (review_id, snapshot, base_commit)
) STRICT;
CREATE TABLE review_rounds (
  review_id           BLOB    NOT NULL,
  n                   INTEGER NOT NULL,  -- from 1, in the order the agent took them
  snapshot            TEXT    NOT NULL,  -- the snapshot the sent text was written on
  base_commit         TEXT    NOT NULL,  -- the commit that snapshot was shown against then
  input_id            BLOB    NOT NULL,  -- the input the agent took that closed it
  sent_ms             INTEGER NOT NULL,
  PRIMARY KEY (review_id, n)
) STRICT;
CREATE TABLE review_comments (
  id                  BLOB    PRIMARY KEY, -- made by the client that wrote it
  review_id           BLOB    NOT NULL,
  anchor_commit       TEXT    NOT NULL,  -- the commit that holds the lines
  path                TEXT    NOT NULL,  -- from the repository's top folder
  start_line          INTEGER NOT NULL,  -- from 1, both ends included; zero to zero is the whole file
  end_line            INTEGER NOT NULL,
  text                TEXT    NOT NULL,
  snippet             BLOB    NOT NULL,  -- amux.v1.ReviewLine, each length-delimited
  scope               BLOB    NOT NULL,  -- amux.v1.ReviewDefinition, each length-delimited
  round               INTEGER,           -- the round it was sent in; NULL while a draft
  revision            INTEGER NOT NULL,  -- from 1, up by one each time a person puts it
  sent_revision       INTEGER,           -- the revision the agent took it at; NULL while a draft
  updated_ms          INTEGER NOT NULL
) STRICT;
CREATE INDEX review_comments_by_review ON review_comments (review_id);
-- The files marked read, as the latest snapshot holds them: a snapshot
-- holding a file's content changed takes its mark away.
CREATE TABLE review_read_files (
  review_id           BLOB    NOT NULL,
  path                TEXT    NOT NULL,  -- from the repository's top folder
  content             TEXT    NOT NULL,  -- the object id it was read at; empty when the snapshot holds no such file
  PRIMARY KEY (review_id, path)
) STRICT;

-- Running byte totals of held items and turns per origin host, maintained by
-- triggers on `items` and `turns` so retention reads O(hosts) rows and
-- opening a store needs no full-table scan.
CREATE TABLE item_pools (
  origin_host         BLOB    PRIMARY KEY,
  bytes               INTEGER NOT NULL
) STRICT;

CREATE TRIGGER item_pools_insert AFTER INSERT ON items BEGIN
  INSERT INTO item_pools (origin_host, bytes) VALUES (
    NEW.origin_host,
    length(CAST(NEW.key AS BLOB)) + length(CAST(NEW.text AS BLOB))
      + length(NEW.body) + IFNULL(length(NEW.attachments), 0)
      + IFNULL(length(NEW.input_id), 0) + 4 + 48
  )
  ON CONFLICT (origin_host) DO UPDATE SET bytes = bytes + excluded.bytes;
END;

CREATE TRIGGER item_pools_update AFTER UPDATE ON items
WHEN NEW.origin_host = OLD.origin_host
BEGIN
  UPDATE item_pools SET bytes = bytes + (
    length(CAST(NEW.key AS BLOB)) + length(CAST(NEW.text AS BLOB))
      + length(NEW.body) + IFNULL(length(NEW.attachments), 0)
      + IFNULL(length(NEW.input_id), 0)
    - length(CAST(OLD.key AS BLOB)) - length(CAST(OLD.text AS BLOB))
      - length(OLD.body) - IFNULL(length(OLD.attachments), 0)
      - IFNULL(length(OLD.input_id), 0)
  ) WHERE origin_host = NEW.origin_host;
END;

CREATE TRIGGER item_pools_update_host AFTER UPDATE ON items
WHEN NEW.origin_host != OLD.origin_host
BEGIN
  UPDATE item_pools SET bytes = bytes - (
    length(CAST(OLD.key AS BLOB)) + length(CAST(OLD.text AS BLOB))
      + length(OLD.body) + IFNULL(length(OLD.attachments), 0)
      + IFNULL(length(OLD.input_id), 0) + 4 + 48
  ) WHERE origin_host = OLD.origin_host;
  INSERT INTO item_pools (origin_host, bytes) VALUES (
    NEW.origin_host,
    length(CAST(NEW.key AS BLOB)) + length(CAST(NEW.text AS BLOB))
      + length(NEW.body) + IFNULL(length(NEW.attachments), 0)
      + IFNULL(length(NEW.input_id), 0) + 4 + 48
  )
  ON CONFLICT (origin_host) DO UPDATE SET bytes = bytes + excluded.bytes;
END;

CREATE TRIGGER item_pools_delete AFTER DELETE ON items BEGIN
  UPDATE item_pools SET bytes = bytes - (
    length(CAST(OLD.key AS BLOB)) + length(CAST(OLD.text AS BLOB))
      + length(OLD.body) + IFNULL(length(OLD.attachments), 0)
      + IFNULL(length(OLD.input_id), 0) + 4 + 48
  ) WHERE origin_host = OLD.origin_host;
END;

CREATE TRIGGER turn_pools_insert AFTER INSERT ON turns BEGIN
  INSERT INTO item_pools (origin_host, bytes) VALUES (
    NEW.origin_host,
    IFNULL(length(NEW.opened_by), 0) + IFNULL(length(NEW.steers), 0)
      + IFNULL(length(NEW.answer), 0) + IFNULL(length(NEW.body), 0) + 48
  )
  ON CONFLICT (origin_host) DO UPDATE SET bytes = bytes + excluded.bytes;
END;

CREATE TRIGGER turn_pools_update AFTER UPDATE ON turns
WHEN NEW.origin_host = OLD.origin_host
BEGIN
  UPDATE item_pools SET bytes = bytes + (
    IFNULL(length(NEW.opened_by), 0) + IFNULL(length(NEW.steers), 0)
      + IFNULL(length(NEW.answer), 0) + IFNULL(length(NEW.body), 0)
    - IFNULL(length(OLD.opened_by), 0) - IFNULL(length(OLD.steers), 0)
      - IFNULL(length(OLD.answer), 0) - IFNULL(length(OLD.body), 0)
  ) WHERE origin_host = NEW.origin_host;
END;

CREATE TRIGGER turn_pools_update_host AFTER UPDATE ON turns
WHEN NEW.origin_host != OLD.origin_host
BEGIN
  UPDATE item_pools SET bytes = bytes - (
    IFNULL(length(OLD.opened_by), 0) + IFNULL(length(OLD.steers), 0)
      + IFNULL(length(OLD.answer), 0) + IFNULL(length(OLD.body), 0) + 48
  ) WHERE origin_host = OLD.origin_host;
  INSERT INTO item_pools (origin_host, bytes) VALUES (
    NEW.origin_host,
    IFNULL(length(NEW.opened_by), 0) + IFNULL(length(NEW.steers), 0)
      + IFNULL(length(NEW.answer), 0) + IFNULL(length(NEW.body), 0) + 48
  )
  ON CONFLICT (origin_host) DO UPDATE SET bytes = bytes + excluded.bytes;
END;

CREATE TRIGGER turn_pools_delete AFTER DELETE ON turns BEGIN
  UPDATE item_pools SET bytes = bytes - (
    IFNULL(length(OLD.opened_by), 0) + IFNULL(length(OLD.steers), 0)
      + IFNULL(length(OLD.answer), 0) + IFNULL(length(OLD.body), 0) + 48
  ) WHERE origin_host = OLD.origin_host;
END;
"#,
    // 2: what a turn presented to the person outside its reply. NULL, as in
    // every row from before, is a turn that presented nothing. The pools do
    // not weigh it: it is a few keys, and their triggers stay as they were.
    r#"
ALTER TABLE turns ADD COLUMN presented BLOB; -- item keys, length-delimited, oldest first
"#,
    // 3: what a trusted host is to this one, where 0, as in every row from
    // before, is another of the person's own devices; and what an agent waits
    // for its person to allow, which no agent from before does.
    r#"
ALTER TABLE trusted_hosts ADD COLUMN role INTEGER NOT NULL DEFAULT 0; -- 0 a device of the person's, 1 a sandbox, 2 a controller of this one
ALTER TABLE trusted_hosts ADD COLUMN started_for BLOB; -- a sandbox: the host and the id of the agent that asked for it, when one did
ALTER TABLE agents ADD COLUMN approvals BLOB; -- amux.v1.AgentApprovals: what it asked its person to allow; NULL for nothing
ALTER TABLE deliveries ADD COLUMN waits INTEGER NOT NULL DEFAULT 0; -- turn: the child waits for its person, and reports again
"#,
    // 4: what an agent's host brought into the worktree it made for it. NULL,
    // as in every row from before, says nothing of one.
    r#"
ALTER TABLE agents ADD COLUMN worktree BLOB; -- amux.v1.MadeWorktree
"#,
    // 5: what agents in the sandboxes this host controls used, as each sandbox
    // said over the link to it. Apart from this host's own: a sandbox names its
    // agents itself, so what it says may only ever stand in place of what it
    // said before.
    r#"
CREATE TABLE sandbox_activity (
  sandbox             BLOB    NOT NULL,  -- the host id of the sandbox, which may be gone
  stretch             INTEGER NOT NULL,  -- these are as in activity
  agent_id            BLOB    NOT NULL,
  account             BLOB    NOT NULL,
  model               TEXT    NOT NULL,
  input               INTEGER NOT NULL,
  cache_read          INTEGER NOT NULL,
  cache_write         INTEGER NOT NULL,
  output              INTEGER NOT NULL,
  reasoning           INTEGER NOT NULL,
  work_ms             INTEGER NOT NULL,
  cost_micros         INTEGER,
  PRIMARY KEY (sandbox, stretch, agent_id, account, model)
) STRICT, WITHOUT ROWID;

CREATE TABLE sandbox_activity_agents (
  sandbox             BLOB    NOT NULL,
  agent_id            BLOB    NOT NULL,
  provider            TEXT    NOT NULL,
  name                TEXT    NOT NULL,
  repository          TEXT    NOT NULL,
  PRIMARY KEY (sandbox, agent_id)
) STRICT, WITHOUT ROWID;
"#,
];

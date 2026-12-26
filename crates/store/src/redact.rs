//! A store file made fit for a dump: every value that may carry content
//! redacted in place, and the file rebuilt so nothing it replaced stays in
//! a free page.
//!
//! The store decodes no agent's bodies and knows no redaction rules, so the
//! caller brings a [`Redactor`]; the store only says which values are
//! which, each text by the name of the field it is. Ids, cursors,
//! revisions, orders and enumerations are kept, so the copy reads, and
//! serves, as the original does. The daemon's core walks its own checkpoint
//! and recorded inputs through the same redactor.

use std::path::Path;

use prost::Message as _;
use rusqlite::{Connection, OptionalExtension as _, params};

use crate::{AgentKey, Item, Snapshot, StoreError, decode_attachments, encode_attachments};

/// What a dump's redaction does to a store's and a core's values.
pub trait Redactor {
    /// The text held in `field` of `holder`, the short name of the type or
    /// table that holds it (`Agent`), or empty when nothing names one.
    fn text(&self, holder: &str, field: &str, text: &str) -> String;
    /// An encoded protocol message, by its full name (`amux.v1.Item`),
    /// redacted and encoded again.
    fn message(&self, name: &str, bytes: &[u8]) -> Vec<u8>;
    /// A blob's hash, which is the hash of a person's file.
    fn hash(&self, bytes: &[u8]) -> Vec<u8>;
}

/// `message` through the redactor as the message it is; one that no longer
/// decodes is its default.
fn redacted<M: prost::Message + prost::Name + Default>(redactor: &dyn Redactor, message: &M) -> M {
    M::decode(
        redactor
            .message(&M::full_name(), &message.encode_to_vec())
            .as_slice(),
    )
    .unwrap_or_default()
}

/// Redacts the store file at `path`, which nothing else has open: the
/// rows' names, directories, texts, details, snapshots, git states, item
/// bodies and attachments, turn bodies, the owed reports' and notifications' texts, the
/// paired hosts' names and SSH destinations, the drafts, the recent
/// directories, the worktrees removed once settled, the provider accounts
/// and the agents activity is filed under. Reviews are deleted, experiments' tables are dropped and the rows' experimental
/// entries cleared.
/// The file is left in rollback mode, with no WAL beside it. Returns each
/// row's agent with its ingest cursor, the journal offset its commits
/// reach.
pub fn redact_file(
    path: &Path,
    redactor: &dyn Redactor,
) -> Result<Vec<(AgentKey, u64)>, StoreError> {
    let mut conn = Connection::open(path)?;
    conn.pragma_update(None, "journal_mode", "DELETE")?;
    conn.pragma_update(None, "secure_delete", true)?;
    let tx = conn.transaction()?;
    agents(&tx, redactor)?;
    items(&tx, redactor)?;
    turns(&tx, redactor)?;
    let text =
        |field: &str, value: Option<String>| value.map(|value| redactor.text("", field, &value));
    {
        let mut read = tx.prepare("SELECT rowid, text, exit_detail FROM deliveries")?;
        let rows = read
            .query_map([], |row| {
                Ok((row.get::<_, i64>(0)?, row.get(1)?, row.get(2)?))
            })?
            .collect::<Result<Vec<(i64, Option<String>, Option<String>)>, _>>()?;
        for (rowid, body, detail) in rows {
            tx.execute(
                "UPDATE deliveries SET text = ?2, exit_detail = ?3 WHERE rowid = ?1",
                params![rowid, text("text", body), text("exit_detail", detail)],
            )?;
        }
        let mut read = tx.prepare("SELECT rowid, name, notice FROM notifications")?;
        let rows = read
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .collect::<Result<Vec<(i64, Option<String>, Vec<u8>)>, _>>()?;
        for (rowid, name, notice) in rows {
            let notice = wire::Notice::decode(notice.as_slice())
                .map_err(|error| StoreError::Corrupt(error.to_string()))?;
            tx.execute(
                "UPDATE notifications SET name = ?2, notice = ?3 WHERE rowid = ?1",
                params![
                    rowid,
                    text("name", name),
                    redacted(redactor, &notice).encode_to_vec()
                ],
            )?;
        }
    }
    hosts_drafts_and_directories(&tx, redactor)?;
    usage(&tx, redactor)?;
    // A review is its person's own words about the files it names, so a dump
    // carries none.
    tx.execute_batch(
        "UPDATE agents SET review = NULL; DELETE FROM review_comments; \
         DELETE FROM review_read_files; DELETE FROM review_rounds; DELETE FROM review_bases; \
         DELETE FROM review_snapshots; DELETE FROM reviews;",
    )?;
    // No experiment says how its rows redact, and none is promised to
    // survive, so a dump carries none.
    crate::experiments::drop_tables(&tx, &[])?;
    tx.commit()?;
    conn.execute_batch("VACUUM")?;
    let mut read = conn.prepare("SELECT origin_host, agent_id, ingest_cursor FROM agents")?;
    let cursors = read
        .query_map([], |row| {
            Ok((
                AgentKey::new(row.get::<_, Vec<u8>>(0)?, row.get::<_, Vec<u8>>(1)?),
                row.get::<_, i64>(2)?.max(0) as u64,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(cursors)
}

fn hosts_drafts_and_directories(
    tx: &rusqlite::Transaction<'_>,
    redactor: &dyn Redactor,
) -> Result<(), StoreError> {
    let mut read = tx.prepare("SELECT host_id, name, ssh FROM trusted_hosts")?;
    let hosts = read
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<Result<Vec<(Vec<u8>, String, Option<String>)>, _>>()?;
    for (host, name, ssh) in hosts {
        tx.execute(
            "UPDATE trusted_hosts SET name = ?2, ssh = ?3, direct = '[]', listed = '[]' \
             WHERE host_id = ?1",
            params![
                host,
                redactor.text("", "host", &name),
                ssh.map(|ssh| redactor.text("", "ssh", &ssh))
            ],
        )?;
    }
    let mut read = tx.prepare("SELECT host_id, name FROM known_devices")?;
    let names = read
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<Vec<(Vec<u8>, String)>, _>>()?;
    for (host, name) in names {
        tx.execute(
            "UPDATE known_devices SET name = ?2 WHERE host_id = ?1",
            params![host, redactor.text("", "host", &name)],
        )?;
    }
    let mut read = tx.prepare("SELECT agent_id, draft FROM drafts")?;
    let drafts = read
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<Vec<(Vec<u8>, Vec<u8>)>, _>>()?;
    for (agent, draft) in drafts {
        tx.execute(
            "UPDATE drafts SET draft = ?2 WHERE agent_id = ?1",
            params![agent, redactor.message("amux.v1.Draft", &draft)],
        )?;
    }
    // A path is its own key, so the redacted rows replace the originals;
    // two paths that redact alike keep the more recent use.
    let mut read = tx.prepare("SELECT path, last_used_ms, removed FROM recent_directories")?;
    let directories = read
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<Result<Vec<(String, i64, bool)>, _>>()?;
    tx.execute("DELETE FROM recent_directories", [])?;
    for (path, used, removed) in directories {
        tx.execute(
            "INSERT INTO recent_directories (path, last_used_ms, removed) VALUES (?1, ?2, ?3) \
             ON CONFLICT (path) DO UPDATE SET \
             last_used_ms = max(last_used_ms, excluded.last_used_ms)",
            params![redactor.text("", "path", &path), used, removed],
        )?;
    }
    let mut read =
        tx.prepare("SELECT rowid, path, repository, branch, head FROM tidied_worktrees")?;
    let tidied = read
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        })?
        .collect::<Result<Vec<(i64, String, String, String, String)>, _>>()?;
    for (rowid, path, repository, branch, head) in tidied {
        tx.execute(
            "UPDATE tidied_worktrees SET path = ?2, repository = ?3, branch = ?4, head = ?5 \
             WHERE rowid = ?1",
            params![
                rowid,
                redactor.text("", "path", &path),
                redactor.text("", "repository", &repository),
                redactor.text("", "branch", &branch),
                redactor.text("", "head", &head)
            ],
        )?;
    }
    Ok(())
}

/// Who the accounts are, what the agents that used them were called, and
/// what the paired hosts said of theirs. An account's key is a hash.
fn usage(tx: &rusqlite::Transaction<'_>, redactor: &dyn Redactor) -> Result<(), StoreError> {
    for (table, column, id, message) in [
        ("accounts", "account", "key", "amux.v1.ProviderAccount"),
        (
            "host_providers",
            "providers",
            "host_id",
            "amux.v1.HostEntry",
        ),
    ] {
        let mut read = tx.prepare(&format!("SELECT {id}, {column} FROM {table}"))?;
        let rows = read
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<Vec<(Vec<u8>, Vec<u8>)>, _>>()?;
        for (key, bytes) in rows {
            tx.execute(
                &format!("UPDATE {table} SET {column} = ?2 WHERE {id} = ?1"),
                params![key, redactor.message(message, &bytes)],
            )?;
        }
    }
    let mut read = tx.prepare("SELECT agent_id, name, repository FROM activity_agents")?;
    let agents = read
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<Result<Vec<(Vec<u8>, String, String)>, _>>()?;
    for (agent, name, repository) in agents {
        tx.execute(
            "UPDATE activity_agents SET name = ?2, repository = ?3 WHERE agent_id = ?1",
            params![
                agent,
                redactor.text("", "name", &name),
                redactor.text("", "path", &repository)
            ],
        )?;
    }
    // A person names their own agent programs; amux's own ids are kept.
    let listed = own_providers_sql();
    tx.execute(
        &format!("UPDATE accounts SET provider = 'custom' WHERE provider NOT IN ({listed})"),
        [],
    )?;
    tx.execute(
        &format!("UPDATE activity_agents SET provider = 'custom' WHERE provider NOT IN ({listed})"),
        [],
    )?;
    Ok(())
}

fn own_providers_sql() -> String {
    wire::agents::PROVIDERS
        .iter()
        .map(|provider| format!("'{}'", provider.id))
        .collect::<Vec<_>>()
        .join(", ")
}

fn agents(tx: &rusqlite::Transaction<'_>, redactor: &dyn Redactor) -> Result<(), StoreError> {
    type Row = (
        i64,
        i32,
        String,
        String,
        Option<String>,
        Vec<u8>,
        Option<Vec<u8>>,
        Option<String>,
    );
    let mut read = tx.prepare(
        "SELECT rowid, kind, name, folder, exit_detail, status, snapshot, title FROM agents",
    )?;
    let rows = read
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
                row.get(7)?,
            ))
        })?
        .collect::<Result<Vec<Row>, _>>()?;
    for (rowid, kind, name, folder, exit_detail, status, snapshot, title) in rows {
        let corrupt = |error: prost::DecodeError| StoreError::Corrupt(error.to_string());
        let mut status = wire::AgentStatus::decode(status.as_slice()).map_err(corrupt)?;
        status.title = title;
        let agent = redacted(
            redactor,
            &wire::Agent {
                kind,
                name,
                folder,
                exit: Some(wire::IncarnationEnd {
                    detail: exit_detail,
                    ..Default::default()
                }),
                status: Some(Box::new(status)),
                ..Default::default()
            },
        );
        let snapshot = snapshot
            .map(|bytes| Snapshot::decode(bytes.as_slice()))
            .transpose()
            .map_err(corrupt)?
            .map(|snapshot| redacted(redactor, &snapshot).encode_to_vec());
        let mut status = agent.status.as_deref().cloned().unwrap_or_default();
        let title = status.title.take();
        // No experiment says how its entries redact, and a workspace's
        // names its folder, so a dump carries none of them.
        tx.execute(
            "UPDATE agents SET name = ?2, folder = ?3, exit_detail = ?4, status = ?5, title = ?6, \
             snapshot = ?7, experimental = NULL WHERE rowid = ?1",
            params![
                rowid,
                agent.name,
                agent.folder,
                agent.exit.as_ref().and_then(|exit| exit.detail.as_deref()),
                status.encode_to_vec(),
                title,
                snapshot,
            ],
        )?;
    }
    // A person names their own agent programs; amux's own ids are kept.
    let listed = own_providers_sql();
    tx.execute(
        &format!("UPDATE agents SET provider = 'custom' WHERE provider NOT IN ({listed})"),
        [],
    )?;
    Ok(())
}

/// A turn's body holds the failure's words, and its exit the words of the
/// end it went with. Its key lists name items by key, which an item's own
/// redaction keeps, so they stay.
fn turns(tx: &rusqlite::Transaction<'_>, redactor: &dyn Redactor) -> Result<(), StoreError> {
    let mut read = tx.prepare(
        "SELECT rowid, body, exit_detail FROM turns \
         WHERE body IS NOT NULL OR exit_detail IS NOT NULL",
    )?;
    let rows = read
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<Result<Vec<(i64, Option<Vec<u8>>, Option<String>)>, _>>()?;
    for (rowid, body, detail) in rows {
        tx.execute(
            "UPDATE turns SET body = ?2, exit_detail = ?3 WHERE rowid = ?1",
            params![
                rowid,
                body.map(|body| redactor.message("amux.v1.TurnBody", &body)),
                detail.map(|detail| redactor.text("", "exit_detail", &detail)),
            ],
        )?;
    }
    Ok(())
}

fn items(tx: &rusqlite::Transaction<'_>, redactor: &dyn Redactor) -> Result<(), StoreError> {
    let mut read = tx.prepare("SELECT rowid FROM items")?;
    let rowids = read
        .query_map([], |row| row.get::<_, i64>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    // One row at a time, so a large store is never held whole.
    for rowid in rowids {
        let Some((kind, key, text, attachments, body)) = tx
            .query_row(
                "SELECT kind, key, text, attachments, body FROM items WHERE rowid = ?1",
                [rowid],
                |row| {
                    Ok((
                        row.get::<_, i32>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, Option<Vec<u8>>>(3)?,
                        row.get::<_, Vec<u8>>(4)?,
                    ))
                },
            )
            .optional()?
        else {
            continue;
        };
        let had_attachments = attachments.is_some();
        let item = Item {
            key,
            text,
            kind,
            body,
            attachments: decode_attachments(attachments.as_deref().unwrap_or_default())?,
            ..Item::default()
        };
        let item = redacted(redactor, &item);
        let attachments = had_attachments.then(|| encode_attachments(&item.attachments));
        tx.execute(
            "UPDATE items SET text = ?2, attachments = ?3, body = ?4 WHERE rowid = ?1",
            params![rowid, item.text, attachments, item.body],
        )?;
    }
    Ok(())
}

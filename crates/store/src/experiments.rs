//! The store tables of experiments, outside the promised migrations, and
//! the clearing of own rows' entries of experiments a host does not run.
//!
//! An experiment's data is never promised: its shape may change in any
//! release, and losing it is the price of shipping it early. So each
//! version of an experiment has tables of its own, declared here rather
//! than in [`MIGRATIONS`](crate::schema), each named with the prefix its
//! version gives (`exp_workspaces_1_` for `workspaces/1`). When the daemon
//! opens a store it creates the tables of the experiments it runs and drops
//! every `exp_` table that does not belong to one of them at the version
//! this build implements. So a new version never reads an old version's
//! rows, switching an experiment off frees its space, and an older build,
//! which knows nothing of `exp_` tables, leaves them alone. No promised
//! migration may name an `exp_` table.
//!
//! Graduating an experiment does not convert its rows: the settled design
//! gets a migration of its own, and the experiment's tables are dropped the
//! next time a store opens, like any version this build does not run.
//!
//! Tables hold a host's own working state, which nobody else reads. What a
//! row says to everyone under an experiment rides on the row instead, in its
//! `experimental` column, so a host with the experiment off still stores and
//! passes on a replica's entries. As the store opens a host clears its own
//! rows of the entries of every version it does not run, since a host speaks
//! only for its own rows; replicas keep what their origins wrote.

use rusqlite::{Connection, TransactionBehavior};

/// One experiment version's tables.
#[derive(Debug)]
pub struct ExperimentTables {
    /// The version whose tables these are, as the settings' registry names
    /// it: `workspaces/1`.
    pub version: &'static str,
    /// Table and index names declared by `schema`, used to skip DDL and write
    /// transactions on open when every table already exists.
    pub names: &'static [&'static str],
    /// The SQL that makes them: `CREATE ... IF NOT EXISTS` statements, each
    /// table and index named with the version's prefix, every table
    /// `STRICT`. Run when a store opens with the experiment on and any
    /// declared table or index is missing.
    pub schema: &'static str,
}

impl ExperimentTables {
    /// The prefix every table of this version carries.
    pub fn prefix(&self) -> String {
        prefix(self.version)
    }
}

/// The table prefix of an experiment version: `exp_<name>_<n>_`.
pub fn prefix(version: &str) -> String {
    format!("exp_{}_", version.replace('/', "_"))
}

/// Every experiment version this build keeps tables for.
pub const EXPERIMENT_TABLES: &[&ExperimentTables] = &[];

/// Makes the tables of the experiment versions in `on` and drops every
/// other `exp_` table, and keeps on the rows of `own_host` only the
/// experimental entries of the versions in `on`, in one transaction. A
/// version in `on` with no tables declared has nothing to make.
pub(crate) fn settle(conn: &mut Connection, own_host: &[u8], on: &[&str]) -> rusqlite::Result<()> {
    settle_with(conn, own_host, on, EXPERIMENT_TABLES)
}

fn settle_with(
    conn: &mut Connection,
    own_host: &[u8],
    on: &[&str],
    declared: &[&ExperimentTables],
) -> rusqlite::Result<()> {
    let kept: Vec<String> = on.iter().map(|version| prefix(version)).collect();
    if settled(conn, own_host, on, &kept, declared)? {
        return Ok(());
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    drop_tables(&tx, &kept)?;
    for tables in declared {
        if on.contains(&tables.version) {
            tx.execute_batch(tables.schema)?;
        }
    }
    keep_own_entries(&tx, own_host, on)?;
    tx.commit()
}

/// Read-only check that every enabled experiment's tables/indexes exist, no
/// disabled `exp_` table remains, and no own-host row carries stale
/// experimental entries. Avoids taking an `IMMEDIATE` write transaction or
/// parsing DDL on already-settled cold opens.
fn settled(
    conn: &Connection,
    own_host: &[u8],
    on: &[&str],
    kept: &[String],
    declared: &[&ExperimentTables],
) -> rusqlite::Result<bool> {
    let existing: Vec<(String, String)> = conn
        .prepare(
            "SELECT type, name FROM sqlite_master \
             WHERE type IN ('table', 'index') AND substr(name, 1, 4) = 'exp_'",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    for (kind, name) in &existing {
        if kind == "table" && !kept.iter().any(|prefix| name.starts_with(prefix.as_str())) {
            return Ok(false);
        }
    }
    for tables in declared {
        if on.contains(&tables.version)
            && !tables
                .names
                .iter()
                .all(|wanted| existing.iter().any(|(_, name)| name == wanted))
        {
            return Ok(false);
        }
    }
    let mut stmt = conn.prepare(
        "SELECT experimental FROM agents \
         WHERE origin_host = ?1 AND experimental IS NOT NULL",
    )?;
    let mut rows = stmt.query([own_host])?;
    while let Some(row) = rows.next()? {
        let column: Vec<u8> = row.get(0)?;
        match crate::rows::decode_experimental(Some(column.as_slice())) {
            Ok(map) if map.keys().all(|version| on.contains(&version.as_str())) => {}
            _ => return Ok(false),
        }
    }
    Ok(true)
}

/// Drops from each of `own_host`'s rows the experimental entries of every
/// version not in `on`; a column that does not decode goes whole, since no
/// experiment's entry is worth failing to open over. Replica rows are left
/// as their origins wrote them.
fn keep_own_entries(conn: &Connection, own_host: &[u8], on: &[&str]) -> rusqlite::Result<()> {
    let held = conn
        .prepare(
            "SELECT rowid, experimental FROM agents \
             WHERE origin_host = ?1 AND experimental IS NOT NULL",
        )?
        .query_map([own_host], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, Vec<u8>>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (rowid, column) in held {
        let kept = match crate::rows::decode_experimental(Some(column.as_slice())) {
            Ok(mut map) => {
                let before = map.len();
                map.retain(|version, _| on.contains(&version.as_str()));
                if map.len() == before {
                    continue;
                }
                crate::rows::encode_experimental(&map)
            }
            Err(_) => None,
        };
        conn.execute(
            "UPDATE agents SET experimental = ?2 WHERE rowid = ?1",
            rusqlite::params![rowid, kept],
        )?;
    }
    Ok(())
}

/// Drops every `exp_` table whose name starts with none of `kept`; its
/// indexes and triggers go with it.
pub(crate) fn drop_tables(conn: &Connection, kept: &[String]) -> rusqlite::Result<()> {
    let names = conn
        .prepare(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND substr(name, 1, 4) = 'exp_'",
        )?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    for name in names {
        if !kept.iter().any(|prefix| name.starts_with(prefix.as_str())) {
            conn.execute_batch(&format!("DROP TABLE \"{}\"", name.replace('"', "\"\"")))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_TABLE: &str = "exp_sample_1_items";
    const SAMPLE: ExperimentTables = ExperimentTables {
        version: "sample/1",
        names: &[SAMPLE_TABLE],
        schema: r#"
CREATE TABLE IF NOT EXISTS exp_sample_1_items (
  id INTEGER PRIMARY KEY
) STRICT;
"#,
    };

    fn exp_tables(conn: &Connection) -> Vec<String> {
        conn.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name LIKE 'exp_%' ORDER BY name")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    }

    #[test]
    fn settle_creates_keeps_and_drops_declared_experiment_tables() {
        let mut store = crate::Sqlite::open_in_memory(b"host").unwrap();
        let declared = [&SAMPLE];
        settle_with(&mut store.conn, b"host", &["sample/1"], &declared).unwrap();
        assert_eq!(exp_tables(&store.conn), [SAMPLE_TABLE]);
        store
            .conn
            .execute("INSERT INTO exp_sample_1_items (id) VALUES (7)", [])
            .unwrap();
        // Settling again with sample/1 keeps its rows.
        settle_with(&mut store.conn, b"host", &["sample/1"], &declared).unwrap();
        let count: i64 = store
            .conn
            .query_row("SELECT count(*) FROM exp_sample_1_items", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 1);
        // Switching it off drops the table.
        settle_with(&mut store.conn, b"host", &[], &declared).unwrap();
        assert!(exp_tables(&store.conn).is_empty());
    }
}

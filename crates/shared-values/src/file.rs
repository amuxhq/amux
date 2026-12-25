//! The list on disk: one table, read whole when it is opened.

use std::path::Path;

use rusqlite::Connection;

use crate::{Entry, List, Stamp};

/// Marks a file as a list of shared values ("amsh").
const APPLICATION_ID: i32 = 0x616d_7368;

const SCHEMA: &str = "
CREATE TABLE shared (
  name     TEXT    PRIMARY KEY NOT NULL,
  value    BLOB,              -- NULL once deleted
  at_ms    INTEGER NOT NULL,  -- when the newest change was made, on the clock of the device that made it
  by_host  BLOB    NOT NULL   -- that device
) STRICT, WITHOUT ROWID;
";

#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error("sqlite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("{0} is not a list of shared values")]
    Foreign(String),
}

/// Why the file refused a change.
pub type WriteError = rusqlite::Error;

/// A [`List`] and the file that keeps it. The list never holds what the file
/// refused.
pub struct SharedFile {
    conn: Connection,
    list: List,
}

impl SharedFile {
    /// Opens the list at `path`, or starts an empty one there.
    pub fn open(path: &Path) -> Result<Self, OpenError> {
        let mut conn = Connection::open(path)?;
        let marked: i32 = conn.pragma_query_value(None, "application_id", |row| row.get(0))?;
        let empty: bool = conn.query_row(
            "SELECT NOT EXISTS (SELECT 1 FROM sqlite_master)",
            [],
            |row| row.get(0),
        )?;
        if marked != APPLICATION_ID && !(marked == 0 && empty) {
            return Err(OpenError::Foreign(path.display().to_string()));
        }
        conn.pragma_update(None, "journal_mode", "WAL")?;
        // Changes are few, and some are made just before what they record: a
        // machine's name is kept before a provider is asked for the machine.
        conn.pragma_update(None, "synchronous", "FULL")?;
        // A deleted value is overwritten, not left in a free page.
        conn.pragma_update(None, "secure_delete", true)?;
        if empty {
            let tx = conn.transaction()?;
            tx.execute_batch(SCHEMA)?;
            tx.pragma_update(None, "application_id", APPLICATION_ID)?;
            tx.commit()?;
        }
        let list = read(&conn)?;
        Ok(Self { conn, list })
    }

    pub fn list(&self) -> &List {
        &self.list
    }

    /// Takes the changes that are news here, all of them or, where the file
    /// refuses, none; the names of those it took.
    pub fn take(&mut self, changes: Vec<(String, Entry)>) -> Result<Vec<String>, WriteError> {
        let mut list = self.list.clone();
        let tx = self.conn.transaction()?;
        let mut taken = Vec::new();
        for (name, entry) in changes {
            if !list.is_news(&name, entry.stamp) {
                continue;
            }
            tx.execute(
                "INSERT OR REPLACE INTO shared (name, value, at_ms, by_host) VALUES (?1, ?2, ?3, ?4)",
                (&name, &entry.value, entry.stamp.at_ms, entry.stamp.host),
            )?;
            list.take(name.clone(), entry);
            taken.push(name);
        }
        tx.commit()?;
        self.list = list;
        Ok(taken)
    }
}

fn read(conn: &Connection) -> Result<List, rusqlite::Error> {
    let mut list = List::default();
    let mut rows = conn.prepare("SELECT name, value, at_ms, by_host FROM shared")?;
    let mut rows = rows.query([])?;
    while let Some(row) = rows.next()? {
        let stamp = Stamp {
            at_ms: row.get(2)?,
            host: row.get(3)?,
        };
        let value = row.get(1)?;
        list.take(row.get(0)?, Entry { stamp, value });
    }
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAC: [u8; 16] = [1; 16];

    /// Deletions included: one forgotten at a restart would let another
    /// device bring the value back.
    #[test]
    fn a_reopened_list_is_the_one_that_was_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shared.sqlite");
        let mut file = SharedFile::open(&path).unwrap();
        for (name, value, at) in [
            ("sign-in/claude", Some("token"), 1),
            ("sign-in/github", Some("token"), 1),
            ("sign-in/github", None, 2),
        ] {
            let value = value.map(|value| value.as_bytes().to_vec());
            let entry = file.list().change(name, value, at, MAC).unwrap().unwrap();
            assert_eq!(file.take(vec![(name.to_owned(), entry)]).unwrap(), [name]);
        }
        let kept = file.list().clone();
        drop(file);
        assert_eq!(SharedFile::open(&path).unwrap().list(), &kept);
        assert_eq!(kept.get("sign-in/github"), None);
        assert!(kept.entry("sign-in/github").is_some());
    }

    #[test]
    fn another_database_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.sqlite");
        let other = Connection::open(&path).unwrap();
        other.execute_batch("CREATE TABLE agents (id);").unwrap();
        drop(other);
        assert!(matches!(
            SharedFile::open(&path),
            Err(OpenError::Foreign(_))
        ));
    }
}

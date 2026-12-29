//! The list of names and values this profile shares with its person's other
//! devices: sign-ins, sandbox provider keys, `.env` files, and what is known
//! of each sandbox and repository.
//!
//! It is a file and a module of its own, apart from the profile's core and
//! store, because a report carries the core's inputs and a copy of the
//! store, and must never carry this. So no value here may be put in a core
//! input, a store row or a log line.
//!
//! [`devices`] decides which devices are given the list; [`sync`] keeps it
//! the same on all of them. [`sign_ins`], [`providers`] and
//! [`files`] get what a person puts in it, and [`sandboxes`] decides what of it a sandbox is given.
//! [`vaults`] keeps what a person saved for their agents to ask for, which only
//! their apps can open.

use std::path::Path;
use std::sync::{Arc, Mutex};

use shared_values::{Entry, List, ListFile, OpenError, TooLarge, WriteError};
use tokio::sync::watch;

use crate::{Clock, HostId};

pub mod devices;
pub mod files;
mod personal;
pub mod providers;
pub mod sandboxes;
pub mod sign_ins;
pub(crate) mod sync;
pub(crate) mod vaults;

/// The file, in the profile's directory.
pub const SHARED: &str = "shared.sqlite";

#[derive(Debug, thiserror::Error)]
pub enum SharedError {
    #[error(transparent)]
    TooLarge(#[from] TooLarge),
    #[error("keeping a shared value: {0}")]
    File(#[from] WriteError),
}

impl SharedError {
    pub fn to_wire(&self) -> wire::Error {
        let code = match self {
            Self::TooLarge(_) => wire::ErrorCode::InvalidArgument,
            Self::File(_) => wire::ErrorCode::Internal,
        };
        wire::Error::new(code, self.to_string())
    }
}

/// Names, each with what it is to hold, or none to delete it.
pub(crate) type Changes = Vec<(String, Option<Vec<u8>>)>;

/// The list, and who is told when it changes.
pub struct Shared {
    own: HostId,
    clock: Arc<dyn Clock>,
    file: Mutex<ListFile>,
    changes: watch::Sender<u64>,
}

impl Shared {
    pub fn open(profile: &Path, own: HostId, clock: Arc<dyn Clock>) -> Result<Self, OpenError> {
        // SQLite opens the file itself, not through std: a deep root's file
        // is handed over in its long form.
        let file = ListFile::open(&os::fs::long_form(&profile.join(SHARED)))?;
        Ok(Self {
            own,
            clock,
            file: Mutex::new(file),
            changes: watch::Sender::new(0),
        })
    }

    pub fn read<T>(&self, read: impl FnOnce(&List) -> T) -> T {
        read(self.file.lock().unwrap().list())
    }

    /// Makes `name` hold `value` on every device; whether that changed it.
    pub fn set(&self, name: &str, value: Vec<u8>) -> Result<bool, SharedError> {
        self.change(name, |_| Some(Some(value)))
    }

    /// Has `change` at the message `name` holds, or at an empty one, with no
    /// other change between reading it and writing it; whether that changed
    /// it. One that is left as it was is not written.
    pub(crate) fn revise<M>(
        &self,
        name: &str,
        change: impl FnOnce(&mut M, &List),
    ) -> Result<bool, SharedError>
    where
        M: prost::Message + Default + Clone + PartialEq,
    {
        self.change(name, |list| {
            let held = list.get(name).and_then(|held| M::decode(held).ok());
            let before = held.unwrap_or_default();
            let mut after = before.clone();
            change(&mut after, list);
            (after != before).then(|| Some(after.encode_to_vec()))
        })
    }

    /// Makes `name` hold `value`, or deletes it with none, where the list is
    /// still as `when` says.
    pub(crate) fn set_when(
        &self,
        name: &str,
        value: Option<Vec<u8>>,
        when: impl FnOnce(&List) -> bool,
    ) -> Result<bool, SharedError> {
        self.change(name, |list| when(list).then_some(value))
    }

    /// Deletes `name` on every device; whether there was anything to delete.
    pub fn delete(&self, name: &str) -> Result<bool, SharedError> {
        self.change(name, |_| Some(None))
    }

    /// `value` answers what `name` is to hold, a deletion, or nothing to leave
    /// it as it is.
    fn change(
        &self,
        name: &str,
        value: impl FnOnce(&List) -> Option<Option<Vec<u8>>>,
    ) -> Result<bool, SharedError> {
        self.change_all(|list| {
            let value = value(list).map(|value| (name.to_owned(), value));
            value.into_iter().collect()
        })
    }

    /// Has each of these names hold its value, or deletes it, as one change;
    /// whether that changed any. What `changes` reads is not changed before
    /// they are.
    pub(crate) fn change_all(
        &self,
        changes: impl FnOnce(&List) -> Changes,
    ) -> Result<bool, SharedError> {
        let taken = {
            let mut file = self.file.lock().unwrap();
            let now = self.clock.now_ms();
            let mut entries = Vec::new();
            for (name, value) in changes(file.list()) {
                let entry = file
                    .list()
                    .change(&name, value, now, *self.own.as_bytes())?;
                entries.extend(entry.map(|entry| (name, entry)));
            }
            match entries.is_empty() {
                true => return Ok(false),
                false => file.take(entries)?,
            }
        };
        self.told(&taken);
        Ok(true)
    }

    /// Takes what another device holds newer.
    fn take(&self, changes: Vec<(String, Entry)>) -> Result<(), SharedError> {
        let taken = self.file.lock().unwrap().take(changes)?;
        self.told(&taken);
        Ok(())
    }

    fn told(&self, taken: &[String]) {
        if !taken.is_empty() {
            self.changes.send_modify(|changes| *changes += 1);
        }
    }

    /// Rings on every change, whichever device made it.
    pub fn changes(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }
}

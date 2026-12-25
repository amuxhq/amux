//! The named values a person's own devices share with each other.
//!
//! The newest change to a name wins, whole. A deleted name is kept as a mark
//! of its deletion, so a device that missed it cannot bring the value back.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// When a value was changed and by which host. Ordered: the later wins, and
/// between two of the same moment the greater host.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
pub struct Stamp {
    pub at_ms: i64,
    pub host: [u8; 16],
}

/// What a name holds: its value, or that it was deleted.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Shared {
    pub stamp: Stamp,
    pub value: Option<Vec<u8>>,
}

/// A device's list.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedValues {
    values: BTreeMap<String, Shared>,
}

impl SharedValues {
    pub fn get(&self, name: &str) -> Option<&[u8]> {
        self.values.get(name)?.value.as_deref()
    }

    /// Every name with a value or a deletion.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Shared)> {
        self.values
            .iter()
            .map(|(name, shared)| (name.as_str(), shared))
    }

    /// Takes `offered` for `name` when it is newer than what is held;
    /// whether it was.
    pub fn take(&mut self, name: &str, offered: Shared) -> bool {
        if self
            .values
            .get(name)
            .is_some_and(|held| held.stamp >= offered.stamp)
        {
            return false;
        }
        self.values.insert(name.to_owned(), offered);
        true
    }
}
